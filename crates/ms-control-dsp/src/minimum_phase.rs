//! Minimum-phase processing of one sample at a time, with zero latency.

use plugin_shared_dsp::{
    AllpassPath, BandSignal, CrossoverSlope, LinkwitzRileySplitter, QuadratureDesign, SplitCoefficients,
    same_crossovers,
};

use crate::controls::{StripValues, is_unity, is_zero};
use crate::parameters::{CROSSOVER_COUNT, DEFAULT_CROSSOVERS};
use crate::stages::{BandGains, InputControls, MidSide, blend, mono_output_stage, output_stage};

/// The strip with recursive filters: the allpass paths of recovery and the crossovers of the bands.
pub struct MinimumPhaseStrip {
    /// Allpass paths of the processed signal.
    allpasses: AllpassPaths,
    /// Allpass paths of the unprocessed input, for Delta.
    dry_allpasses: ReferencePaths,
    /// Split into two bands.
    two_bands: BandFilters<1>,
    /// Split into three bands.
    three_bands: BandFilters<2>,
    /// Split into four bands.
    four_bands: BandFilters<3>,
    /// Crossovers that the current coefficients are designed for, in hertz.
    designed: [f32; CROSSOVER_COUNT],
    /// Slope of the crossovers.
    slope: CrossoverSlope,
    /// Prepared sample rate in hertz.
    sample_rate: f32,
}

/// Paths that shift Side by 90 degrees against Mid and the ordinary Side.
///
/// They run on every stereo sample, so their history is current when recovery engages.
struct AllpassPaths {
    /// Paths of Mid and the ordinary Side.
    reference: ReferencePaths,
    /// Quadrature path of Side.
    quadrature: AllpassPath,
    /// Quadrature Mid for bands with unequal polarities.
    quadrature_mid: AllpassPath,
}

/// The ordinary and quadrature sources advance together, even while the bands are silent.
#[derive(Clone, Copy)]
struct FilteredSource {
    /// Signal used by the unsplit path.
    signal: BandSignal,
    /// Additional quadrature source for the channel switches of split bands.
    quadrature_mid: f32,
}

/// Paths that keep Mid and Side in phase with each other.
struct ReferencePaths {
    /// Path of Mid.
    mid: AllpassPath,
    /// Path of Side.
    side: AllpassPath,
}

/// Filters of one topology, which splits at its lowest crossovers.
struct BandFilters<const COUNT: usize> {
    /// Crossover coefficients that the splitters share.
    coefficients: SplitCoefficients<COUNT>,
    /// Splitter of Mid, or of the mono signal.
    mid: LinkwitzRileySplitter<COUNT>,
    /// Splitter of Side.
    side: LinkwitzRileySplitter<COUNT>,
    /// Splitter of the quadrature Side.
    quadrature: LinkwitzRileySplitter<COUNT>,
    /// Quadrature Mid for bands with unequal polarities.
    quadrature_mid: LinkwitzRileySplitter<COUNT>,
    /// Splitter of the unprocessed Mid, or of the unprocessed mono signal, for Delta.
    dry_mid: LinkwitzRileySplitter<COUNT>,
    /// Splitter of the unprocessed Side, for Delta.
    dry_side: LinkwitzRileySplitter<COUNT>,
    /// Whether the topology sounded in the most recent sample.
    audible: bool,
}

impl MinimumPhaseStrip {
    /// Designs the filters for a positive sample rate in hertz, off the audio thread.
    pub fn new(sample_rate: f32) -> Self {
        let coefficients = SplitCoefficients::design(DEFAULT_CROSSOVERS, sample_rate, CrossoverSlope::default());
        let allpasses = QuadratureDesign::new(sample_rate);
        Self {
            allpasses: AllpassPaths::new(&allpasses),
            dry_allpasses: ReferencePaths::new(&allpasses),
            two_bands: BandFilters::new(coefficients.lowest()),
            three_bands: BandFilters::new(coefficients.lowest()),
            four_bands: BandFilters::new(coefficients),
            designed: DEFAULT_CROSSOVERS,
            slope: CrossoverSlope::default(),
            sample_rate,
        }
    }

