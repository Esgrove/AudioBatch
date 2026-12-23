//! Four complementary linear-phase bands with independent Mid/Side trims, Width, quadrature Recover, Pan, and Solo.
//!
//! Construction and destruction require stopped callbacks. Real-time setters, reset, and processing never allocate,
//! lock, wake a worker, or destroy heap-backed kernels. Explicit offline mode permits synchronous kernel design.

use plugin_shared_dsp::{
    BankRequest, ControlRamp, CrossoverError, LinearBank, PARTITION_SIZE, StereoMoments, order_crossovers, ramp_samples,
};

/// Crossover frequencies used before the first host request, in Hz.
const DEFAULT_CROSSOVERS: [f32; 3] = [100.0, 500.0, 5000.0];
/// Number of processed bands, each with its own meter.
const BAND_COUNT: usize = 4;
/// Index of the full-band meter, after the band meters.
const FULL_BAND_METER: usize = BAND_COUNT;
/// Number of independent meters: one per band and one for the full-band sum.
const METER_COUNT: usize = BAND_COUNT + 1;

/// Validated finite plain-unit controls for one band, independent of global output gain and Width.
#[derive(Clone, Copy, Debug)]
pub struct BandControls {
    mid_gain: f32,
    side_gain: f32,
    width: f32,
    recover: f32,
    pan: f32,
    solo: bool,
}

/// Frame offsets, counted from the start of the current host block, at which new control targets begin to ramp.
/// An offset beyond the partition being filled carries into later partitions.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ControlOffsets {
    /// Mid, Side, Width, Recover, and Pan of each band.
    pub bands: [[u32; 5]; 4],
    /// Solo-derived audibility of every band.
    pub solo: u32,
    /// Output gain.
    pub gain: u32,
    /// Output Width.
    pub width: u32,
    /// Delta blend.
    pub delta: u32,
    /// Final mono fold, which `Imager` applies after the bands.
    pub mono: u32,
    /// Full-band Mid gain.
    pub full_band_mid: u32,
    /// Full-band Side scale, the product of the full-band Side gain and Width.
    pub full_band_side: u32,
}

/// Streaming audio-thread processor with fixed buffers and background crossover replacement.
pub struct MultibandImager {
    /// Linear-phase crossovers with the delayed dry signal.
    bank: LinearBank<3>,
    /// Control ramps of each band.
    controls: [BandRamps; 4],
    /// Linear Mid gain of the band sum, before output gain and Delta.
    full_band_mid: ControlRamp,
    /// Linear Side scale of the band sum, the full-band Side gain times the full-band Width.
    full_band_side: ControlRamp,
    /// Linear output gain, after the full-band stage.
    output_gain: ControlRamp,
    /// Output Side multiplier, after the full-band stage.
    output_width: ControlRamp,
    /// Delta amount, from the heard output at zero to the processed-minus-dry difference at one.
    delta: ControlRamp,
    /// Correlation and width moments of the bands and the full band.
    correlation: StereoMoments<METER_COUNT>,
    /// Whether an editor requested correlation, which keeps convolution running at neutral settings.
    correlation_enabled: bool,
    /// Input frames collected for the next partition.
    input: [[f32; 2]; PARTITION_SIZE],
    /// Output frames of the last computed partition, returned one per input frame.
    output: [[f32; 2]; PARTITION_SIZE],
    /// Dry reference frames of the last computed partition, aligned with `output`.
    reference: [[f32; 2]; PARTITION_SIZE],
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

/// All finite linear ramps for one band, including the audible factor derived from the complete Solo set.
#[derive(Clone, Copy)]
struct BandRamps {
    mid: ControlRamp,
    side: ControlRamp,
    width: ControlRamp,
    recover: ControlRamp,
    pan: ControlRamp,
    audible: ControlRamp,
}

impl BandControls {
    /// Validates source gains in [0, 16], Width and Recover in [0, 2], and Pan in [-1, 1].
    #[must_use]
    pub fn new(mid_gain: f32, side_gain: f32, width: f32, recover: f32, pan: f32, solo: bool) -> Option<Self> {
        let values = [mid_gain, side_gain, width, recover, pan];
        (values.into_iter().all(f32::is_finite)
            && (0.0..=16.0).contains(&mid_gain)
            && (0.0..=16.0).contains(&side_gain)
            && (0.0..=2.0).contains(&width)
            && (0.0..=2.0).contains(&recover)
            && (-1.0..=1.0).contains(&pan))
        .then_some(Self {
            mid_gain,
            side_gain,
            width,
            recover,
            pan,
            solo,
        })
    }

