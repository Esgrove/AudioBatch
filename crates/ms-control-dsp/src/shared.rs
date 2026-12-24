//! Atomic state that the processor shares with the host adapter and the editor.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use plugin_shared_dsp::{CrossoverSlope, PhaseMode, order_crossovers};

use crate::PreparedProcessing;
use crate::monitoring::{Monitoring, OutputMeters, ScopeStream};
use crate::parameters::{
    BandParameters, CROSSOVER_COUNT, CROSSOVER_MAX_HERTZ, CROSSOVER_MIN_HERTZ, DEFAULT_CROSSOVERS, GAIN_MAX_DECIBELS,
    GAIN_OFF_DECIBELS, Listen, MAX_BANDS, MIN_BANDS, OUTPUT_MAX_DECIBELS, OUTPUT_MIN_DECIBELS, PAN_MAX_PERCENT, PanLaw,
    RECOVER_MAX_PERCENT, StripParameters, WIDTH_MAX,
};
use crate::processor::StripLayout;

/// Parameters that any thread may publish and the processing thread samples once per block, without locks.
///
/// Each value is atomic on its own, so a block may see only a part of a concurrent publication.
#[derive(Debug)]
pub struct SharedState {
    /// Bits of the Mid gain in decibels.
    mid_decibels: AtomicU32,
    /// Bits of the Side gain in decibels.
    side_decibels: AtomicU32,
    /// Bits of Width.
    width: AtomicU32,
    /// Bits of Recover in percent.
    recover_percent: AtomicU32,
    /// Bits of Pan in percent.
    pan_percent: AtomicU32,
    /// Bits of the output gain in decibels.
    output_decibels: AtomicU32,
    /// Bits of each requested crossover frequency in hertz.
    crossovers: [AtomicU32; CROSSOVER_COUNT],
    /// Trims of each band.
    bands: [BandState; MAX_BANDS],
    /// Number of bands.
    band_count: AtomicU8,
    /// Whether the bands are split with linear phase.
    linear_phase: AtomicBool,
    /// Whether the minimum-phase crossovers have the steeper slope.
    steep_slope: AtomicBool,
    /// Index of the Pan law.
    pan_law: AtomicU8,
    /// Index of the Listen choice.
    listen: AtomicU8,
    /// Whether the input channels trade places.
    swap: AtomicBool,
    /// Whether the left channel is inverted.
    invert_left: AtomicBool,
    /// Whether the right channel is inverted.
    invert_right: AtomicBool,
    /// Whether the output keeps only what the processing changes.
    delta: AtomicBool,
    /// Whether the output is folded to mono.
    mono: AtomicBool,
    /// Whether the output is the unprocessed input.
    bypass: AtomicBool,
    /// Latency in samples of the linear-phase mode at the prepared rate, or zero while it is not prepared.
    linear_latency: AtomicU32,
    /// Tail in samples of the linear-phase mode at the prepared rate, or zero while it is not prepared.
    linear_tail: AtomicU32,
    /// Index of the layout of the main input and output.
    layout: AtomicU8,
    /// Output meters and scope queue.
    monitoring: Monitoring,
}

/// Atomic trims of one band.
#[derive(Debug)]
struct BandState {
    /// Bits of the Mid gain in decibels.
    mid_decibels: AtomicU32,
    /// Bits of the Side gain in decibels.
    side_decibels: AtomicU32,
    /// Bits of Width.
    width: AtomicU32,
    /// Whether the band is soloed.
    solo: AtomicBool,
    /// Swap L/R of this band.
    swap: AtomicBool,
    /// Invert Left of this band.
    invert_left: AtomicBool,
    /// Invert Right of this band.
    invert_right: AtomicBool,
}

impl SharedState {
    /// Starts with neutral parameters and the shared side of the monitoring.
    pub(crate) fn new(monitoring: Monitoring) -> Self {
        let neutral = StripParameters::default();
        Self {
            mid_decibels: atomic(neutral.mid_decibels),
            side_decibels: atomic(neutral.side_decibels),
            width: atomic(neutral.width),
            recover_percent: atomic(neutral.recover_percent),
            pan_percent: atomic(neutral.pan_percent),
            output_decibels: atomic(neutral.output_decibels),
            crossovers: neutral.crossovers.map(atomic),
            bands: neutral.bands.map(|band| BandState::new(&band)),
            band_count: AtomicU8::new(neutral.band_count as u8),
            linear_phase: AtomicBool::new(neutral.phase_mode == PhaseMode::Linear),
            steep_slope: AtomicBool::new(neutral.slope == CrossoverSlope::Decibels48),
            pan_law: AtomicU8::new(neutral.pan_law as u8),
            listen: AtomicU8::new(neutral.listen as u8),
            swap: AtomicBool::new(neutral.swap),
            invert_left: AtomicBool::new(neutral.invert_left),
            invert_right: AtomicBool::new(neutral.invert_right),
            delta: AtomicBool::new(neutral.delta),
            mono: AtomicBool::new(neutral.mono),
            bypass: AtomicBool::new(neutral.bypass),
            linear_latency: AtomicU32::new(0),
            linear_tail: AtomicU32::new(0),
            layout: AtomicU8::new(StripLayout::default() as u8),
            monitoring,
        }
    }

