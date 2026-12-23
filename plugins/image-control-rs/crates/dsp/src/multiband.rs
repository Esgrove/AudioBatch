//! Four complementary linear-phase bands with independent Mid/Side trims, Width, quadrature Recover, Pan, and Solo.
//!
//! Construction and destruction require stopped callbacks. Real-time setters, reset, and processing never allocate,
//! lock, wake a worker, or destroy heap-backed kernels. Explicit offline mode permits synchronous kernel design.

use plugin_shared_dsp::{
    BankRequest, CrossoverError, LinearBank, PARTITION_SIZE, StereoMoments, order_crossovers, ramp_samples,
};

use crate::controls::{BandControls, ControlOffsets, MixRamps};
use crate::mixer::{METER_COUNT, MixPlan, MixedFrame, mix_frame, observe_frame};

/// Crossover frequencies used before the first host request, in Hz.
const DEFAULT_CROSSOVERS: [f32; 3] = [100.0, 500.0, 5000.0];

/// Streaming audio-thread processor with fixed buffers and background crossover replacement.
pub struct MultibandImager {
    /// Linear-phase crossovers with the delayed dry signal.
    bank: LinearBank<3>,
    /// Ramps of every band and output control.
    ramps: MixRamps,
    /// Correlation and width moments of the bands and the full band.
    correlation: StereoMoments<METER_COUNT>,
    /// Whether an editor requested correlation, which keeps convolution running at neutral settings.
    correlation_enabled: bool,
    /// Input frames collected for the next partition.
    input: [[f32; 2]; PARTITION_SIZE],
    /// Mixed frames of the last computed partition, returned one per input frame.
    output: [MixedFrame; PARTITION_SIZE],
    /// Dry reference of the most recently returned frame.
    last_reference: [f32; 2],
    /// Index of the next frame within the current partition.
    block_position: usize,
    /// Length of control ramps in frames at the prepared sample rate.
    ramp_samples: u32,
    /// Matching input and output channel count, one or two.
    channels: u8,
    /// Whether the host renders offline, which designs kernels synchronously on the processing thread.
    offline: bool,
}

impl MultibandImager {
    /// Allocates all buffers, designs initial FIRs, and starts a worker outside audio processing.
    /// Rates are bounded to 1 Hz through 2,822,400 Hz, with kernel geometry derived from the actual rate.
    ///
    /// # Errors
    /// Rejects invalid rates, operating-system thread creation failures, and design transform errors.
    pub fn new(sample_rate: f32) -> Result<Self, CrossoverError> {
        Ok(Self {
            bank: LinearBank::new(DEFAULT_CROSSOVERS, sample_rate)?,
            ramps: MixRamps::new(),
            correlation: StereoMoments::new(sample_rate),
            correlation_enabled: false,
            input: [[0.0; 2]; PARTITION_SIZE],
            output: [MixedFrame::default(); PARTITION_SIZE],
            last_reference: [0.0; 2],
            block_position: 0,
            ramp_samples: ramp_samples(sample_rate),
            channels: 2,
            offline: false,
        })
    }

    /// Sets finite block targets that begin to ramp at their offsets within the current host block.
    /// Ramps advance with the buffered input partition, so a delay counts from that partition's first sample.
    /// Unchanged targets do not restart their 20 ms ramps. Runs without allocation.
    pub fn set_controls_at(&mut self, controls: [BandControls; 4], offsets: &ControlOffsets) {
        self.ramps
            .set_bands(controls, self.ramp_samples, &offsets.after(self.block_position as u32));
    }

    /// Sets finite block targets that begin to ramp at the start of the buffered input partition.
    /// Unchanged targets do not restart their 20 ms ramps. Runs without allocation.
    pub fn set_controls(&mut self, controls: [BandControls; 4]) {
        self.ramps
            .set_bands(controls, self.ramp_samples, &ControlOffsets::default());
    }

    /// Sets validated output trim, compatibility Width, and Delta targets on the processing owner.
    /// These ramps advance with band controls while computing the next partition, never on returned old audio.
    /// Default controls preserve the existing band-only API and its exact-neutral delayed output.
    /// Returns false for non-finite or out-of-range gain/Width, retaining every previous target.
    pub fn set_output_controls(&mut self, gain: f32, width: f32, delta: bool) -> bool {
        self.ramps
            .set_output(gain, width, delta, self.ramp_samples, &ControlOffsets::default())
    }