    /// Returns the linear source Mid trim, before recovery adds its separate contribution.
    #[must_use]
    pub const fn mid_gain(self) -> f32 {
        self.mid_gain
    }

    /// Returns the linear source Side trim, shared by ordinary Side and recovery.
    #[must_use]
    pub const fn side_gain(self) -> f32 {
        self.side_gain
    }

    /// Returns independent stereo Width, applied after the source Side trim.
    #[must_use]
    pub const fn width(self) -> f32 {
        self.width
    }

    /// Returns the removed Side amplitude multiplier recovered into Mid below unity Width, up to two.
    #[must_use]
    pub const fn recover(self) -> f32 {
        self.recover
    }

    /// Returns signal-transfer Pan, negative for left and positive for right.
    #[must_use]
    pub const fn pan(self) -> f32 {
        self.pan
    }

    /// Returns whether this band requests Solo. No Solo or all Solo leaves every band audible.
    #[must_use]
    pub const fn solo(self) -> bool {
        self.solo
    }
}

impl Default for BandControls {
    fn default() -> Self {
        Self {
            mid_gain: 1.0,
            side_gain: 1.0,
            width: 1.0,
            recover: 0.0,
            pan: 0.0,
            solo: false,
        }
    }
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
            controls: [BandRamps::new(); 4],
            full_band_mid: ControlRamp::new(1.0),
            full_band_side: ControlRamp::new(1.0),
            output_gain: ControlRamp::new(1.0),
            output_width: ControlRamp::new(1.0),
            delta: ControlRamp::new(0.0),
            correlation: StereoMoments::new(sample_rate),
            correlation_enabled: false,
            input: [[0.0; 2]; PARTITION_SIZE],
            output: [[0.0; 2]; PARTITION_SIZE],
            reference: [[0.0; 2]; PARTITION_SIZE],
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
        let any_solo = controls.iter().any(|control| control.solo);
        let delay = |offset: u32| self.block_position as u32 + offset;
        let solo = delay(offsets.solo);
        for ((ramps, control), band) in self.controls.iter_mut().zip(controls).zip(offsets.bands) {
            let [mid, side, width, recover, pan] = band.map(delay);
            ramps.mid.set_target_after(control.mid_gain, self.ramp_samples, mid);
            ramps.side.set_target_after(control.side_gain, self.ramp_samples, side);
            ramps.width.set_target_after(control.width, self.ramp_samples, width);
            ramps
                .recover
                .set_target_after(control.recover, self.ramp_samples, recover);
            ramps.pan.set_target_after(control.pan, self.ramp_samples, pan);
            ramps
                .audible
                .set_target_after(f32::from(!any_solo || control.solo), self.ramp_samples, solo);
        }
    }

    /// Sets finite block targets that begin to ramp at the start of the buffered input partition.
    /// Unchanged targets do not restart their 20 ms ramps. Runs without allocation.
    pub fn set_controls(&mut self, controls: [BandControls; 4]) {
        let any_solo = controls.iter().any(|control| control.solo);
        for (ramps, control) in self.controls.iter_mut().zip(controls) {
            ramps.mid.set_target(control.mid_gain, self.ramp_samples);
            ramps.side.set_target(control.side_gain, self.ramp_samples);
            ramps.width.set_target(control.width, self.ramp_samples);
            ramps.recover.set_target(control.recover, self.ramp_samples);
            ramps.pan.set_target(control.pan, self.ramp_samples);
            ramps
                .audible
                .set_target(f32::from(!any_solo || control.solo), self.ramp_samples);
        }
    }

    /// Sets validated output trim, compatibility Width, and Delta targets on the processing owner.
    /// These ramps advance with band controls while computing the next partition, never on returned old audio.
    /// Default controls preserve the existing band-only API and its exact-neutral delayed output.
    /// Returns false for non-finite or out-of-range gain/Width, retaining every previous target.
    pub fn set_output_controls(&mut self, gain: f32, width: f32, delta: bool) -> bool {
        if !gain.is_finite() || !width.is_finite() || !(0.0..=16.0).contains(&gain) || !(0.0..=2.0).contains(&width) {
            return false;
        }
        self.output_gain.set_target(gain, self.ramp_samples);
        self.output_width.set_target(width, self.ramp_samples);
        self.delta.set_target(f32::from(delta), self.ramp_samples);
        true
    }