    /// Starts again with a slope and without history, because the filters of the two slopes share no states.
    /// The caller changes the slope only while the output is silent.
    pub fn restart(&mut self, slope: CrossoverSlope) {
        self.slope = slope;
        self.design_crossovers();
        self.reset();
    }

    /// Notes that a neutral strip plays none of the splits, so each one starts from cleared filters when it returns.
    pub const fn silence_bands(&mut self) {
        self.two_bands.audible = false;
        self.three_bands.audible = false;
        self.four_bands.audible = false;
    }

    /// Runs the allpass paths over a stereo sample that a neutral strip returns unchanged.
    pub fn advance(&mut self, values: &StripValues, dry: [f32; 2]) {
        let input = MidSide::from_channels(InputControls::new(values).apply(dry));
        let _ = self.allpasses.process(values, input);
        let _ = self.dry_allpasses.process(values, MidSide::from_channels(dry));
        self.recover_from(input);
    }

    /// Processes one stereo sample.
    ///
    /// Converting to Mid and Side and back is not exact, so an unsplit signal with neutral gains skips it.
    pub fn process_stereo(&mut self, values: &StripValues, dry: [f32; 2]) -> [f32; 2] {
        self.prepare_bands(values);
        let entering = InputControls::new(values).apply(dry);
        let input = MidSide::from_channels(entering);
        let source = self.allpasses.process(values, input);
        let dry_source = self.dry_allpasses.process(values, MidSide::from_channels(dry));
        let reference = self.align_dry(values, dry_source, dry);
        let global = BandGains::global(values);
        let [unsplit, ..] = values.topologies;
        let processed = if is_unity(unsplit) && is_zero(values.allpass) && global.are_neutral() {
            entering
        } else {
            self.process_bands(values, global, source).channels()
        };
        self.recover_from(input);
        output_stage(values, processed, reference, dry)
    }

    /// Processes one sample of a mono signal, which is its own Mid and has no Side.
    pub fn process_mono(&mut self, values: &StripValues, dry: f32) -> f32 {
        self.prepare_bands(values);
        let [input, _] = InputControls::mono(values).apply([dry; 2]);
        let processed = self.process_mono_bands(values, input);
        let reference = self.align_mono_dry(values, dry);
        self.recover_from(MidSide { mid: input, side: 0.0 });
        mono_output_stage(values, processed, reference, dry)
    }

    /// Clears the history of every filter.
    fn reset(&mut self) {
        self.allpasses.reset();
        self.dry_allpasses.reset();
        self.two_bands.reset();
        self.three_bands.reset();
        self.four_bands.reset();
    }

    /// Redesigns the crossovers when a glide has moved them,
    /// and clears a topology that becomes audible, so it starts without a stale history.
    #[inline]
    fn prepare_bands(&mut self, values: &StripValues) {
        if !same_crossovers(values.crossovers, self.designed) {
            self.designed = values.crossovers;
            self.design_crossovers();
        }
        let [_, two, three, four] = values.topologies;
        self.two_bands.set_audible(!is_zero(two));
        self.three_bands.set_audible(!is_zero(three));
        self.four_bands.set_audible(!is_zero(four));
    }

    /// Designs the shared coefficients of every split.
    fn design_crossovers(&mut self) {
        let coefficients = SplitCoefficients::design(self.designed, self.sample_rate, self.slope);
        self.two_bands.coefficients = coefficients.lowest();
        self.three_bands.coefficients = coefficients.lowest();
        self.four_bands.coefficients = coefficients;
    }

    /// Applies the gains to the unsplit signal and to every audible split, and crossfades between them.
    #[inline]
    fn process_bands(&mut self, values: &StripValues, global: BandGains, source: FilteredSource) -> MidSide {
        let [unsplit, two, three, four] = values.topologies;
        if is_unity(unsplit) {
            return global.apply(source.signal);
        }
        let mut sum = MidSide::default();
        if !is_zero(unsplit) {
            sum.add(unsplit, global.apply(source.signal));
        }
        if !is_zero(two) {
            sum.add(two, self.two_bands.process(values, source));
        }
        if !is_zero(three) {
            sum.add(three, self.three_bands.process(values, source));
        }
        if !is_zero(four) {
            sum.add(four, self.four_bands.process(values, source));
        }
        sum
    }

