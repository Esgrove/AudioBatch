//! Zero-latency band split of the minimum-phase mode.
//!
//! It splits Mid, Side, and the quadrature Side with Linkwitz-Riley crossovers
//! and returns the same signals as the linear-phase bank, so the imager mixes either mode the same way.

use plugin_shared_dsp::{
    AllpassPath, BankSample, ControlRamp, CrossoverSlope, LinkwitzRileySplitter, QuadratureDesign, SplitBands,
    SplitCoefficients, ramp_samples,
};

/// Minimum-phase band split of a mono or stereo signal with three Linkwitz-Riley crossovers.
///
/// For each signal it returns the cumulative sums of its bands as the lowpasses,
/// and the sum of every band as the dry reference.
/// The band differences then give the Linkwitz-Riley bands,
/// and neutral bands sum to the reference, the input through the allpasses of the crossovers.
///
/// While recovery is engaged, Mid and the ordinary Side pass the reference path of the quadrature allpass pair,
/// so the quadrature Side that recovery adds stays 90 degrees from them.
/// Engaging and releasing it crossfades between the direct and the filtered signals over 20 ms.
/// The crossovers glide over the same time, and the coefficients follow them sample by sample.
/// Every filter runs on every sample, so engaging recovery or soloing a band needs no warmup.
/// Nothing allocates or locks after construction.
#[derive(Clone, Debug)]
pub struct MinimumPhaseSplit {
    /// Reference allpass path of Mid, heard while recovery is engaged.
    reference_mid: AllpassPath,
    /// Reference allpass path of the ordinary Side.
    reference_side: AllpassPath,
    /// Quadrature allpass path of the Side that recovery adds to Mid.
    quadrature_side: AllpassPath,
    /// Quadrature Mid stays warm for polarity changes.
    quadrature_mid: AllpassPath,
    /// Weight of the filtered Mid and Side against the direct ones, one while recovery is engaged.
    allpass_weight: ControlRamp,
    /// Crossover filters of Mid.
    mid: LinkwitzRileySplitter<3>,
    /// Crossover filters of the ordinary Side.
    side: LinkwitzRileySplitter<3>,
    /// Crossover filters of the quadrature Side.
    quadrature: LinkwitzRileySplitter<3>,
    /// Splitter for quadrature Mid.
    mid_split: LinkwitzRileySplitter<3>,
    /// Glides of the crossover frequencies in hertz.
    crossovers: [ControlRamp; 3],
    /// Coefficients at the current crossover frequencies, which every splitter shares.
    coefficients: SplitCoefficients<3>,
    /// Crossover frequencies in hertz of the current coefficients.
    designed: [f32; 3],
    /// Slope of the crossovers.
    slope: CrossoverSlope,
    /// Sample rate in hertz.
    sample_rate: f32,
    /// Length of the glides in samples.
    ramp_samples: u32,
}

/// Cumulative band sums of one signal at one sample.
#[derive(Clone, Copy)]
struct CumulativeBands {
    /// Sum of the bands below each crossover.
    lowpasses: [f32; 3],
    /// Sum of every band.
    total: f64,
}

impl MinimumPhaseSplit {
    /// Designs the allpass pair and the crossovers for a positive sample rate and ordered frequencies in hertz.
    #[must_use]
    pub fn new(sample_rate: f32, crossovers: [f32; 3], slope: CrossoverSlope) -> Self {
        let design = QuadratureDesign::new(sample_rate);
        Self {
            reference_mid: AllpassPath::new(design.reference.clone()),
            reference_side: AllpassPath::new(design.reference),
            quadrature_mid: AllpassPath::new(design.quadrature.clone()),
            quadrature_side: AllpassPath::new(design.quadrature),
            allpass_weight: ControlRamp::new(0.0),
            mid: LinkwitzRileySplitter::new(),
            side: LinkwitzRileySplitter::new(),
            quadrature: LinkwitzRileySplitter::new(),
            mid_split: LinkwitzRileySplitter::new(),
            crossovers: crossovers.map(ControlRamp::new),
            coefficients: SplitCoefficients::design(crossovers, sample_rate, slope),
            designed: crossovers,
            slope,
            sample_rate,
            ramp_samples: ramp_samples(sample_rate),
        }
    }

    /// Starts gliding the crossovers to ordered frequencies from the next sample.
    /// An unchanged target keeps its glide running.
    pub fn set_crossovers(&mut self, crossovers: [f32; 3]) {
        for (ramp, crossover) in self.crossovers.iter_mut().zip(crossovers) {
            ramp.set_target(crossover, self.ramp_samples);
        }
    }