    /// Sets output targets that begin to ramp at their offsets within the current host block,
    /// with the same validation as `set_output_controls`.
    pub fn set_output_controls_at(&mut self, gain: f32, width: f32, delta: bool, offsets: &ControlOffsets) -> bool {
        if !gain.is_finite() || !width.is_finite() || !(0.0..=16.0).contains(&gain) || !(0.0..=2.0).contains(&width) {
            return false;
        }
        let position = self.block_position as u32;
        self.output_gain
            .set_target_after(gain, self.ramp_samples, position + offsets.gain);
        self.output_width
            .set_target_after(width, self.ramp_samples, position + offsets.width);
        self.delta
            .set_target_after(f32::from(delta), self.ramp_samples, position + offsets.delta);
        true
    }

    /// Sets the linear full-band Mid gain, Side gain, and Width that act on the band sum before output gain and Delta.
    /// Side and Width both scale the summed Side, so they glide as one product over the 20 ms ramp.
    /// Returns false for non-finite or out-of-range values, gains outside [0, 16] or Width outside [0, 2],
    /// retaining every previous target.
    pub fn set_full_band(&mut self, mid_gain: f32, side_gain: f32, width: f32) -> bool {
        if !valid_full_band(mid_gain, side_gain, width) {
            return false;
        }
        self.full_band_mid.set_target(mid_gain, self.ramp_samples);
        self.full_band_side.set_target(side_gain * width, self.ramp_samples);
        true
    }

    /// Sets full-band targets that begin to ramp at their offsets within the current host block,
    /// with the same validation as `set_full_band`.
    pub fn set_full_band_at(&mut self, mid_gain: f32, side_gain: f32, width: f32, offsets: &ControlOffsets) -> bool {
        if !valid_full_band(mid_gain, side_gain, width) {
            return false;
        }
        let position = self.block_position as u32;
        self.full_band_mid
            .set_target_after(mid_gain, self.ramp_samples, position + offsets.full_band_mid);
        self.full_band_side
            .set_target_after(side_gain * width, self.ramp_samples, position + offsets.full_band_side);
        true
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
        self.output.fill([0.0; 2]);
        self.reference.fill([0.0; 2]);
        self.last_reference = [0.0; 2];
        self.bank.reset();
        self.correlation.reset();
        for ramps in &mut self.controls {
            ramps.settle();
        }
        for ramp in [
            &mut self.full_band_mid,
            &mut self.full_band_side,
            &mut self.output_gain,
            &mut self.output_width,
            &mut self.delta,
        ] {
            ramp.settle();
        }
        self.block_position = 0;
    }