    /// Applies the Mid gains to the unsplit mono signal and to every audible split, and crossfades between them.
    #[inline]
    fn process_mono_bands(&mut self, values: &StripValues, source: f32) -> f32 {
        let [unsplit, two, three, four] = values.topologies;
        let global = if is_unity(values.mid_gain) {
            source
        } else {
            source * values.mid_gain
        };
        if is_unity(unsplit) {
            return global;
        }
        let mut sum = unsplit * global;
        if !is_zero(two) {
            sum = two.mul_add(self.two_bands.process_mono(values, source), sum);
        }
        if !is_zero(three) {
            sum = three.mul_add(self.three_bands.process_mono(values, source), sum);
        }
        if !is_zero(four) {
            sum = four.mul_add(self.four_bands.process_mono(values, source), sum);
        }
        sum
    }

    /// Returns the unprocessed input behind the filters that the processed signal passes: the reference allpasses
    /// and the sum of every audible split without trims, of which the solos leave only the heard bands.
    ///
    /// Delta then plays only what the processing changes and not the phase shift of the filters,
    /// and it is exactly silent while the signal passes none of them.
    #[inline]
    fn align_dry(&mut self, values: &StripValues, source: MidSide, dry: [f32; 2]) -> [f32; 2] {
        let [unsplit, two, three, four] = values.topologies;
        if is_unity(unsplit) && is_zero(values.allpass) {
            return dry;
        }
        let mut sum = MidSide::default();
        sum.add(unsplit, source);
        if !is_zero(two) {
            sum.add(two, self.two_bands.sum_dry(values, source));
        }
        if !is_zero(three) {
            sum.add(three, self.three_bands.sum_dry(values, source));
        }
        if !is_zero(four) {
            sum.add(four, self.four_bands.sum_dry(values, source));
        }
        sum.channels()
    }

    /// Returns the unprocessed mono input behind every audible split without trims.
    #[inline]
    fn align_mono_dry(&mut self, values: &StripValues, dry: f32) -> f32 {
        let [unsplit, two, three, four] = values.topologies;
        if is_unity(unsplit) {
            return dry;
        }
        let mut sum = unsplit * dry;
        if !is_zero(two) {
            sum = two.mul_add(self.two_bands.sum_mono_dry(values, dry), sum);
        }
        if !is_zero(three) {
            sum = three.mul_add(self.three_bands.sum_mono_dry(values, dry), sum);
        }
        if !is_zero(four) {
            sum = four.mul_add(self.four_bands.sum_mono_dry(values, dry), sum);
        }
        sum
    }

    /// Clears the filters after a non-finite input sample, which would otherwise stay in their recursive history.
    #[inline]
    fn recover_from(&mut self, input: MidSide) {
        if !(input.mid.is_finite() && input.side.is_finite()) {
            self.reset();
        }
    }
}

impl AllpassPaths {
    /// Creates the paths of a design without history.
    fn new(design: &QuadratureDesign) -> Self {
        Self {
            reference: ReferencePaths::new(design),
            quadrature: AllpassPath::new(design.quadrature.clone()),
            quadrature_mid: AllpassPath::new(design.quadrature.clone()),
        }
    }

    /// Filters one sample, and returns the direct or the reference signals by the weight of the allpasses.
    #[inline]
    fn process(&mut self, values: &StripValues, input: MidSide) -> FilteredSource {
        let MidSide { mid, side } = self.reference.process(values, input);
        FilteredSource {
            quadrature_mid: self.quadrature_mid.process(f64::from(input.mid)) as f32,
            signal: BandSignal {
                mid,
                side,
                quadrature: self.quadrature.process(f64::from(input.side)) as f32,
            },
        }
    }

    /// Clears the history.
    fn reset(&mut self) {
        self.reference.reset();
        self.quadrature.reset();
        self.quadrature_mid.reset();
    }
}

impl ReferencePaths {
    /// Creates the paths of a design without history.
    fn new(design: &QuadratureDesign) -> Self {
        Self {
            mid: AllpassPath::new(design.reference.clone()),
            side: AllpassPath::new(design.reference.clone()),
        }
    }

