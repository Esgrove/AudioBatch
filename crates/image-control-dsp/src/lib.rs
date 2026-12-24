//! Framework-independent mid/side processing, atomic controls, and bounded analyzer transport.
//!
//! Complementary linear-phase bands report their real convolution latency and finite tail,
//! and minimum-phase bands report neither.
//! Mutable processing state and the SPSC producer belong exclusively to the host's processing thread.

mod band_response;
mod controls;
mod minimum_phase;
mod mixer;
mod monitoring;
mod multiband;
mod particles;
mod position_profile;
mod worker;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use plugin_shared_dsp::{ANALYSIS_QUEUE_CAPACITY, AnalysisQueue, AnalysisSample, ControlRamp, ramp_samples};
use rtrb::{Consumer, Producer};
use serde::Serialize;

pub use band_response::{BandResponseKey, BandResponseModel};
pub use controls::{BandControls, ControlOffsets};
pub use minimum_phase::MinimumPhaseSplit;
use monitoring::Monitoring;
pub use monitoring::{
    AnalysisStatus, AnalysisTap, ColourMode, CorrelationSnapshot, DEFAULT_HISTORY_SECONDS, DEFAULT_PROFILE_RANGE_DB,
    DisplayConfiguration, DisplayPreferences, HISTORY_SPAN_CHOICES, HistoryTraces, MidSidePeaks, PROFILE_RANGE_CHOICES,
    StereoReading,
};
pub use multiband::MultibandImager;
pub use particles::SpatialParticle;
pub use particles::{
    AXIS_MIN_FREQUENCY, ColorMode, DisplaySettings, FrequencyScale, ParticleBuilder, contrast_curve,
    frequency_color_share, frequency_to_share, share_to_frequency,
};
pub use plugin_shared_dsp::{
    ANALYSIS_TIER_COUNT, AnalysisError, CrossoverError, CrossoverSlope, DenormalGuard, PhaseMode, PhaseSelection,
    SpatialAnalyzer, SpectralFrameInfo, SpectralPoint, StereoPositionCurve, order_crossovers,
};
pub use position_profile::{POSITION_PROFILE_BINS, PositionProfile};
pub use worker::{AnalysisShutdown, AnalysisUpdate, AnalysisWorker};

/// Normalized unity gain of the -60 to +12 dB band and full-band gain ranges.
const NEUTRAL_GAIN_NORMALIZED: f32 = 60.0 / 72.0;
/// Neutral band trims, imaging controls, solo and channel switches, in DSP field order.
const NEUTRAL_BAND: [f32; 9] = [
    NEUTRAL_GAIN_NORMALIZED,
    NEUTRAL_GAIN_NORMALIZED,
    0.5,
    0.0,
    0.5,
    0.0,
    0.0,
    0.0,
    0.0,
];
/// Normalized neutral full-band Mid, Side, and Width.
const NEUTRAL_FULL_BAND: [f32; 3] = [NEUTRAL_GAIN_NORMALIZED, NEUTRAL_GAIN_NORMALIZED, 0.5];

/// Finite plain-unit controls persisted independently of any GUI or plugin framework.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Parameters {
    gain: f32,
    width: f32,
}

