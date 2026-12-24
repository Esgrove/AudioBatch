//! Linear-phase processing of one sample at a time, behind the latency of the shared crossover bank.

use plugin_shared_dsp::{BandSignal, BankRequest, BankSample, CrossoverError, LinearBank, PARTITION_SIZE};

use crate::controls::{BandSet, StripControls, StripValues, is_unity, is_zero};
use crate::parameters::{CROSSOVER_COUNT, MAX_BANDS};
use crate::stages::{BandGains, InputControls, MidSide, mono_output_stage, output_stage};

/// The strip with the crossovers and the quadrature filter of the linear-phase bank.
///
/// The bank works in partitions, so the strip fills one with its input while it reads the previous one out.
/// The band filters of a partition are computed when the controls of one of its samples first need them,
/// from history that the bank keeps either way, so computing them late gives the same samples as early.
pub struct LinearPhaseStrip {
    /// Crossovers and quadrature filter with their shared history.
    bank: LinearBank<CROSSOVER_COUNT>,
    /// Partition being filled, after the swap and the polarities.
    entering: Box<[[f32; 2]; PARTITION_SIZE]>,
    /// Unprocessed frames of the partition being filled.
    raw: Box<[RawFrame; PARTITION_SIZE]>,
    /// Unprocessed frames that belong to the partition being read out.
    delayed: Box<[RawFrame; PARTITION_SIZE]>,
    /// Ring that delays the unprocessed frames by the half length of the kernels.
    ring: Vec<RawFrame>,
    /// Index of the oldest frame of the ring.
    ring_position: usize,
    /// Index of the current frame within its partition.
    position: usize,
    /// Filter outputs that the partition being read out already holds.
    computed: BankRequest,
}

/// One unprocessed frame with the input stage that it entered the filters through.
#[derive(Clone, Copy, Debug, Default)]
struct RawFrame {
    /// Frame as it arrived.
    dry: [f32; 2],
    /// Swap and polarities of the frame.
    stage: InputControls,
}

/// What the bands do in one sample.
#[derive(Clone, Copy)]
struct BandUse {
    /// Whether any band of the audible splits is trimmed or muted, so the output needs the split.
    /// Untouched bands sum to the delayed input, which plays without them exactly.
    split: bool,
    /// Bands in the widest split still contributing during a topology change.
    band_count: usize,
    /// Whether the solos mute or fade any band of the audible splits.
    muted: bool,
}

impl LinearPhaseStrip {
    /// Allocates every buffer, designs the kernels for the crossover targets, and starts the design thread.
    ///
    /// # Errors
    ///
    /// Returns an error for an unsupported sample rate or when the design thread cannot start.
    pub fn new(controls: &StripControls, sample_rate: f32) -> Result<Self, CrossoverError> {
        let bank = LinearBank::new(controls.crossover_targets(), sample_rate)?;
        let ring = vec![RawFrame::default(); bank.tail_samples()];
        let mut strip = Self {
            bank,
            entering: Box::new([[0.0; 2]; PARTITION_SIZE]),
            raw: Box::new([RawFrame::default(); PARTITION_SIZE]),
            delayed: Box::new([RawFrame::default(); PARTITION_SIZE]),
            ring,
            ring_position: 0,
            position: 0,
            computed: BankRequest::default(),
        };
        strip.reset(controls);
        Ok(strip)
    }

    /// Returns the latency in samples: the half length of the kernels and one partition.
    pub const fn latency_samples(&self) -> usize {
        self.bank.latency_samples()
    }

    /// Returns the ringing beyond the latency in samples: the half length of the kernels.
    pub const fn tail_samples(&self) -> usize {
        self.bank.tail_samples()
    }

    /// Selects whether crossover kernels are designed on the processing thread, for offline rendering.
    ///
    /// # Errors
    ///
    /// Returns an error when the design of a waiting request fails.
    pub fn set_offline(&mut self, offline: bool) -> Result<(), CrossoverError> {
        self.bank.set_offline(offline)
    }

    /// Hands the crossover targets to the bank while it is idle, and adopts the kernels that are finished,
    /// so a switch to this path starts with them rather than crossfading from stale ones.
    pub fn follow_crossovers(&mut self, controls: &StripControls) {
        let _ = self.bank.set_crossovers(controls.crossover_targets());
        self.bank.adopt_finished_kernels();
    }