    /// Processes one frame through an arbitrary-block adapter with exactly H + 256 samples of latency.
    /// In mono mode only the first input is read, and both returned values contain the processed mono sample.
    #[must_use]
    pub fn process_frame(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let output = self.output.get(self.block_position).copied().unwrap_or_default();
        // Retain this frame's reference before a completed input partition overwrites the output buffers.
        self.last_reference = self.reference.get(self.block_position).copied().unwrap_or_default();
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

    /// Tests whether the full-band stage stays at unity through the next partition, ignoring its Side for mono input.
    const fn full_band_neutral(&self, stereo: bool) -> bool {
        self.full_band_mid.settled_at(1.0) && (!stereo || self.full_band_side.settled_at(1.0))
    }

    /// Tests whether every stage after the bands stays neutral through the next partition,
    /// with Delta settled fully off or fully on.
    const fn output_neutral(&self, stereo: bool) -> bool {
        self.full_band_neutral(stereo)
            && self.output_gain.settled_at(1.0)
            && (!stereo || self.output_width.settled_at(1.0))
            && (self.delta.settled_at(0.0) || self.delta.settled_at(1.0))
    }

    /// Advances shared histories and computes the next partition with one coherent crossover handoff.
    fn process_partition(&mut self) {
        let stereo = self.channels == 2;
        self.bank.push_partition(&self.input, stereo);
        let neutral = self.controls.iter().all(|ramps| ramps.neutral(stereo)) && self.output_neutral(stereo);
        let recovering = stereo && self.controls.iter().any(BandRamps::recovering);
        if !neutral || self.correlation_enabled {
            self.bank.compute(BankRequest {
                lowpasses: true,
                quadrature: recovering,
            });
        }
        if self.correlation_enabled {
            self.observe_correlation(stereo, recovering);
        }
        self.bank.complete_partition();
        if neutral {
            for ((destination, reference), data) in self
                .output
                .iter_mut()
                .zip(&mut self.reference)
                .zip(self.bank.partition())
            {
                let [left, right] = data.dry;
                *reference = [left, if stereo { right } else { left }];
                *destination = if self.delta.settled_at(1.0) {
                    [0.0; 2]
                } else {
                    *reference
                };
            }
            for ramps in &mut self.controls {
                ramps.advance_partition();
            }
            // Settled ramps stay unchanged. A retarget pending for a later partition counts down its delay.
            for _ in 0..PARTITION_SIZE {
                self.full_band_mid.advance();
                self.full_band_side.advance();
                self.output_gain.advance();
                self.output_width.advance();
                self.delta.advance();
            }
        } else {
            self.mix_partition(stereo, recovering);
        }
    }

    /// Observes existing filter outputs with copied control ramps, leaving the audio path's arithmetic untouched.
    /// Neutral monitoring still computes band outputs, but exact delayed PCM and ramp advancement remain independent.
    /// The full-band meter sums the panned bands and applies the full-band stage, before output gain and Delta.
    #[expect(
        clippy::manual_midpoint,
        reason = "The meter observes the audio path's Mid/Side arithmetic order"
    )]
    fn observe_correlation(&mut self, stereo: bool, recovering: bool) {
        let mut controls = self.controls;
        let mut full_band_mid = self.full_band_mid;
        let mut full_band_side = self.full_band_side;
        for data in self.bank.partition() {
            let full_band_mid_gain = full_band_mid.advance();
            let full_band_side_gain = full_band_side.advance();
            let mut sum_left = 0.0;
            let mut sum_right = 0.0;
            let [dry_left, dry_right] = data.dry;
            let dry_mid = if stereo { (dry_left + dry_right) * 0.5 } else { dry_left };
            let dry_side = if stereo { (dry_left - dry_right) * 0.5 } else { 0.0 };
            for (band, ramps) in controls.iter_mut().enumerate() {
                let mut mid_gain = ramps.mid.advance();
                let source_side = ramps.side.advance();
                let width = ramps.width.advance();
                let recover = ramps.recover.advance();
                let pan = ramps.pan.advance();
                let audible = ramps.audible.advance();
                let ordinary_mid = band_sample(data.mid, dry_mid, band);
                let ordinary_side = if stereo {
                    band_sample(data.side, dry_side, band)
                } else {
                    0.0
                };
                let mut side_gain = source_side * width;
                let mut recovery_gain = source_side * recover * (1.0 - width).max(0.0);
                mid_gain *= audible;
                side_gain *= audible;
                recovery_gain *= audible;
                let mid = mid_gain * ordinary_mid;
                let side = if stereo { side_gain * ordinary_side } else { 0.0 };
                let recovered = if recovering {
                    recovery_gain * band_sample(data.quadrature, data.quadrature_full, band)
                } else {
                    0.0
                };
                let [left, right] = if stereo {
                    let left = (mid + recovered) + side;
                    let right = (mid + recovered) - side;
                    let to_right = pan.max(0.0);
                    let to_left = (-pan).max(0.0);
                    [
                        right.mul_add(to_left, left * (1.0 - to_right)),
                        left.mul_add(to_right, right * (1.0 - to_left)),
                    ]
                } else {
                    [mid; 2]
                };
                self.correlation.push(band, left, right);
                sum_left += left;
                sum_right += right;
            }
            let mid = (sum_left + sum_right) * 0.5 * full_band_mid_gain;
            let side = if stereo {
                (sum_left - sum_right) * 0.5 * full_band_side_gain
            } else {
                0.0
            };
            self.correlation.push(FULL_BAND_METER, mid + side, mid - side);
        }
        self.correlation.publish();
    }

    /// Mixes processed bands and their ordinary Solo-only dry reference from the same convolved partition.
    /// Both sums share each audible ramp value, while fully audible partitions retain the exact delayed original.
    /// Every control advances exactly once per sample, without allocating or adding convolution history.
    #[expect(
        clippy::manual_midpoint,
        clippy::suboptimal_flops,
        reason = "Preserve the reference Mid/Side and output-gain/Delta evaluation order"
    )]
    fn mix_partition(&mut self, stereo: bool, recovering: bool) {
        let centered = self.controls.iter().all(|ramps| ramps.pan.settled_at(0.0));
        // A panned sum skips the full-band Mid/Side round trip only
        // while the stage stays at unity for the whole partition,
        // since converting a panned sum to Mid/Side and back is not bit-exact.
        let full_band_neutral = self.full_band_neutral(stereo);
        let neutral_output = self.output_neutral(stereo);
        let partition = self.bank.partition();
        for ((destination, reference), data) in self.output.iter_mut().zip(&mut self.reference).zip(partition) {
            let [dry_left, dry_right] = data.dry;
            let dry_mid = if stereo { (dry_left + dry_right) * 0.5 } else { dry_left };
            let dry_side = if stereo { (dry_left - dry_right) * 0.5 } else { 0.0 };
            let mut mid_sum = 0.0;
            let mut side_sum = 0.0;
            let mut recovered_sum = 0.0;
            let mut left_sum = 0.0;
            let mut right_sum = 0.0;
            let mut reference_mid = 0.0;
            let mut reference_side = 0.0;
            let mut unsoloed = true;
            for (band, ramps) in self.controls.iter_mut().enumerate() {
                let mut mid_gain = ramps.mid.advance();
                let source_side = ramps.side.advance();
                let width = ramps.width.advance();
                let recover = ramps.recover.advance();
                let pan = ramps.pan.advance();
                let audible = ramps.audible.advance();
                unsoloed &= ramps.audible.settled_at(1.0);
                let ordinary_mid = band_sample(data.mid, dry_mid, band);
                let ordinary_side = if stereo {
                    band_sample(data.side, dry_side, band)
                } else {
                    0.0
                };
                let selected_mid = audible * ordinary_mid;
                let selected_side = audible * ordinary_side;
                reference_mid += selected_mid;
                reference_side += selected_side;
                let mut side_gain = source_side * width;
                let mut recovery_gain = source_side * recover * (1.0 - width).max(0.0);
                mid_gain *= audible;
                side_gain *= audible;
                recovery_gain *= audible;
                let mid = mid_gain * ordinary_mid;
                let side = if stereo { side_gain * ordinary_side } else { 0.0 };
                let recovered = if recovering {
                    recovery_gain * band_sample(data.quadrature, data.quadrature_full, band)
                } else {
                    0.0
                };
                if centered || !stereo {
                    mid_sum += mid;
                    side_sum += side;
                    recovered_sum += recovered;
                } else {
                    let left = (mid + recovered) + side;
                    let right = (mid + recovered) - side;
                    let to_right = pan.max(0.0);
                    let to_left = (-pan).max(0.0);
                    left_sum += right.mul_add(to_left, left * (1.0 - to_right));
                    right_sum += left.mul_add(to_right, right * (1.0 - to_left));
                }
            }
            let full_band_mid = self.full_band_mid.advance();
            let full_band_side = self.full_band_side.advance();
            let gain = self.output_gain.advance();
            let width = self.output_width.advance();
            let delta = self.delta.advance();
            *destination = if neutral_output && unsoloed && self.controls.iter().all(|ramps| ramps.neutral(stereo)) {
                [dry_left, if stereo { dry_right } else { dry_left }]
            } else if !stereo {
                // Mono input has no Side, so only the full-band Mid acts. Multiplying by its unity value is exact.
                [mid_sum * full_band_mid; 2]
            } else if centered {
                // The centred sum is already Mid and Side, and multiplying by unity full-band gains is exact.
                let mid = (if recovering { mid_sum + recovered_sum } else { mid_sum }) * full_band_mid;
                let side = side_sum * full_band_side;
                [mid + side, mid - side]
            } else if full_band_neutral {
                [left_sum, right_sum]
            } else {
                let mid = (left_sum + right_sum) * 0.5 * full_band_mid;
                let side = (left_sum - right_sum) * 0.5 * full_band_side;
                [mid + side, mid - side]
            };
            *reference = if unsoloed {
                [dry_left, if stereo { dry_right } else { dry_left }]
            } else if stereo {
                [reference_mid + reference_side, reference_mid - reference_side]
            } else {
                [reference_mid; 2]
            };
            // Unity compatibility Width must not introduce another Mid/Side cancellation after band reconstruction.
            if stereo && width.to_bits() != 1.0_f32.to_bits() {
                let [left, right] = *destination;
                let mid = (left + right) * 0.5;
                let side = (left - right) * (0.5 * width);
                *destination = [mid + side, mid - side];
            }
            if gain.to_bits() != 1.0_f32.to_bits() || delta.to_bits() != 0.0_f32.to_bits() {
                for (sample, &dry) in destination.iter_mut().zip(reference.iter()) {
                    *sample = *sample * gain - delta * dry;
                }
            }
        }
    }
}