/// Atomic control values shared with the controller and detached editor.
///
/// The mutex protects only the consumer and is never acquired by audio processing.
/// One editor drains the queue at a time. Audio drops frames when storage is full.
pub struct SharedState {
    /// Bits of the linear output gain.
    gain: AtomicU32,
    /// Bits of the output Side multiplier, where one leaves the stereo image unchanged.
    width: AtomicU32,
    /// Whether the host supplies two input channels, independent of the output Mono switch.
    stereo_input: AtomicBool,
    /// Normalized Mid, Side, Width, Recover, Pan, Solo, Swap, Invert Left and Invert Right of each band.
    bands: [[AtomicU32; 9]; 4],
    /// Normalized full-band Mid, Side, and Width, in that stable order.
    full_band: [AtomicU32; 3],
    /// Bits of the three crossover frequencies in hertz.
    crossovers: [AtomicU32; 3],
    /// Whether the bands come from the minimum-phase crossovers instead of the linear-phase ones.
    minimum_phase: AtomicBool,
    /// Whether the minimum-phase crossovers fall by 48 dB per octave instead of 24.
    steep_slope: AtomicBool,
    /// Latency of the linear-phase mode at the most recently prepared rate, zero before preparation.
    linear_latency: AtomicU32,
    /// Tail of the linear-phase mode at the most recently prepared rate, zero before preparation.
    linear_tail: AtomicU32,
    /// Whether the latency-preserving bypass is on.
    bypass: AtomicBool,
    /// Whether the output is the processed signal minus the delayed input.
    delta: AtomicBool,
    /// Whether the final output folds to mono.
    mono: AtomicBool,
    /// Analysis, correlation, and peak transport between the audio thread and the editor.
    monitoring: Monitoring,
    /// Analyzer queue consumer, owned by one analysis worker or diagnostic drain at a time.
    consumer: Mutex<Consumer<AnalysisSample>>,
}

/// Mutable audio-thread processor with allocation-free finite ramps and a bounded analyzer producer.
pub struct Imager {
    /// Controls and editor transport shared with the controller and the editor.
    shared: Arc<SharedState>,
    /// Audio-thread end of the bounded analyzer queue.
    producer: Producer<AnalysisSample>,
    /// Correlation request generation sampled at the start of the block, which publications must still match.
    correlation_generation: u64,
    /// Last multiband correlation revision published to the shared readings.
    correlation_revision: u64,
    /// Output gain ramp of the unprepared compatibility path.
    gain: ControlRamp,
    /// Output Side multiplier ramp of the unprepared compatibility path.
    width: ControlRamp,
    /// Length of control ramps in frames at the prepared sample rate.
    ramp_samples: u32,
    /// Prepared multiband processor, absent before preparation and after release.
    multiband: Option<MultibandImager>,
    /// Delta amount, from the heard output at zero to the processed-minus-dry difference at one.
    delta_blend: ControlRamp,
    /// Mono fold amount, from the unchanged output at zero to the full fold at one.
    mono_blend: ControlRamp,
    /// Mid and Side peaks of this block's final output, raised into the shared atomics at the next block.
    peaks: MidSidePeaks,
    /// Whether an editor requested peaks when this block began.
    peak_metering: bool,
    /// Matching input and output channel count, one or two.
    channels: u8,
    /// Whether the host renders offline, which designs kernels synchronously and skips analysis.
    offline: bool,
}

impl Parameters {
    /// Validates gain in [0, 16] and width in [0, 2], rejecting non-finite saved or automated values.
    #[must_use]
    pub fn new(gain: f32, width: f32) -> Option<Self> {
        (gain.is_finite() && width.is_finite() && (0.0..=16.0).contains(&gain) && (0.0..=2.0).contains(&width))
            .then_some(Self { gain, width })
    }

    /// Returns linear output gain.
    #[must_use]
    pub const fn gain(self) -> f32 {
        self.gain
    }

    /// Returns the Side multiplier, where one leaves the stereo image unchanged.
    #[must_use]
    pub const fn width(self) -> f32 {
        self.width
    }
}

impl Default for Parameters {
    fn default() -> Self {
        Self { gain: 1.0, width: 1.0 }
    }
}

impl SharedState {
    /// Reports the negotiated input layout so editors can disable stereo-only channel switches.
    #[must_use]
    pub fn has_stereo_input(&self) -> bool {
        self.stereo_input.load(Ordering::Relaxed)
    }

    /// Returns independently readable control values. This is not a multi-parameter transaction.
    #[must_use]
    pub fn parameters(&self) -> Parameters {
        Parameters {
            gain: f32::from_bits(self.gain.load(Ordering::Relaxed)),
            width: f32::from_bits(self.width.load(Ordering::Relaxed)),
        }
    }