    /// Clears the delayed audio and the filter history.
    ///
    /// Cleared history filters to silence, so the outputs of the partition being read out are zero and ready.
    /// The delayed input stage starts at the current swap and polarities,
    /// so the rise of the filters before the latency already turns back through the stage that the audio passes.
    pub fn reset(&mut self, controls: &StripControls) {
        let silent = RawFrame {
            dry: [0.0; 2],
            stage: InputControls::new(controls.values()),
        };
        self.bank.reset();
        self.entering.fill([0.0; 2]);
        self.raw.fill(silent);
        self.delayed.fill(silent);
        self.ring.fill(silent);
        self.ring_position = 0;
        self.position = 0;
        self.computed = BankRequest {
            lowpasses: true,
            quadrature: true,
            quadrature_mid: true,
        };
    }

    /// Processes one stereo sample.
    ///
    /// The swap and the polarities enter the bank, and every later stage acts on its delayed output.
    /// Converting to Mid and Side and back is not exact, so neutral gains keep the delayed channels.
    pub fn process_stereo(&mut self, controls: &StripControls, dry: [f32; 2]) -> [f32; 2] {
        let values = controls.values();
        let stage = InputControls::new(values);
        self.enter(RawFrame { dry, stage }, stage.apply(dry));
        let used_bands = BandUse::of(values, BandSet::is_neutral);
        self.compute(BankRequest {
            lowpasses: used_bands.split,
            quadrature: !is_zero(values.recovery),
            quadrature_mid: !self.computed.quadrature_mid && used_bands.needs_quadrature_mid(values),
        });
        let sample = self.sample();
        let delayed = self.delayed_frame();
        let source = MidSide::from_channels(sample.dry);
        let mut reference = delayed.dry;
        if !is_zero(values.delta) && used_bands.muted {
            let muted = muted_bands(values, &sample, source).channels();
            let [left, right] = delayed.stage.revert(muted);
            reference = [reference[0] - left, reference[1] - right];
        }
        let global = BandGains::global(values);
        let processed = if used_bands.split {
            process_bands(values, global, &sample, source).channels()
        } else if global.are_neutral() {
            sample.dry
        } else {
            global
                .apply(BandSignal {
                    mid: source.mid,
                    side: source.side,
                    quadrature: sample.quadrature_full,
                })
                .channels()
        };
        let output = output_stage(values, processed, reference, delayed.dry);
        self.advance(controls, true);
        output
    }

    /// Processes one sample of a mono signal, which is its own Mid and has no Side.
    pub fn process_mono(&mut self, controls: &StripControls, dry: f32) -> f32 {
        let values = controls.values();
        let stage = InputControls::mono(values);
        self.enter(RawFrame { dry: [dry; 2], stage }, stage.apply([dry; 2]));
        let used_bands = BandUse::of(values, |band| is_unity(band.mid_gain));
        self.compute(BankRequest {
            lowpasses: used_bands.split,
            quadrature: false,
            quadrature_mid: false,
        });
        let sample = self.sample();
        let delayed = self.delayed_frame();
        let [source, _] = sample.dry;
        let [delayed_dry, _] = delayed.dry;
        let mut reference = delayed_dry;
        if !is_zero(values.delta) && used_bands.muted {
            let muted = muted_bands(values, &sample, MidSide { mid: source, side: 0.0 }).mid;
            let [muted, _] = delayed.stage.revert([muted; 2]);
            reference -= muted;
        }
        let processed = if used_bands.split {
            process_mono_bands(values, &sample, source)
        } else if is_unity(values.mid_gain) {
            source
        } else {
            source * values.mid_gain
        };
        let output = mono_output_stage(values, processed, reference, delayed_dry);
        self.advance(controls, false);
        output
    }

    /// Stores one frame in the partition being filled, as it arrived and after the input stage.
    #[inline]
    fn enter(&mut self, raw: RawFrame, entering: [f32; 2]) {
        if let Some(destination) = self.raw.get_mut(self.position) {
            *destination = raw;
        }
        if let Some(destination) = self.entering.get_mut(self.position) {
            *destination = entering;
        }
    }

    /// Computes the requested filter outputs of the partition being read out that it does not hold yet.
    #[inline]
    fn compute(&mut self, request: BankRequest) {
        let missing = BankRequest {
            lowpasses: request.lowpasses && !self.computed.lowpasses,
            quadrature: request.quadrature && !self.computed.quadrature,
            quadrature_mid: request.quadrature_mid && !self.computed.quadrature_mid,
        };
        if missing != BankRequest::default() {
            self.bank.compute(missing);
            self.computed.lowpasses |= missing.lowpasses;
            self.computed.quadrature |= missing.quadrature;
            self.computed.quadrature_mid |= missing.quadrature_mid;
        }
    }