    /// Engages or releases the reference allpass of Mid and Side, which recovery needs, with a crossfade.
    pub fn set_recovering(&mut self, recovering: bool) {
        self.allpass_weight.set_target(f32::from(recovering), self.ramp_samples);
    }

    /// Changes the slope of the crossovers and clears the filters, whose states the two slopes do not share.
    /// The caller fades the output around the change.
    pub fn set_slope(&mut self, slope: CrossoverSlope) {
        if self.slope != slope {
            self.slope = slope;
            self.design();
            self.clear_filters();
        }
    }

    /// Ends every glide at its target and clears the filters, so processing continues without old history.
    pub fn reset(&mut self) {
        self.clear_filters();
        self.allpass_weight.settle();
        self.designed = self.crossovers.each_mut().map(|ramp| {
            ramp.settle();
            ramp.final_target()
        });
        self.design();
    }

    /// Splits one frame. Mono input reads only its first sample and has no Side signals.
    ///
    /// A non-finite input would stay in the recursive filters,
    /// so a sample that leaves them non-finite clears them, and the next one starts without that history.
    #[must_use]
    pub fn process(&mut self, [left, right]: [f32; 2], stereo: bool) -> BankSample<3> {
        if self.crossovers.iter().any(|ramp| !ramp.is_finished()) {
            self.designed = self.crossovers.each_mut().map(ControlRamp::advance);
            self.design();
        }
        let (left, right) = (f64::from(left), f64::from(right));
        if !stereo {
            let mid = CumulativeBands::new(&self.mid.process(left, &self.coefficients));
            if !mid.total.is_finite() {
                self.clear_filters();
            }
            return BankSample {
                mid: mid.lowpasses,
                dry: [mid.total as f32; 2],
                ..BankSample::default()
            };
        }
        let mid = f64::midpoint(left, right);
        let side = (left - right) * 0.5;
        let weight = self.allpass_weight.advance();
        let source_mid = blend_filtered(weight, mid, self.reference_mid.process(mid));
        let source_side = blend_filtered(weight, side, self.reference_side.process(side));
        let shifted_mid = self.quadrature_mid.process(mid);
        let source_quadrature = self.quadrature_side.process(side);
        let mid = CumulativeBands::new(&self.mid.process(source_mid, &self.coefficients));
        let side = CumulativeBands::new(&self.side.process(source_side, &self.coefficients));
        let quadrature = CumulativeBands::new(&self.quadrature.process(source_quadrature, &self.coefficients));
        // Every section feeds the band sums, so a non-finite state always reaches one of them.
        let shifted_mid = CumulativeBands::new(&self.mid_split.process(shifted_mid, &self.coefficients));
        if !(mid.total + side.total + quadrature.total + shifted_mid.total).is_finite() {
            self.clear_filters();
        }
        BankSample {
            mid: mid.lowpasses,
            side: side.lowpasses,
            quadrature: quadrature.lowpasses,
            quadrature_mid: shifted_mid.lowpasses,
            quadrature_mid_full: shifted_mid.total as f32,
            quadrature_full: quadrature.total as f32,
            dry: [(mid.total + side.total) as f32, (mid.total - side.total) as f32],
        }
    }

    /// Clears the history of every filter without changing coefficients or glides.
    fn clear_filters(&mut self) {
        self.reference_mid.reset();
        self.reference_side.reset();
        self.quadrature_side.reset();
        self.mid.reset();
        self.side.reset();
        self.quadrature.reset();
        self.mid_split.reset();
        self.quadrature_mid.reset();
    }

    /// Designs the coefficients for the frequencies in `designed`, once for all splitters.
    fn design(&mut self) {
        self.coefficients = SplitCoefficients::design(self.designed, self.sample_rate, self.slope);
    }
}

impl CumulativeBands {
    /// Sums the bands from the lowest one up.
    fn new(bands: &SplitBands<3>) -> Self {
        let mut sum = 0.0;
        let lowpasses = bands.lower.map(|band| {
            sum += band;
            sum as f32
        });
        Self {
            lowpasses,
            total: sum + bands.highest,
        }
    }
}

/// Blends a direct and an allpass-filtered sample. A settled weight returns either exactly.
fn blend_filtered(weight: f32, direct: f64, filtered: f64) -> f64 {
    if weight.to_bits() == 1.0_f32.to_bits() {
        filtered
    } else if weight.to_bits() == 0.0_f32.to_bits() {
        direct
    } else {
        let weight = f64::from(weight);
        weight.mul_add(filtered, (1.0 - weight) * direct)
    }
}