    /// Sets output targets that begin to ramp at their offsets within the current host block,
    /// with the same validation as `set_output_controls`.
    pub fn set_output_controls_at(&mut self, gain: f32, width: f32, delta: bool, offsets: &ControlOffsets) -> bool {
        let offsets = offsets.after(self.block_position as u32);
        self.ramps.set_output(gain, width, delta, self.ramp_samples, &offsets)
    }

    /// Sets the linear full-band Mid gain, Side gain, and Width that act on the band sum before output gain and Delta.
    /// Side and Width both scale the summed Side, so they glide as one product over the 20 ms ramp.
    /// Returns false for non-finite or out-of-range values, gains outside [0, 16] or Width outside [0, 2],
    /// retaining every previous target.
    pub fn set_full_band(&mut self, mid_gain: f32, side_gain: f32, width: f32) -> bool {
        self.ramps.set_full_band(
            mid_gain,
            side_gain,
            width,
            self.ramp_samples,
            &ControlOffsets::default(),
        )
    }

    /// Sets full-band targets that begin to ramp at their offsets within the current host block,
    /// with the same validation as `set_full_band`.
    pub fn set_full_band_at(&mut self, mid_gain: f32, side_gain: f32, width: f32, offsets: &ControlOffsets) -> bool {
        let offsets = offsets.after(self.block_position as u32);
        self.ramps
            .set_full_band(mid_gain, side_gain, width, self.ramp_samples, &offsets)
    }

    /// Enables observation only while requested by the editor or diagnostics, without changing audio history.
    /// Every enablement change invalidates meter history. Repeating the same request preserves accumulation.
    /// Only the processing owner calls this allocation-free setter, serialized against processing and reset.
    pub fn set_correlation_enabled(&mut self, enabled: bool) {
        if self.correlation_enabled != enabled {
            self.correlation_enabled = enabled;
            self.correlation.reset();
        }
    }

    /// Returns the latest partition's processed-band correlations, with NaN for unavailable channels.
    /// Reads processing-thread-owned state, independent of the analyzer tap and global Delta or Mono controls.
    #[must_use]
    pub const fn correlation_readings(&self) -> [f32; 4] {
        let [low, low_mid, high_mid, high, _] = self.correlation.correlations();
        [low, low_mid, high_mid, high]
    }

    /// Returns the latest partition's processed-band Side to Mid RMS ratios,
    /// with NaN for silence and infinity for Side alone, from the same moments as the correlations.
    #[must_use]
    pub const fn correlation_widths(&self) -> [f32; 4] {
        let [low, low_mid, high_mid, high, _] = self.correlation.widths();
        [low, low_mid, high_mid, high]
    }

    /// Returns the latest partition's full-band correlation after the full-band stage,
    /// before output gain, Delta, and Mono.
    #[must_use]
    pub const fn full_band_correlation(&self) -> f32 {
        let [.., full_band] = self.correlation.correlations();
        full_band
    }

    /// Returns the latest partition's full-band Side to Mid RMS ratio, from the same moments.
    #[must_use]
    pub const fn full_band_width(&self) -> f32 {
        let [.., full_band] = self.correlation.widths();
        full_band
    }

    /// Returns a wrapping revision advanced on each measured partition and lifecycle invalidation.
    /// The processing owner can use this to publish shared atomics once per partition rather than once per frame.
    #[must_use]
    pub const fn correlation_revision(&self) -> u64 {
        self.correlation.revision()
    }

    /// Orders and publishes a finite request with no real-time allocation or callback-side waiting.
    /// Explicit offline mode designs synchronously here, before the next partition boundary.
    /// Returns false for invalid requests or an offline design error, retaining the accepted request.
    pub fn set_crossovers(&mut self, crossovers: [f32; 3]) -> bool {
        let Some(ordered) = order_crossovers(crossovers) else {
            return false;
        };
        self.bank.set_crossovers(ordered)
    }

    /// Switches explicit rendering mode outside real-time callback admission.
    /// Entering offline mode serializes with in-flight design and makes the latest request deterministic.
    ///
    /// # Errors
    /// Returns an offline transform failure before processing uses a replacement.
    pub fn set_offline(&mut self, offline: bool) -> Result<(), CrossoverError> {
        self.bank.set_offline(offline)?;
        self.offline = offline;
        Ok(())
    }