impl BandRamps {
    /// Starts with neutral controls and every band audible.
    const fn new() -> Self {
        Self {
            mid: ControlRamp::new(1.0),
            side: ControlRamp::new(1.0),
            width: ControlRamp::new(1.0),
            recover: ControlRamp::new(0.0),
            pan: ControlRamp::new(0.0),
            audible: ControlRamp::new(1.0),
        }
    }

    /// Settles even currently ineffective stereo controls, so cold starts apply saved targets to pre-ringing.
    fn settle(&mut self) {
        for ramp in [
            &mut self.mid,
            &mut self.side,
            &mut self.width,
            &mut self.recover,
            &mut self.pan,
            &mut self.audible,
        ] {
            ramp.settle();
        }
    }

    /// Tests the exact-neutral shortcut, ignoring controls with no contribution in mono.
    const fn neutral(&self, stereo: bool) -> bool {
        self.mid.settled_at(1.0)
            && self.audible.settled_at(1.0)
            && (!stereo || (self.side.settled_at(1.0) && self.width.settled_at(1.0) && self.pan.settled_at(0.0)))
    }

    /// Tests whether recovered Side can contribute at any sample of the next partition.
    /// Includes current and target ramps, keeping activation and deactivation histories continuous.
    /// A band whose Side trim or audibility stays at zero multiplies its recovered Side by zero, so it needs none.
    fn recovering(&self) -> bool {
        self.width.lowest() < 1.0
            && self.recover.highest() > 0.0
            && self.side.highest() > 0.0
            && self.audible.highest() > 0.0
    }