    /// Publishes parameters for the next block, clamped to their ranges, without allocating or locking.
    /// A non-finite number keeps the value published before it.
    pub fn set_parameters(&self, parameters: &StripParameters) {
        store(
            &self.mid_decibels,
            parameters.mid_decibels,
            GAIN_OFF_DECIBELS,
            GAIN_MAX_DECIBELS,
        );
        store(
            &self.side_decibels,
            parameters.side_decibels,
            GAIN_OFF_DECIBELS,
            GAIN_MAX_DECIBELS,
        );
        store(&self.width, parameters.width, 0.0, WIDTH_MAX);
        store(
            &self.recover_percent,
            parameters.recover_percent,
            0.0,
            RECOVER_MAX_PERCENT,
        );
        store(
            &self.pan_percent,
            parameters.pan_percent,
            -PAN_MAX_PERCENT,
            PAN_MAX_PERCENT,
        );
        store(
            &self.output_decibels,
            parameters.output_decibels,
            OUTPUT_MIN_DECIBELS,
            OUTPUT_MAX_DECIBELS,
        );
        for (slot, &frequency) in self.crossovers.iter().zip(&parameters.crossovers) {
            store(slot, frequency, CROSSOVER_MIN_HERTZ, CROSSOVER_MAX_HERTZ);
        }
        for (state, band) in self.bands.iter().zip(&parameters.bands) {
            state.set(band);
        }
        let band_count = parameters.band_count.clamp(MIN_BANDS, MAX_BANDS);
        self.band_count.store(band_count as u8, Ordering::Relaxed);
        self.linear_phase
            .store(parameters.phase_mode == PhaseMode::Linear, Ordering::Relaxed);
        self.steep_slope
            .store(parameters.slope == CrossoverSlope::Decibels48, Ordering::Relaxed);
        self.pan_law.store(parameters.pan_law as u8, Ordering::Relaxed);
        self.listen.store(parameters.listen as u8, Ordering::Relaxed);
        self.swap.store(parameters.swap, Ordering::Relaxed);
        self.invert_left.store(parameters.invert_left, Ordering::Relaxed);
        self.invert_right.store(parameters.invert_right, Ordering::Relaxed);
        self.delta.store(parameters.delta, Ordering::Relaxed);
        self.mono.store(parameters.mono, Ordering::Relaxed);
        self.bypass.store(parameters.bypass, Ordering::Relaxed);
    }

    /// Returns the published parameters.
    #[must_use]
    pub fn parameters(&self) -> StripParameters {
        StripParameters {
            mid_decibels: load(&self.mid_decibels),
            side_decibels: load(&self.side_decibels),
            width: load(&self.width),
            recover_percent: load(&self.recover_percent),
            pan_percent: load(&self.pan_percent),
            output_decibels: load(&self.output_decibels),
            crossovers: self.crossovers.each_ref().map(load),
            bands: self.bands.each_ref().map(BandState::parameters),
            band_count: usize::from(self.band_count.load(Ordering::Relaxed)),
            phase_mode: self.phase_mode(),
            slope: if self.steep_slope.load(Ordering::Relaxed) {
                CrossoverSlope::Decibels48
            } else {
                CrossoverSlope::Decibels24
            },
            pan_law: PanLaw::from_index(usize::from(self.pan_law.load(Ordering::Relaxed))),
            listen: Listen::from_index(usize::from(self.listen.load(Ordering::Relaxed))),
            swap: self.swap.load(Ordering::Relaxed),
            invert_left: self.invert_left.load(Ordering::Relaxed),
            invert_right: self.invert_right.load(Ordering::Relaxed),
            delta: self.delta.load(Ordering::Relaxed),
            mono: self.mono.load(Ordering::Relaxed),
            bypass: self.bypass.load(Ordering::Relaxed),
        }
    }

    /// Returns the latency and tail of the linear-phase mode at the prepared sample rate, whichever mode is published,
    /// or zeros while the processor is not prepared.
    #[must_use]
    pub fn linear_processing(&self) -> PreparedProcessing {
        PreparedProcessing {
            latency_samples: self.linear_latency.load(Ordering::Relaxed),
            tail_samples: self.linear_tail.load(Ordering::Relaxed),
        }
    }

    /// Returns the latency and tail of the published phase mode at the prepared sample rate.
    ///
    /// They change as soon as the mode is published, ahead of the audio that fades to it,
    /// so the host adapter can report a changed latency from the thread that publishes the parameters.
    #[must_use]
    pub fn prepared_processing(&self) -> PreparedProcessing {
        match self.phase_mode() {
            PhaseMode::Linear => self.linear_processing(),
            PhaseMode::Minimum => PreparedProcessing::default(),
        }
    }

    /// Returns the crossover frequencies in hertz that the published ones play at, in order and kept apart.
    /// A change of one crossover can move the others, so an editor shows these instead of the requested ones.
    #[must_use]
    pub fn applied_crossovers(&self) -> [f32; CROSSOVER_COUNT] {
        order_crossovers(self.crossovers.each_ref().map(load)).unwrap_or(DEFAULT_CROSSOVERS)
    }