    /// Returns the filter outputs and the delayed input of the current frame.
    #[inline]
    fn sample(&self) -> BankSample<CROSSOVER_COUNT> {
        self.bank.partition().get(self.position).copied().unwrap_or_default()
    }

    /// Returns the unprocessed frame that the current output belongs to.
    #[inline]
    fn delayed_frame(&self) -> RawFrame {
        self.delayed.get(self.position).copied().unwrap_or_default()
    }

    /// Moves on to the next frame, and hands a filled partition to the bank.
    #[inline]
    fn advance(&mut self, controls: &StripControls, stereo: bool) {
        self.position += 1;
        if self.position == PARTITION_SIZE {
            self.position = 0;
            self.advance_partition(controls, stereo);
        }
    }

    /// Hands the filled partition to the bank, which delays it and keeps its history,
    /// delays the unprocessed frames by the same half length, and starts to read the new partition out.
    ///
    /// The bank completes the previous partition first,
    /// so designing kernels offline never replaces the ones that a partition still crossfades to.
    fn advance_partition(&mut self, controls: &StripControls, stereo: bool) {
        self.bank.complete_partition();
        let _ = self.bank.set_crossovers(controls.crossover_targets());
        self.bank.push_partition(&self.entering, stereo);
        for (leaving, &entering) in self.delayed.iter_mut().zip(self.raw.iter()) {
            if let Some(oldest) = self.ring.get_mut(self.ring_position) {
                *leaving = std::mem::replace(oldest, entering);
            }
            self.ring_position += 1;
            if self.ring_position == self.ring.len() {
                self.ring_position = 0;
            }
        }
        self.computed = BankRequest::default();
    }
}

impl BandUse {
    /// Finds what the bands of the widest audible split do, with a test of whether a band plays unchanged.
    #[inline]
    fn of(values: &StripValues, is_neutral: impl Fn(&BandSet<f32>) -> bool) -> Self {
        let band_count = values
            .topologies
            .iter()
            .rposition(|&weight| !is_zero(weight))
            .map_or(0, |topology| if topology == 0 { 0 } else { topology + 1 });
        let mut bands = values.bands.iter().take(band_count);
        let muted = bands.clone().any(|band| !is_unity(band.level));
        Self {
            band_count,
            split: muted || bands.any(|band| !is_neutral(band)),
            muted,
        }
    }

    /// Test the gliding weights of this frame, not the block targets. A late request uses the same warm spectra.
    #[inline]
    fn needs_quadrature_mid(&self, values: &StripValues) -> bool {
        self.split
            && !is_zero(values.recovery)
            && !is_zero(values.side_gain)
            && values.bands.iter().take(self.band_count).any(|band| {
                let [_, left, right] = band.channels;
                !is_zero(right - left)
                    && !is_zero(band.level)
                    && !is_zero(band.side_gain)
                    && values.width * band.width < 1.0
            })
    }
}

/// Splits one sample of a signal into bands from the lowpasses of its lowest crossovers.
/// Each band is the difference of neighboring lowpasses, so the bands sum to the signal.
#[inline]
fn split(signal: f32, lowpasses: &[f32; CROSSOVER_COUNT], band_count: usize) -> [f32; MAX_BANDS] {
    let mut bands = [0.0; MAX_BANDS];
    let mut below = 0.0;
    for (band, &lowpassed) in bands.iter_mut().zip(lowpasses).take(band_count - 1) {
        *band = lowpassed - below;
        below = lowpassed;
    }
    if let Some(highest) = bands.get_mut(band_count - 1) {
        *highest = signal - below;
    }
    bands
}

/// Returns the band count and weight of every audible split.
#[inline]
fn audible_splits(values: &StripValues) -> impl Iterator<Item = (usize, f32)> {
    let splits = values.topologies.iter().enumerate().skip(1);
    splits.filter_map(|(topology, &weight)| (!is_zero(weight)).then_some((topology + 1, weight)))
}