    /// Advances ineffective control ramps even when exact-neutral output needs no filter outputs.
    fn advance_partition(&mut self) {
        for _ in 0..PARTITION_SIZE {
            self.mid.advance();
            self.side.advance();
            self.width.advance();
            self.recover.advance();
            self.pan.advance();
            self.audible.advance();
        }
    }
}

/// Accepts finite full-band gains in [0, 16] and Width in [0, 2], the ranges of the band controls.
fn valid_full_band(mid_gain: f32, side_gain: f32, width: f32) -> bool {
    [mid_gain, side_gain, width].into_iter().all(f32::is_finite)
        && (0.0..=16.0).contains(&mid_gain)
        && (0.0..=16.0).contains(&side_gain)
        && (0.0..=2.0).contains(&width)
}

/// Returns one amplitude-complementary band from the common-delay lowpass outputs.
fn band_sample([low, low_mid, high_mid]: [f32; 3], delayed: f32, band: usize) -> f32 {
    match band {
        0 => low,
        1 => low_mid - low,
        2 => high_mid - low_mid,
        _ => delayed - high_mid,
    }
}

#[cfg(test)]
mod test_recovering {
    use super::BandRamps;

    /// Returns ramps whose Width and Recover call for the quadrature outputs.
    fn recovering_ramps() -> BandRamps {
        let mut ramps = BandRamps::new();
        ramps.width.set_target(0.5, 0);
        ramps.recover.set_target(1.0, 0);
        ramps
    }

    #[test]
    fn needs_removed_side_and_recovery() {
        assert!(recovering_ramps().recovering());
        assert!(!BandRamps::new().recovering());
        let mut unity_width = recovering_ramps();
        unity_width.width.set_target(1.0, 0);
        assert!(!unity_width.recovering());
        let mut no_recovery = recovering_ramps();
        no_recovery.recover.set_target(0.0, 0);
        assert!(!no_recovery.recovering());
    }

    #[test]
    fn a_silent_side_or_band_needs_no_recovery() {
        let mut side_off = recovering_ramps();
        side_off.side.set_target(0.0, 0);
        assert!(!side_off.recovering());
        let mut muted = recovering_ramps();
        muted.audible.set_target(0.0, 0);
        assert!(!muted.recovering());
    }

    #[test]
    fn a_ramp_from_or_to_silence_keeps_recovering() {
        let mut fading_out = recovering_ramps();
        fading_out.side.set_target(0.0, 960);
        assert!(fading_out.recovering());
        let mut fading_in = recovering_ramps();
        fading_in.side.set_target(0.0, 0);
        fading_in.side.set_target_after(1.0, 960, 100);
        assert!(fading_in.recovering());
    }
}