    /// Filters one sample, and returns the direct or the filtered signals by the weight of the allpasses.
    #[inline]
    fn process(&mut self, values: &StripValues, input: MidSide) -> MidSide {
        let mid = self.mid.process(f64::from(input.mid)) as f32;
        let side = self.side.process(f64::from(input.side)) as f32;
        MidSide {
            mid: blend(values.allpass, input.mid, mid),
            side: blend(values.allpass, input.side, side),
        }
    }

    /// Clears the history.
    fn reset(&mut self) {
        self.mid.reset();
        self.side.reset();
    }
}

impl<const COUNT: usize> BandFilters<COUNT> {
    /// Starts silent without history.
    fn new(coefficients: SplitCoefficients<COUNT>) -> Self {
        Self {
            coefficients,
            mid: LinkwitzRileySplitter::new(),
            side: LinkwitzRileySplitter::new(),
            quadrature: LinkwitzRileySplitter::new(),
            quadrature_mid: LinkwitzRileySplitter::new(),
            dry_mid: LinkwitzRileySplitter::new(),
            dry_side: LinkwitzRileySplitter::new(),
            audible: false,
        }
    }

    /// Clears the history when the topology starts to sound.
    #[inline]
    fn set_audible(&mut self, audible: bool) {
        if audible && !self.audible {
            self.reset();
        }
        self.audible = audible;
    }

    /// Splits one sample and sums its bands with their trims.
    #[inline]
    fn process(&mut self, values: &StripValues, source: FilteredSource) -> MidSide {
        let FilteredSource {
            signal: source,
            quadrature_mid: shifted_mid,
        } = source;
        let mids = self.mid.process(f64::from(source.mid), &self.coefficients);
        let sides = self.side.process(f64::from(source.side), &self.coefficients);
        let shifted = self.quadrature_mid.process(f64::from(shifted_mid), &self.coefficients);
        let quadratures = self
            .quadrature
            .process(f64::from(source.quadrature), &self.coefficients);
        let mut sum = MidSide::default();
        for (((band, mid), side), (quadrature, shifted_mid)) in values
            .bands
            .iter()
            .zip(mids.iter())
            .zip(sides.iter())
            .zip(quadratures.iter().zip(shifted.iter()))
        {
            let processed = BandGains::trimmed(values, band).apply(
                BandSignal {
                    mid: mid as f32,
                    side: side as f32,
                    quadrature: quadrature as f32,
                }
                .transform(shifted_mid as f32, band.channels),
            );
            sum.add(band.level, processed);
        }
        sum
    }

    /// Splits one unprocessed sample and sums its heard bands without trims.
    #[inline]
    fn sum_dry(&mut self, values: &StripValues, source: MidSide) -> MidSide {
        let mids = self.dry_mid.process(f64::from(source.mid), &self.coefficients);
        let sides = self.dry_side.process(f64::from(source.side), &self.coefficients);
        let mut sum = MidSide::default();
        for ((band, mid), side) in values.bands.iter().zip(mids.iter()).zip(sides.iter()) {
            sum.add(
                band.level,
                MidSide {
                    mid: mid as f32,
                    side: side as f32,
                },
            );
        }
        sum
    }

    /// Splits one unprocessed mono sample and sums its heard bands without trims.
    #[inline]
    fn sum_mono_dry(&mut self, values: &StripValues, source: f32) -> f32 {
        let split = self.dry_mid.process(f64::from(source), &self.coefficients);
        let bands = values.bands.iter().zip(split.iter());
        bands.map(|(band, sample)| band.level * sample as f32).sum()
    }

    /// Splits one mono sample and sums its bands with their Mid trims.
    #[inline]
    fn process_mono(&mut self, values: &StripValues, source: f32) -> f32 {
        let split = self.mid.process(f64::from(source), &self.coefficients);
        values
            .bands
            .iter()
            .zip(split.iter())
            .map(|(band, sample)| band.level * (sample as f32 * (values.mid_gain * band.mid_gain)))
            .sum()
    }

    /// Clears the history of every splitter.
    fn reset(&mut self) {
        self.mid.reset();
        self.side.reset();
        self.quadrature.reset();
        self.quadrature_mid.reset();
        self.dry_mid.reset();
        self.dry_side.reset();
    }
}