    /// Selects matching mono or stereo processing. Hosts change layouts only with callbacks stopped.
    /// A valid change clears history and settles targets without allocating.
    pub fn set_channels(&mut self, channels: u8) -> bool {
        if !(1..=2).contains(&channels) {
            return false;
        }
        if self.channels != channels {
            self.channels = channels;
            self.reset();
        }
        true
    }

    /// Clears signal history and settles all current control targets without changing crossover requests.
    /// Hosts serialize reset against processing, and no worker accesses these audio-owned buffers.
    pub fn reset(&mut self) {
        self.input.fill([0.0; 2]);
        self.output.fill(MixedFrame::default());
        self.last_reference = [0.0; 2];
        self.bank.reset();
        self.correlation.reset();
        self.ramps.settle();
        self.block_position = 0;
    }

    /// Processes one frame through an arbitrary-block adapter with exactly H + 256 samples of latency.
    /// In mono mode only the first input is read, and both returned values contain the processed mono sample.
    #[must_use]
    pub fn process_frame(&mut self, frame: [f32; 2]) -> [f32; 2] {
        // Copy this frame before a completed input partition overwrites the output buffer.
        let MixedFrame { output, reference } = self.output.get(self.block_position).copied().unwrap_or_default();
        self.last_reference = reference;
        if let Some(destination) = self.input.get_mut(self.block_position) {
            *destination = frame;
        }
        self.block_position += 1;
        if self.block_position == PARTITION_SIZE {
            self.process_partition();
            self.block_position = 0;
        }
        output
    }

    /// Returns the ordinary dry reference aligned with the most recent `process_frame` or `process_mono` output.
    /// Only the same smoothed Solo factors affect it, not source trims, Width, Recover, Pan, or global controls.
    /// Reads audio-thread-owned state without processing, advancing ramps, allocation, or locks. Reset returns silence.
    #[must_use]
    pub const fn dry_reference(&self) -> [f32; 2] {
        self.last_reference
    }

    /// Processes a mono sample after `set_channels(1)`, ignoring stereo-only Width, Recover, and Pan.
    #[must_use]
    pub fn process_mono(&mut self, sample: f32) -> f32 {
        let [output, _] = self.process_frame([sample, sample]);
        output
    }

    /// Returns the FIR center delay plus one adapter partition, independent of controls and crossover requests.
    #[must_use]
    pub const fn latency_samples(&self) -> usize {
        self.bank.latency_samples()
    }

    /// Returns the conservative FIR ringing beyond the latency-compensated endpoint.
    #[must_use]
    pub const fn tail_samples(&self) -> usize {
        self.bank.tail_samples()
    }

    /// Returns the kernels most recently activated at a processing partition boundary.
    #[must_use]
    pub const fn active_crossovers(&self) -> [f32; 3] {
        self.bank.active_crossovers()
    }

    /// Reports a background design failure without logging or formatting on the processing thread.
    #[must_use]
    pub fn kernel_worker_failed(&self) -> bool {
        self.bank.worker_failed()
    }

    /// Advances shared histories and computes the next partition with one coherent crossover handoff.
    ///
    /// Metering runs on copied ramps, so it leaves the arithmetic of the audio path untouched.
    fn process_partition(&mut self) {
        let stereo = self.channels == 2;
        self.bank.push_partition(&self.input, stereo);
        let plan = MixPlan::new(&self.ramps, stereo);
        let neutral = plan.output_neutral && self.ramps.bands_neutral(stereo);
        if !neutral || self.correlation_enabled {
            self.bank.compute(BankRequest {
                lowpasses: true,
                quadrature: plan.recovering,
            });
        }
        if self.correlation_enabled {
            let mut ramps = self.ramps;
            for data in self.bank.partition() {
                observe_frame(&mut self.correlation, &ramps.advance(), data, plan);
            }
            self.correlation.publish();
        }
        self.bank.complete_partition();
        if neutral {
            let silent = self.ramps.delta.settled_at(1.0);
            for (frame, data) in self.output.iter_mut().zip(self.bank.partition()) {
                let [left, right] = data.dry;
                let reference = [left, if stereo { right } else { left }];
                *frame = MixedFrame {
                    output: if silent { [0.0; 2] } else { reference },
                    reference,
                };
            }
            self.ramps.advance_partition();
        } else {
            for (frame, data) in self.output.iter_mut().zip(self.bank.partition()) {
                let levels = self.ramps.advance();
                *frame = mix_frame(&levels, &self.ramps, data, plan);
            }
        }
    }
}
