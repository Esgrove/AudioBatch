//! Four complementary bands with independent Mid/Side trims, Width, quadrature Recover, Pan, and Solo.
//!
//! The bands come from the linear-phase crossover bank or from the zero-latency minimum-phase split,
//! and a change between them fades through silence, because the two paths are not time-aligned.
//!
//! Construction and destruction require stopped callbacks. Real-time setters, reset, and processing never allocate,
//! lock, wake a worker, or destroy heap-backed kernels. Explicit offline mode permits synchronous kernel design.

use plugin_shared_dsp::{
    BankRequest, ControlRamp, CrossoverError, LinearBank, PARTITION_SIZE, PhaseMode, PhaseSelection, PhaseSwitch,
    StereoMoments, order_crossovers, ramp_samples,
};

use crate::controls::{BandControls, ControlOffsets, MixRamps};
use crate::minimum_phase::MinimumPhaseSplit;
use crate::mixer::{METER_COUNT, MixPlan, MixedFrame, mix_frame, observe_frame};

/// Crossover frequencies used before the first host request, in Hz.
const DEFAULT_CROSSOVERS: [f32; 3] = [100.0, 500.0, 5000.0];

/// Streaming audio-thread processor with fixed buffers and background crossover replacement.
pub struct MultibandImager {
    /// Linear-phase crossovers with the delayed dry signal.
    bank: LinearBank<3>,
    /// Minimum-phase crossovers with the allpassed signal that their bands sum to.
    split: MinimumPhaseSplit,
    /// Active and requested phase mode and slope, and the fades between them.
    phase: PhaseSwitch,
    /// Weight of the processed minimum-phase output against the dry input, zero while bypassed.
    wet: ControlRamp,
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
    /// Index of the next frame within the current linear-phase partition, zero in minimum-phase mode.
    block_position: usize,
    /// Minimum-phase frames since the idle bank last adopted kernels and the meters last published.
    minimum_position: usize,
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
        let phase = PhaseSelection::default();
        Ok(Self {
            bank: LinearBank::new(DEFAULT_CROSSOVERS, sample_rate)?,
            split: MinimumPhaseSplit::new(sample_rate, DEFAULT_CROSSOVERS, phase.slope),
            phase: PhaseSwitch::new(sample_rate, phase),
            wet: ControlRamp::new(1.0),
            ramps: MixRamps::new(),
            correlation: StereoMoments::new(sample_rate),
            correlation_enabled: false,
            input: [[0.0; 2]; PARTITION_SIZE],
            output: [MixedFrame::default(); PARTITION_SIZE],
            last_reference: [0.0; 2],
            block_position: 0,
            minimum_position: 0,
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

    /// Requests a phase mode and a minimum-phase crossover slope.
    /// The output switches to them from its next frame, with a fade out and in.
    /// The slope is unused in linear-phase mode, so a change there needs no fade.
    pub const fn set_phase(&mut self, selection: PhaseSelection) {
        self.phase.request(selection);
    }

    /// Returns the phase mode and slope that the output currently comes from.
    #[must_use]
    pub const fn active_phase(&self) -> PhaseSelection {
        self.phase.active()
    }

    /// Sets whether the minimum-phase output crossfades to the dry input, which passes unchanged once settled.
    ///
    /// Neutral controls bypass the linear-phase mode instead, since they return the delayed input bit for bit,
    /// so the crossfade jumps to its target there.
    pub fn set_bypassed(&mut self, bypassed: bool) {
        let target = f32::from(!bypassed);
        match self.phase.active().mode {
            PhaseMode::Linear => self.wet = ControlRamp::new(target),
            PhaseMode::Minimum => self.wet.set_target(target, self.ramp_samples),
        }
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
    /// The minimum-phase crossovers glide to it on the processing thread.
    /// Explicit offline mode designs synchronously here, before the next partition boundary.
    /// Returns false for invalid requests or an offline design error, retaining the accepted request.
    pub fn set_crossovers(&mut self, crossovers: [f32; 3]) -> bool {
        let Some(ordered) = order_crossovers(crossovers) else {
            return false;
        };
        self.split.set_crossovers(ordered);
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
    /// A pending change of the phase mode or the slope completes without a fade.
    /// Hosts serialize reset against processing, and no worker accesses these audio-owned buffers.
    pub fn reset(&mut self) {
        let previous = self.phase.active().mode;
        self.phase.settle();
        self.ramps.settle();
        self.last_reference = [0.0; 2];
        self.start_path(previous);
    }

    /// Processes one frame in the active phase mode, with the latency that `latency_samples` reports for it.
    /// In mono mode only the first input is read, and both returned values contain the processed mono sample.
    #[must_use]
    pub fn process_frame(&mut self, mut frame: [f32; 2]) -> [f32; 2] {
        let mode = self.phase.active().mode;
        let length = self.phase.begin_segment(1);
        self.phase.fade_input(std::slice::from_mut(&mut frame));
        let MixedFrame {
            mut output,
            mut reference,
        } = match mode {
            PhaseMode::Linear => self.process_linear(frame),
            PhaseMode::Minimum => self.process_minimum(frame),
        };
        self.phase.fade_output(std::slice::from_mut(&mut output));
        self.phase.fade_output(std::slice::from_mut(&mut reference));
        self.last_reference = reference;
        if self.phase.advance(length) {
            self.start_path(mode);
        }
        output
    }

    /// Returns the ordinary dry reference aligned with the most recent `process_frame` or `process_mono` output.
    /// It is the delayed input in linear-phase mode, and the sum of the unprocessed bands in minimum-phase mode.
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

    /// Returns the latency of the requested phase mode, independent of controls and crossover requests.
    #[must_use]
    pub const fn latency_samples(&self) -> usize {
        self.latency_samples_for(self.phase.requested().mode)
    }

    /// Returns the latency of a phase mode:
    /// the FIR center delay plus one adapter partition in linear-phase mode, and zero in minimum-phase mode.
    #[must_use]
    pub const fn latency_samples_for(&self, mode: PhaseMode) -> usize {
        match mode {
            PhaseMode::Linear => self.bank.latency_samples(),
            PhaseMode::Minimum => 0,
        }
    }

    /// Returns the tail of the requested phase mode.
    #[must_use]
    pub const fn tail_samples(&self) -> usize {
        self.tail_samples_for(self.phase.requested().mode)
    }

    /// Returns the ringing of a phase mode beyond the latency-compensated endpoint:
    /// the conservative FIR ringing in linear-phase mode,
    /// and none in minimum-phase mode, as hosts expect of recursive filters without latency.
    #[must_use]
    pub const fn tail_samples_for(&self, mode: PhaseMode) -> usize {
        match mode {
            PhaseMode::Linear => self.bank.tail_samples(),
            PhaseMode::Minimum => 0,
        }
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

    /// Buffers one frame for the linear-phase bank and returns the frame that completed its latency.
    #[inline]
    fn process_linear(&mut self, frame: [f32; 2]) -> MixedFrame {
        // Copy the frame before a completed input partition overwrites the output buffer.
        let mixed = self.output.get(self.block_position).copied().unwrap_or_default();
        if let Some(destination) = self.input.get_mut(self.block_position) {
            *destination = frame;
        }
        self.block_position += 1;
        if self.block_position == PARTITION_SIZE {
            self.process_partition();
            self.block_position = 0;
        }
        mixed
    }

    /// Splits and mixes one frame without latency, and crossfades it with the dry input while bypass changes.
    fn process_minimum(&mut self, frame: [f32; 2]) -> MixedFrame {
        let stereo = self.channels == 2;
        self.split.set_recovering(stereo && self.ramps.recovery_engaged());
        let data = self.split.process(frame, stereo);
        let plan = MixPlan::new(&self.ramps, stereo);
        let levels = self.ramps.advance();
        if self.correlation_enabled {
            observe_frame(&mut self.correlation, &levels, &data, plan);
        }
        let mut mixed = mix_frame(&levels, &self.ramps, &data, plan);
        let wet = self.wet.advance();
        if wet.to_bits() != 1.0_f32.to_bits() {
            let [left, right] = frame;
            let input = [left, if stereo { right } else { left }];
            if wet.to_bits() == 0.0_f32.to_bits() {
                mixed.output = input;
            } else {
                for (sample, dry) in mixed.output.iter_mut().zip(input) {
                    *sample = wet.mul_add(*sample, (1.0 - wet) * dry);
                }
            }
        }
        self.minimum_position += 1;
        if self.minimum_position == PARTITION_SIZE {
            self.minimum_position = 0;
            // The idle bank follows the crossovers, so a switch to linear phase starts with the newest ones.
            self.bank.adopt_finished_kernels();
            if self.correlation_enabled {
                self.correlation.publish();
            }
        }
        mixed
    }

    /// Starts the active phase mode and slope without history, while the output is silent between the switch fades.
    /// Clears both paths and starts a new partition, so the control ramps start without delay.
    /// A bank that was idle in the previous mode starts with the newest finished kernels.
    fn start_path(&mut self, previous: PhaseMode) {
        if previous == PhaseMode::Minimum {
            self.bank.adopt_finished_kernels();
        }
        self.split.set_slope(self.phase.active().slope);
        self.split
            .set_recovering(self.channels == 2 && self.ramps.recovery_engaged());
        self.split.reset();
        self.bank.reset();
        self.input.fill([0.0; 2]);
        self.output.fill(MixedFrame::default());
        self.block_position = 0;
        self.minimum_position = 0;
        self.wet.settle();
        self.correlation.reset();
    }

    /// Advances shared histories and computes the next partition with one coherent crossover handoff.
    ///
    /// Metering runs on copied ramps, so it leaves the arithmetic of the audio path untouched.
    fn process_partition(&mut self) {
        let stereo = self.channels == 2;
        self.bank.push_partition(&self.input, stereo);
        let plan = MixPlan::new(&self.ramps, stereo);
        let neutral = plan.output_neutral && self.ramps.bands_neutral(stereo);
        let steady = self.ramps.steady();
        if !neutral || self.correlation_enabled {
            self.bank.compute(BankRequest {
                lowpasses: true,
                quadrature: plan.recovering,
                quadrature_mid: plan.recovering && self.ramps.needs_quadrature_mid(),
            });
        }
        if self.correlation_enabled {
            let mut ramps = self.ramps;
            if steady {
                let levels = ramps.advance();
                for data in self.bank.partition() {
                    observe_frame(&mut self.correlation, &levels, data, plan);
                }
            } else {
                for data in self.bank.partition() {
                    observe_frame(&mut self.correlation, &ramps.advance(), data, plan);
                }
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
            if !steady {
                self.ramps.advance_partition();
            }
        } else if steady {
            let mut ramps = self.ramps;
            let levels = ramps.advance();
            for (frame, data) in self.output.iter_mut().zip(self.bank.partition()) {
                *frame = mix_frame(&levels, &ramps, data, plan);
            }
        } else {
            for (frame, data) in self.output.iter_mut().zip(self.bank.partition()) {
                let levels = self.ramps.advance();
                *frame = mix_frame(&levels, &self.ramps, data, plan);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BandControls, ControlOffsets, MultibandImager, PARTITION_SIZE};

    /// Swap alone uses only quadrature Side. An inversion at the last frame and its fade out need warm Mid.
    #[test]
    fn quadrature_mid_follows_pending_and_fading_polarity() {
        let mut imager = MultibandImager::new(48_000.0).expect("imager");
        let controls = |invert| {
            let mut bands = [BandControls::default(); 4];
            bands[1] = BandControls::new(0.0, 1.0, 0.0, 1.0, 0.0, true)
                .expect("recovery")
                .with_channels(true, invert, false);
            bands
        };
        imager.set_controls(controls(false));
        imager.reset();
        let mut position = 0;
        let mut push = |imager: &mut MultibandImager| {
            for _ in 0..PARTITION_SIZE {
                let sample = (position as f32 * 0.037).sin();
                let _ = imager.process_frame([sample, sample * 0.5]);
                position += 1;
            }
        };
        for _ in 0..24 {
            push(&mut imager);
        }
        assert!(
            imager
                .bank
                .partition()
                .iter()
                .any(|frame| frame.quadrature_full.abs() > 0.1)
        );
        assert!(
            imager
                .bank
                .partition()
                .iter()
                .all(|frame| frame.quadrature_mid_full == 0.0)
        );
        let mut offsets = ControlOffsets::default();
        offsets.channels[1][1] = PARTITION_SIZE as u32 - 1;
        imager.set_controls_at(controls(true), &offsets);
        push(&mut imager);
        // The input Mid is three times its Side. Check the shifted band through the entire fade,
        // not just the full-band filter or the first partition that needed it.
        let check_mid = |imager: &MultibandImager| {
            let mut peak = 0.0_f32;
            for frame in imager.bank.partition() {
                let mid = frame.quadrature_mid[1] - frame.quadrature_mid[0];
                let side = frame.quadrature[1] - frame.quadrature[0];
                assert!(side.mul_add(-3.0, mid).abs() < 1e-6);
                peak = peak.max(mid.abs());
            }
            assert!(peak > 0.1);
        };
        check_mid(&imager);
        imager.set_controls(controls(false));
        for _ in 0..4 {
            push(&mut imager);
            check_mid(&imager);
        }
        push(&mut imager);
        assert!(
            imager
                .bank
                .partition()
                .iter()
                .all(|frame| frame.quadrature_mid_full == 0.0)
        );
    }
}