    /// Publishes validated controls without allocation or locking.
    pub fn set_parameters(&self, parameters: Parameters) {
        self.gain.store(parameters.gain.to_bits(), Ordering::Relaxed);
        self.width.store(parameters.width.to_bits(), Ordering::Relaxed);
    }

    /// Publishes a finite normalized band field. Unknown indices and non-finite automation are ignored.
    /// Fields are Mid, Side, Width, Recover, Pan, Solo, Swap, Invert Left and Invert Right.
    pub fn set_band_parameter(&self, band: usize, field: usize, normalized: f32) {
        if normalized.is_finite()
            && let Some(slot) = self.bands.get(band).and_then(|fields| fields.get(field))
        {
            slot.store(normalized.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
    }

    /// Publishes a finite normalized full-band field. Unknown indices and non-finite automation are ignored.
    /// Fields are Mid, Side, and Width in that stable order, with the band Mid, Side, and Width ranges.
    pub fn set_full_band_parameter(&self, field: usize, normalized: f32) {
        if normalized.is_finite()
            && let Some(slot) = self.full_band.get(field)
        {
            slot.store(normalized.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
    }

    /// Returns the finite normalized full-band Mid, Side, and Width for detached control publication.
    #[must_use]
    pub fn full_band_parameters(&self) -> [f32; 3] {
        self.full_band
            .each_ref()
            .map(|slot| f32::from_bits(slot.load(Ordering::Relaxed)))
    }

    /// Publishes a bounded crossover frequency without designing or allocating kernels on the caller.
    pub fn set_crossover(&self, index: usize, frequency: f32) {
        if frequency.is_finite()
            && let Some(slot) = self.crossovers.get(index)
        {
            slot.store(frequency.clamp(20.0, 20_000.0).to_bits(), Ordering::Relaxed);
        }
    }

    /// Requests how the bands are split. The processing thread fades to the mode from its next block.
    pub fn set_phase_mode(&self, mode: PhaseMode) {
        self.minimum_phase.store(mode == PhaseMode::Minimum, Ordering::Relaxed);
    }

    /// Requests the slope of the minimum-phase crossovers, which the linear-phase mode does not use.
    pub fn set_crossover_slope(&self, slope: CrossoverSlope) {
        self.steep_slope
            .store(slope == CrossoverSlope::Decibels48, Ordering::Relaxed);
    }

    /// Returns the requested phase mode and slope, linear phase and 24 dB per octave by default.
    #[must_use]
    pub fn phase(&self) -> PhaseSelection {
        PhaseSelection {
            mode: if self.minimum_phase.load(Ordering::Relaxed) {
                PhaseMode::Minimum
            } else {
                PhaseMode::Linear
            },
            slope: if self.steep_slope.load(Ordering::Relaxed) {
                CrossoverSlope::Decibels48
            } else {
                CrossoverSlope::Decibels24
            },
        }
    }

    /// Returns the latency in samples of the requested phase mode at the most recently prepared rate.
    ///
    /// Any thread may read it, so a phase change reaches the host without waiting for the processing thread.
    /// It is zero before the first preparation, and survives the release of the processing.
    #[must_use]
    pub fn latency_samples(&self) -> u32 {
        self.requested_length(&self.linear_latency)
    }

    /// Returns the tail in samples of the requested phase mode, under the same conditions as the latency.
    #[must_use]
    pub fn tail_samples(&self) -> u32 {
        self.requested_length(&self.linear_tail)
    }

    /// Selects smoothed latency-preserving bypass without replacing saved sound controls.
    pub fn set_bypass(&self, enabled: bool) {
        self.bypass.store(enabled, Ordering::Relaxed);
    }

    /// Selects latency-aligned difference monitoring.
    pub fn set_delta(&self, enabled: bool) {
        self.delta.store(enabled, Ordering::Relaxed);
    }

    /// Selects the final smoothed mono fold independently of per-band recovery.
    pub fn set_mono(&self, enabled: bool) {
        self.mono.store(enabled, Ordering::Relaxed);
    }

    /// Returns the finite normalized fields of one band for detached control publication.
    #[must_use]
    pub fn band_parameters(&self, band: usize) -> Option<[f32; 9]> {
        self.bands.get(band).map(|fields| {
            std::array::from_fn(|index| {
                fields
                    .get(index)
                    .map_or(0.0, |slot| f32::from_bits(slot.load(Ordering::Relaxed)))
            })
        })
    }

    /// Returns independently sampled crossover targets in Hz, ordered by the DSP before kernel design.
    #[must_use]
    pub fn crossovers(&self) -> [f32; 3] {
        std::array::from_fn(|index| {
            self.crossovers
                .get(index)
                .map_or(100.0, |slot| f32::from_bits(slot.load(Ordering::Relaxed)))
        })
    }

    /// Returns the key of the bands that the processing realizes at its current rate, phase mode, and crossovers.
    /// The editor draws its band curves from it.
    #[must_use]
    pub fn band_response_key(&self) -> BandResponseKey {
        BandResponseKey::new(self.sample_rate(), self.phase(), self.crossovers())
    }

    /// Returns the most recently prepared sample rate in hertz, 48 kHz before the first preparation.
    #[must_use]
    pub fn sample_rate(&self) -> f32 {
        f32::from_bits(self.monitoring.rate.load(Ordering::Acquire))
    }

    /// Drains diagnostic audio only when no analysis worker owns the consumer.
    /// This bounded compatibility API never permits a diagnostic caller to steal a live worker's samples.
    pub fn drain_audio(&self, destination: &mut Vec<[f32; 2]>) {
        destination.clear();
        if self
            .monitoring
            .claimed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let mut consumer = self.consumer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for _ in 0..ANALYSIS_QUEUE_CAPACITY {
            let Ok(frame) = consumer.pop() else {
                break;
            };
            if frame.generation == self.analysis_generation() {
                destination.push(frame.frame);
            }
        }
        drop(consumer);
        self.monitoring.claimed.store(false, Ordering::Release);
    }

    /// Returns a prepared length of the linear-phase mode while it is requested, and zero in minimum-phase mode.
    fn requested_length(&self, linear: &AtomicU32) -> u32 {
        match self.phase().mode {
            PhaseMode::Linear => linear.load(Ordering::Acquire),
            PhaseMode::Minimum => 0,
        }
    }

    /// Drains one bounded worker chunk while preserving source tokens. Only the claimed worker calls this.
    fn drain_analysis(&self, destination: &mut Vec<AnalysisSample>) {
        destination.clear();
        let mut consumer = self.consumer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for _ in 0..4096 {
            let Ok(frame) = consumer.pop() else { break };
            destination.push(frame);
        }
        drop(consumer);
    }
}

impl Imager {
    /// Allocates fixed transport storage outside the processing callback.
    #[must_use]
    pub fn new() -> Self {
        let AnalysisQueue { producer, consumer } = AnalysisQueue::new();
        Self {
            shared: Arc::new(SharedState {
                gain: AtomicU32::new(1.0_f32.to_bits()),
                width: AtomicU32::new(1.0_f32.to_bits()),
                stereo_input: AtomicBool::new(true),
                bands: std::array::from_fn(|_| NEUTRAL_BAND.map(|value| AtomicU32::new(value.to_bits()))),
                full_band: NEUTRAL_FULL_BAND.map(|value| AtomicU32::new(value.to_bits())),
                crossovers: [100.0_f32, 500.0, 5000.0].map(|value| AtomicU32::new(value.to_bits())),
                minimum_phase: AtomicBool::new(false),
                steep_slope: AtomicBool::new(false),
                linear_latency: AtomicU32::new(0),
                linear_tail: AtomicU32::new(0),
                bypass: AtomicBool::new(false),
                delta: AtomicBool::new(false),
                mono: AtomicBool::new(false),
                monitoring: Monitoring::new(),
                consumer: Mutex::new(consumer),
            }),
            producer,
            correlation_generation: 0,
            correlation_revision: 0,
            gain: ControlRamp::new(1.0),
            width: ControlRamp::new(1.0),
            ramp_samples: 960,
            multiband: None,
            delta_blend: ControlRamp::new(0.0),
            mono_blend: ControlRamp::new(0.0),
            peaks: MidSidePeaks::default(),
            peak_metering: false,
            channels: 2,
            offline: false,
        }
    }

    /// Returns the shared controls and editor transport without exposing the audio producer.
    #[must_use]
    pub fn shared(&self) -> Arc<SharedState> {
        Arc::clone(&self.shared)
    }

    /// Configures control ramps outside concurrent processing and settles the current saved targets.
    ///
    /// Accepts 1 Hz through 2,822,400 Hz at their actual rate. Unsupported rates leave preparation unchanged.
    pub fn prepare(&mut self, sample_rate: f32) -> bool {
        if !sample_rate.is_finite() || !(1.0..=2_822_400.0).contains(&sample_rate) {
            return false;
        }
        let Ok(mut multiband) = MultibandImager::new(sample_rate) else {
            return false;
        };
        if multiband.set_offline(self.offline).is_err() {
            return false;
        }
        let _ = multiband.set_channels(self.channels);
        // Preparation is non-realtime. Install saved crossover kernels before the first FIR pre-ring.
        if multiband.set_offline(true).is_err() || !multiband.set_crossovers(self.shared.crossovers()) {
            return false;
        }
        for _ in 0..256 {
            let _ = multiband.process_frame([0.0; 2]);
        }
        multiband.reset();
        if multiband.set_offline(self.offline).is_err() {
            return false;
        }
        for (slot, length) in [
            (
                &self.shared.linear_latency,
                multiband.latency_samples_for(PhaseMode::Linear),
            ),
            (&self.shared.linear_tail, multiband.tail_samples_for(PhaseMode::Linear)),
        ] {
            slot.store(length as u32, Ordering::Release);
        }
        self.multiband = Some(multiband);
        self.shared.monitoring.set_rate(sample_rate);
        self.ramp_samples = ramp_samples(sample_rate);
        self.begin_block();
        self.reset();
        true
    }

    /// Settles controls without allocating. Hosts serialize reset against processing.
    pub fn reset(&mut self) {
        self.shared.invalidate_monitoring();
        self.begin_block();
        self.gain.settle();
        self.width.settle();
        self.delta_blend.settle();
        self.mono_blend.settle();
        if let Some(multiband) = &mut self.multiband {
            multiband.reset();
        }
    }

    /// Releases prepared kernels and joins their worker while preserving the instance's stable editor transport.
    /// The host must stop callbacks before calling this non-realtime lifecycle operation.
    pub fn release(&mut self) {
        self.shared.set_processing_active(false);
        self.shared.invalidate_monitoring();
        self.multiband = None;
    }

    /// Sets host offline rendering policy. Any synchronous design happens only on the processing owner.
    pub fn set_offline(&mut self, offline: bool) {
        if self.offline != offline {
            self.shared.invalidate_monitoring();
        }
        self.offline = offline;
        if let Some(multiband) = &mut self.multiband {
            let _ = multiband.set_offline(offline);
        }
    }

    /// Selects matching mono or stereo processing before callbacks begin.
    pub fn set_channels(&mut self, channels: usize) {
        if channels == 1 || channels == 2 {
            self.channels = channels as u8;
            self.shared.stereo_input.store(channels == 2, Ordering::Relaxed);
            if let Some(multiband) = &mut self.multiband {
                let _ = multiband.set_channels(self.channels);
            }
        }
    }

    /// Reports the prepared latency of the requested phase mode, zero before preparation and after release.
    #[must_use]
    pub fn latency_samples(&self) -> u32 {
        self.multiband.as_ref().map_or(0, |_| self.shared.latency_samples())
    }

    /// Reports the ringing of the requested phase mode beyond the latency-compensated endpoint,
    /// zero before preparation and after release.
    #[must_use]
    pub fn tail_samples(&self) -> u32 {
        self.multiband.as_ref().map_or(0, |_| self.shared.tail_samples())
    }

    /// Samples atomic targets once at the start of a host block.
    /// Band and output ramps start at the buffered input partition, and the Mono fold at the block start.
    pub fn begin_block(&mut self) {
        self.begin(None);
    }

    /// Samples atomic targets once at the start of a host block.
    /// Each changed control begins to ramp at its offset within the block, independently of the host block size.
    pub fn begin_block_at(&mut self, offsets: &ControlOffsets) {
        self.begin(Some(offsets));
    }

    /// Processes one stereo frame without allocation, locking, logging, or unbounded retries.
    /// Neutral frames bypass arithmetic to preserve every input bit, including signed zero.
    #[must_use]
    #[expect(
        clippy::manual_midpoint,
        reason = "Preserve the production plugin's mid/side operation order"
    )]
    pub fn process_frame(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let source = self.shared.analysis_generation();
        let mut output = if let Some(imager) = &mut self.multiband {
            imager.process_frame(frame)
        } else {
            // The unprepared compatibility path has no partition adapter or FIR latency.
            let gain = self.gain.advance();
            let width = self.width.advance();
            let mut output = if width.to_bits() == 1.0_f32.to_bits() {
                if gain.to_bits() == 1.0_f32.to_bits() {
                    frame
                } else {
                    frame.map(|sample| sample * gain)
                }
            } else {
                let [left, right] = frame;
                let mid = (left + right) * 0.5;
                let side = (left - right) * (0.5 * width);
                [(mid + side) * gain, (mid - side) * gain]
            };
            let delta = self.delta_blend.advance();
            if delta > 0.0 {
                for (sample, dry) in output.iter_mut().zip(frame) {
                    *sample = delta.mul_add(-dry, *sample);
                }
            }
            output
        };
        let mono = self.mono_blend.advance();
        if mono > 0.0 {
            let [left, right] = output;
            let mid = (left + right) * 0.5;
            if mono.to_bits() == 1.0_f32.to_bits() && self.mono_blend.is_finished() {
                output = [mid; 2];
            } else {
                for sample in &mut output {
                    *sample = (mid - *sample).mul_add(mono, *sample);
                }
            }
        }
        if self.peak_metering {
            self.record_peaks(output);
        }
        if !self.offline && monitoring::capture_enabled(source) {
            let _ = self.producer.push(AnalysisSample {
                frame: monitoring::select_frame(source, frame, output),
                generation: source,
            });
        }
        if let Some(multiband) = &self.multiband {
            let revision = multiband.correlation_revision();
            if revision != self.correlation_revision {
                self.correlation_revision = revision;
                if self.correlation_generation == self.shared.monitoring.correlation_generation.load(Ordering::Acquire)
                {
                    for (slot, reading) in self
                        .shared
                        .monitoring
                        .readings
                        .iter()
                        .zip(multiband.correlation_readings())
                    {
                        slot.store(reading.to_bits(), Ordering::Relaxed);
                    }
                    for (slot, width) in self.shared.monitoring.widths.iter().zip(multiband.correlation_widths()) {
                        slot.store(width.to_bits(), Ordering::Relaxed);
                    }
                    self.shared
                        .monitoring
                        .full_band_correlation
                        .store(multiband.full_band_correlation().to_bits(), Ordering::Relaxed);
                    self.shared
                        .monitoring
                        .full_band_width
                        .store(multiband.full_band_width().to_bits(), Ordering::Relaxed);
                    self.shared
                        .monitoring
                        .correlation_published_generation
                        .store(self.correlation_generation, Ordering::Release);
                    self.shared
                        .monitoring
                        .correlation_revision
                        .fetch_add(1, Ordering::Release);
                }
            }
        }
        output
    }

    /// Folds one final output frame into this block's Mid and Side peaks.
    /// Kept out of line, so the frame path without an editor request stays one predicted branch.
    #[inline(never)]
    #[expect(clippy::manual_midpoint, reason = "Match the C++ Mid/Side peak arithmetic")]
    fn record_peaks(&mut self, [left, right]: [f32; 2]) {
        self.peaks.mid = self.peaks.mid.max(((left + right) * 0.5).abs());
        if self.channels == 2 {
            self.peaks.side = self.peaks.side.max(((left - right) * 0.5).abs());
        }
    }

    /// Raises the shared Mid and Side peaks to the previous block's final output, then samples the editor request.
    /// The processing thread is the only writer, so a load and a store raise each peak without a compare loop.
    /// A request withdrawn since the block began discards its peaks rather than republishing them.
    fn publish_peaks(&mut self) {
        let monitoring = &self.shared.monitoring;
        let requested = monitoring.peak_metering_enabled.load(Ordering::Relaxed);
        if self.peak_metering && requested {
            for (slot, peak) in [
                (&monitoring.mid_peak, self.peaks.mid),
                (&monitoring.side_peak, self.peaks.side),
            ] {
                if peak > f32::from_bits(slot.load(Ordering::Relaxed)) {
                    slot.store(peak.to_bits(), Ordering::Relaxed);
                }
            }
        }
        self.peaks = MidSidePeaks::default();
        self.peak_metering = requested;
    }

    /// Applies the block's targets, with event offsets when the host supplied them.
    fn begin(&mut self, offsets: Option<&ControlOffsets>) {
        self.publish_peaks();
        let parameters = self.shared.parameters();
        let bypass = self.shared.bypass.load(Ordering::Relaxed);
        self.gain
            .set_target(if bypass { 1.0 } else { parameters.gain }, self.ramp_samples);
        self.width
            .set_target(if bypass { 1.0 } else { parameters.width }, self.ramp_samples);
        self.delta_blend.set_target(
            f32::from(!bypass && self.shared.delta.load(Ordering::Relaxed)),
            self.ramp_samples,
        );
        self.mono_blend.set_target_after(
            f32::from(self.shared.mono.load(Ordering::Relaxed)),
            self.ramp_samples,
            offsets.map_or(0, |offsets| offsets.mono),
        );
        if let Some(multiband) = &mut self.multiband {
            let gain = if bypass { 1.0 } else { parameters.gain };
            let width = if bypass { 1.0 } else { parameters.width };
            let delta = !bypass && self.shared.delta.load(Ordering::Relaxed);
            let _ = match offsets {
                Some(offsets) => multiband.set_output_controls_at(gain, width, delta, offsets),
                None => multiband.set_output_controls(gain, width, delta),
            };
            let generation = self.shared.monitoring.correlation_generation.load(Ordering::Acquire);
            if generation != self.correlation_generation {
                multiband.set_correlation_enabled(false);
                self.correlation_generation = generation;
            }
            multiband.set_correlation_enabled(
                !self.offline && self.shared.monitoring.correlation_enabled.load(Ordering::Acquire),
            );
            let controls = std::array::from_fn(|band| {
                if bypass {
                    return BandControls::default();
                }
                let fields = self.shared.band_parameters(band).unwrap_or(NEUTRAL_BAND);
                let [mid, side, width, recover, pan, solo, swap, invert_left, invert_right] = fields;
                BandControls::new(
                    normalized_gain(mid),
                    normalized_gain(side),
                    width * 2.0,
                    recover * 2.0,
                    pan.mul_add(2.0, -1.0),
                    solo >= 0.5,
                )
                .unwrap_or_default()
                .with_channels(swap >= 0.5, invert_left >= 0.5, invert_right >= 0.5)
            });
            match offsets {
                Some(offsets) => multiband.set_controls_at(controls, offsets),
                None => multiband.set_controls(controls),
            }
            let [full_mid, full_side, full_width] = if bypass {
                [1.0; 3]
            } else {
                let [mid, side, width] = self.shared.full_band_parameters();
                [normalized_gain(mid), normalized_gain(side), width * 2.0]
            };
            let _ = match offsets {
                Some(offsets) => multiband.set_full_band_at(full_mid, full_side, full_width, offsets),
                None => multiband.set_full_band(full_mid, full_side, full_width),
            };
            let _ = multiband.set_crossovers(self.shared.crossovers());
            multiband.set_phase(self.shared.phase());
            multiband.set_bypassed(bypass);
        }
    }
}

impl Default for Imager {
    fn default() -> Self {
        Self::new()
    }
}

/// Converts a normalized band or full-band gain to a linear gain over the -60 to +12 dB range.
/// Zero is silence, and the neutral value maps to exactly unity so neutral settings stay bit-exact.
fn normalized_gain(value: f32) -> f32 {
    if value <= 0.0 {
        0.0
    } else if value.to_bits() == NEUTRAL_GAIN_NORMALIZED.to_bits() {
        1.0
    } else {
        10.0_f32.powf(72.0_f32.mul_add(value, -60.0) / 20.0)
    }
}

#[cfg(test)]
mod test_processing {
    use super::{Imager, Parameters};

    #[test]
    fn neutral_preserves_bits_including_signed_zero() {
        let mut imager = Imager::new();
        imager.begin_block();
        for frame in [[-0.0, 0.0], [0.123_456_79, -0.987_654_3], [f32::MIN_POSITIVE, 1.0]] {
            assert_eq!(imager.process_frame(frame).map(f32::to_bits), frame.map(f32::to_bits));
        }
    }

    #[test]
    fn narrowed_side_disappears_after_preparation() {
        let mut imager = Imager::new();
        imager
            .shared()
            .set_parameters(Parameters::new(1.0, 0.0).expect("valid controls"));
        assert!(imager.prepare(48_000.0));
        imager.begin_block();
        assert_eq!(imager.process_frame([1.0, -1.0]), [0.0, 0.0]);
    }

    #[test]
    fn malformed_controls_and_rate_are_rejected() {
        for (gain, width) in [(f32::NAN, 1.0), (1.0, f32::INFINITY), (-1.0, 1.0), (1.0, 3.0)] {
            assert!(Parameters::new(gain, width).is_none());
        }
        assert!(!Imager::new().prepare(f32::NAN));
    }

    #[test]
    fn full_analyzer_queue_drops_without_affecting_audio() {
        let mut imager = Imager::new();
        let shared = imager.shared();
        shared.set_analysis_enabled(true);
        for _ in 0..100_000 {
            assert_eq!(imager.process_frame([0.5, -0.5]), [0.5, -0.5]);
        }
        let mut frames = Vec::new();
        shared.drain_audio(&mut frames);
        assert_eq!(frames.len(), 32_768);
    }

    #[test]
    fn smoothing_duration_is_independent_of_block_boundaries() {
        let mut whole = Imager::new();
        let mut split = Imager::new();
        for imager in [&mut whole, &mut split] {
            imager
                .shared()
                .set_parameters(Parameters::new(0.5, 0.0).expect("valid"));
            imager.begin_block();
        }
        for sample in 0..2000 {
            if sample % 17 == 0 {
                split.begin_block();
            }
            assert_eq!(whole.process_frame([0.75, -0.25]), split.process_frame([0.75, -0.25]));
        }
    }
}