/// Applies the gains to the unsplit signal and to every audible split, and crossfades between them.
#[inline]
fn process_bands(
    values: &StripValues,
    global: BandGains,
    sample: &BankSample<CROSSOVER_COUNT>,
    source: MidSide,
) -> MidSide {
    let [unsplit, ..] = values.topologies;
    let mut sum = MidSide::default();
    if !is_zero(unsplit) {
        let whole = BandSignal {
            mid: source.mid,
            side: source.side,
            quadrature: sample.quadrature_full,
        };
        sum.add(unsplit, global.apply(whole));
    }
    for (band_count, weight) in audible_splits(values) {
        let mids = split(source.mid, &sample.mid, band_count);
        let sides = split(source.side, &sample.side, band_count);
        let shifted = split(sample.quadrature_mid_full, &sample.quadrature_mid, band_count);
        let quadratures = split(sample.quadrature_full, &sample.quadrature, band_count);
        let mut bands = MidSide::default();
        for (((band, mid), side), (quadrature, shifted_mid)) in values
            .bands
            .iter()
            .zip(mids)
            .zip(sides)
            .zip(quadratures.into_iter().zip(shifted))
            .take(band_count)
        {
            let processed = BandGains::trimmed(values, band)
                .apply(BandSignal { mid, side, quadrature }.transform(shifted_mid, band.channels));
            bands.add(band.level, processed);
        }
        sum.add(weight, bands);
    }
    sum
}

/// Applies the Mid gains to the unsplit mono signal and to every audible split, and crossfades between them.
#[inline]
fn process_mono_bands(values: &StripValues, sample: &BankSample<CROSSOVER_COUNT>, source: f32) -> f32 {
    let [unsplit, ..] = values.topologies;
    let mut sum = unsplit * (source * values.mid_gain);
    for (band_count, weight) in audible_splits(values) {
        let mids = split(source, &sample.mid, band_count);
        let bands = values.bands.iter().zip(mids).take(band_count);
        let trimmed: f32 = bands
            .map(|(band, mid)| band.level * (mid * (values.mid_gain * band.mid_gain)))
            .sum();
        sum = weight.mul_add(trimmed, sum);
    }
    sum
}

/// Returns the share of the delayed input that the solos mute, which Delta leaves out of its reference.
#[inline]
fn muted_bands(values: &StripValues, sample: &BankSample<CROSSOVER_COUNT>, source: MidSide) -> MidSide {
    let mut muted = MidSide::default();
    for (band_count, weight) in audible_splits(values) {
        let mids = split(source.mid, &sample.mid, band_count);
        let sides = split(source.side, &sample.side, band_count);
        for ((band, mid), side) in values.bands.iter().zip(mids).zip(sides).take(band_count) {
            muted.add(weight * (1.0 - band.level), MidSide { mid, side });
        }
    }
    muted
}

#[cfg(test)]
mod tests {
    use super::{BankRequest, LinearPhaseStrip, PARTITION_SIZE, StripControls};
    use crate::parameters::StripParameters;

    /// Compare late Mid requests with an eager bank, including the first and last samples of a polarity glide.
    #[test]
    fn quadrature_mid_can_start_after_side_in_the_same_partition() {
        let mut parameters = StripParameters {
            width: 0.0,
            recover_percent: 100.0,
            ..StripParameters::default()
        };
        parameters.bands[0].swap = true;
        let mut controls = StripControls::new();
        controls.set_targets(&parameters);
        controls.settle();
        let mut lazy = LinearPhaseStrip::new(&controls, 48_000.0).expect("strip");
        let mut eager = LinearPhaseStrip::new(&controls, 48_000.0).expect("strip");
        let start = 24 * PARTITION_SIZE + 37;
        let mut audible = false;
        for index in 0..start + 2400 {
            if index == start || index == start + 1100 {
                parameters.bands[0].invert_right = index == start;
                controls.set_targets(&parameters);
            }
            if index.is_multiple_of(PARTITION_SIZE) && index > 0 {
                eager.bank.compute(BankRequest {
                    lowpasses: true,
                    quadrature: true,
                    quadrature_mid: true,
                });
            }
            controls.advance();
            let frame = [(index as f32 * 0.01).sin(); 2];
            let actual = lazy.process_stereo(&controls, frame);
            let expected = eager.process_stereo(&controls, frame);
            assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits), "frame {index}");
            if index == start - 1 {
                assert!(lazy.computed.quadrature);
                assert!(!lazy.computed.quadrature_mid);
                assert!(
                    lazy.bank
                        .partition()
                        .iter()
                        .all(|sample| sample.quadrature_mid_full == 0.0)
                );
            }
            if index == start || index == start + 1500 {
                assert!(lazy.computed.quadrature_mid);
            }
            audible |= actual[0].abs() > 0.01;
        }
        assert!(audible);
        assert!(!lazy.computed.quadrature_mid);
    }
}