    /// Returns the channels of the main input and output that the processor was last given.
    /// They decide which controls have an effect, so an editor dims the others.
    #[must_use]
    pub fn layout(&self) -> StripLayout {
        StripLayout::from_index(usize::from(self.layout.load(Ordering::Relaxed)))
    }

    /// Switches the output meters on while an editor shows them. Either change starts without readings.
    pub fn set_metering_enabled(&self, enabled: bool) {
        self.monitoring.set_metering(enabled);
    }

    /// Returns the output readings up to the start of the most recent block, and starts the next peak interval at zero.
    pub fn take_output_meters(&self) -> OutputMeters {
        self.monitoring.take_meters()
    }

    /// Queues the final stereo output while a scope is open and running.
    /// Opening starts a new stream with the next block, so a reopened scope shows no earlier audio.
    pub fn set_scope_enabled(&self, enabled: bool) {
        self.monitoring.set_capture(enabled);
    }

    /// Returns the stream that the audio thread queues or would queue for the scope.
    #[must_use]
    pub fn scope_stream(&self) -> ScopeStream {
        self.monitoring.stream()
    }

    /// Takes up to a number of queued frames, replaces the contents of `frames` with those of a stream,
    /// and returns how many it took, which is less than the limit once the queue is empty.
    ///
    /// Readers exclude each other with a lock that the audio thread never takes.
    pub fn read_scope_frames(&self, stream: ScopeStream, limit: usize, frames: &mut Vec<[f32; 2]>) -> usize {
        self.monitoring.read_frames(stream, limit, frames)
    }

    /// Discards the meter readings and the queued scope audio, such as when the host stops or seeks.
    pub fn invalidate_monitoring(&self) {
        self.monitoring.invalidate();
    }

    /// Returns the monitoring for the processing thread.
    pub(crate) const fn monitoring(&self) -> &Monitoring {
        &self.monitoring
    }

    /// Publishes the channels of the main input and output.
    pub(crate) fn set_layout(&self, layout: StripLayout) {
        self.layout.store(layout as u8, Ordering::Relaxed);
    }

    /// Publishes the latency and tail of the linear-phase mode.
    pub(crate) fn set_linear_processing(&self, prepared: PreparedProcessing) {
        self.linear_latency.store(prepared.latency_samples, Ordering::Relaxed);
        self.linear_tail.store(prepared.tail_samples, Ordering::Relaxed);
    }

    /// Returns the published phase mode.
    fn phase_mode(&self) -> PhaseMode {
        if self.linear_phase.load(Ordering::Relaxed) {
            PhaseMode::Linear
        } else {
            PhaseMode::Minimum
        }
    }
}

impl BandState {
    /// Starts with the trims of a band.
    const fn new(band: &BandParameters) -> Self {
        Self {
            mid_decibels: atomic(band.mid_decibels),
            side_decibels: atomic(band.side_decibels),
            width: atomic(band.width),
            solo: AtomicBool::new(band.solo),
            swap: AtomicBool::new(band.swap),
            invert_left: AtomicBool::new(band.invert_left),
            invert_right: AtomicBool::new(band.invert_right),
        }
    }

    /// Publishes the trims of the band.
    fn set(&self, band: &BandParameters) {
        store(
            &self.mid_decibels,
            band.mid_decibels,
            GAIN_OFF_DECIBELS,
            GAIN_MAX_DECIBELS,
        );
        store(
            &self.side_decibels,
            band.side_decibels,
            GAIN_OFF_DECIBELS,
            GAIN_MAX_DECIBELS,
        );
        store(&self.width, band.width, 0.0, WIDTH_MAX);
        self.solo.store(band.solo, Ordering::Relaxed);
        self.swap.store(band.swap, Ordering::Relaxed);
        self.invert_left.store(band.invert_left, Ordering::Relaxed);
        self.invert_right.store(band.invert_right, Ordering::Relaxed);
    }

    /// Returns the published trims of the band.
    fn parameters(&self) -> BandParameters {
        BandParameters {
            mid_decibels: load(&self.mid_decibels),
            side_decibels: load(&self.side_decibels),
            width: load(&self.width),
            solo: self.solo.load(Ordering::Relaxed),
            swap: self.swap.load(Ordering::Relaxed),
            invert_left: self.invert_left.load(Ordering::Relaxed),
            invert_right: self.invert_right.load(Ordering::Relaxed),
        }
    }
}

/// Stores the bits of a number in an atomic.
const fn atomic(value: f32) -> AtomicU32 {
    AtomicU32::new(value.to_bits())
}

/// Publishes a finite number within a range, and ignores any other.
fn store(slot: &AtomicU32, value: f32, minimum: f32, maximum: f32) {
    if value.is_finite() {
        // Adding zero turns a negative zero into a positive one, so both count as the same target.
        slot.store((value.clamp(minimum, maximum) + 0.0).to_bits(), Ordering::Relaxed);
    }
}

/// Reads a published number.
fn load(slot: &AtomicU32) -> f32 {
    f32::from_bits(slot.load(Ordering::Relaxed))
}
