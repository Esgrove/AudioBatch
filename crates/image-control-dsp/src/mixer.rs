//! Mixing of the split bands into the output, with the same arithmetic for both phase modes.

use plugin_shared_dsp::{BandSignal, BankSample, StereoMoments};

use crate::controls::{BandLevels, MixLevels, MixRamps};

/// Index of the full-band meter, after the band meters.
const FULL_BAND_METER: usize = 4;
/// Number of independent meters: one per band and one for the full-band sum.
pub const METER_COUNT: usize = FULL_BAND_METER + 1;

/// Shortcuts that hold for every sample of the next partition, judged from the ramps before it.
#[derive(Clone, Copy)]
pub struct MixPlan {
    /// Whether the input has two channels.
    pub stereo: bool,
    /// Whether recovered Side can contribute.
    pub recovering: bool,
    /// Whether every pan stays at the centre, so the bands sum as Mid and Side.
    centered: bool,
    /// Whether the full-band stage stays at unity.
    /// Converting a panned sum to Mid and Side and back is not bit-exact, so only an active stage converts it.
    full_band_neutral: bool,
    /// Whether every stage after the bands stays neutral, with Delta settled.
    pub output_neutral: bool,
}

/// One mixed sample.
#[derive(Clone, Copy, Default)]
pub struct MixedFrame {
    /// Processed output, or its difference from the reference in Delta mode.
    pub output: [f32; 2],
    /// Dry signal that the output compares with, which only Solo changes.
    pub reference: [f32; 2],
}

/// Mid and Side of the unprocessed signal that the bands sum to.
#[derive(Clone, Copy)]
struct DrySample {
    /// Mid, or the only channel of mono input.
    mid: f32,
    /// Side, silent for mono input.
    side: f32,
}

/// One band after its gains, Width, recovery, and Solo, before Pan.
#[derive(Clone, Copy)]
struct ProcessedBand {
    /// Ordinary Mid.
    mid: f32,
    /// Ordinary Side.
    side: f32,
    /// Recovered Side, which adds to Mid.
    recovered: f32,
}

impl MixPlan {
    /// Judges the ramps before the first sample of a partition.
    #[inline]
    pub fn new(ramps: &MixRamps, stereo: bool) -> Self {
        Self {
            stereo,
            recovering: stereo && ramps.recovering(),
            centered: ramps.centered(),
            full_band_neutral: ramps.full_band_neutral(stereo),
            output_neutral: ramps.output_neutral(stereo),
        }
    }
}

impl DrySample {
    /// Splits the reference of a sample into Mid and Side.
    #[inline]
    #[expect(
        clippy::manual_midpoint,
        reason = "The Mid/Side arithmetic order is part of the signal contract"
    )]
    fn new([left, right]: [f32; 2], stereo: bool) -> Self {
        Self {
            mid: if stereo { (left + right) * 0.5 } else { left },
            side: if stereo { (left - right) * 0.5 } else { 0.0 },
        }
    }
}

impl ProcessedBand {
    /// Applies the controls of a band to its ordinary and quadrature signals.
    #[inline]
    fn new(data: &BankSample<3>, dry: DrySample, levels: &BandLevels, band: usize, plan: MixPlan) -> Self {
        let mut mid_gain = levels.mid;
        let mut side_gain = levels.side * levels.width;
        let mut recovery_gain = levels.side * levels.recover * (1.0 - levels.width).max(0.0);
        mid_gain *= levels.audible;
        side_gain *= levels.audible;
        recovery_gain *= levels.audible;
        let source = BandSignal {
            mid: band_sample(data.mid, dry.mid, band),
            side: if plan.stereo {
                band_sample(data.side, dry.side, band)
            } else {
                0.0
            },
            quadrature: if plan.recovering {
                band_sample(data.quadrature, data.quadrature_full, band)
            } else {
                0.0
            },
        };
        let source = if plan.stereo {
            let shifted_mid = if plan.recovering {
                band_sample(data.quadrature_mid, data.quadrature_mid_full, band)
            } else {
                0.0
            };
            source.transform(shifted_mid, levels.channels)
        } else {
            source
        };
        Self {
            mid: mid_gain * source.mid,
            side: side_gain * source.side,
            recovered: recovery_gain * source.quadrature,
        }
    }

    /// Joins the band into left and right and pans it, moving part of one channel into the other.
    #[inline]
    fn panned(&self, pan: f32) -> [f32; 2] {
        let left = (self.mid + self.recovered) + self.side;
        let right = (self.mid + self.recovered) - self.side;
        let to_right = pan.max(0.0);
        let to_left = (-pan).max(0.0);
        [
            right.mul_add(to_left, left * (1.0 - to_right)),
            left.mul_add(to_right, right * (1.0 - to_left)),
        ]
    }
}

/// Mixes one sample of the processed bands, with its Solo-only reference from the same split.
///
/// The ramps have advanced to the given levels of this sample.
/// Neutral settings return the reference bit for bit, and exact silence while Delta is on.
#[inline]
#[expect(
    clippy::manual_midpoint,
    clippy::suboptimal_flops,
    reason = "Preserve the reference Mid/Side and output-gain/Delta evaluation order"
)]
pub fn mix_frame(levels: &MixLevels, ramps: &MixRamps, data: &BankSample<3>, plan: MixPlan) -> MixedFrame {
    let unsoloed = ramps.unsoloed();
    let dry = DrySample::new(data.dry, plan.stereo);
    let [dry_left, dry_right] = data.dry;
    let exact_reference = [dry_left, if plan.stereo { dry_right } else { dry_left }];
    let mut mid_sum = 0.0;
    let mut side_sum = 0.0;
    let mut recovered_sum = 0.0;
    let mut left_sum = 0.0;
    let mut right_sum = 0.0;
    let mut reference_mid = 0.0;
    let mut reference_side = 0.0;
    for (band, levels) in levels.bands.iter().enumerate() {
        reference_mid += levels.audible * band_sample(data.mid, dry.mid, band);
        if plan.stereo {
            reference_side += levels.audible * band_sample(data.side, dry.side, band);
        }
        let processed = ProcessedBand::new(data, dry, levels, band, plan);
        if plan.centered || !plan.stereo {
            mid_sum += processed.mid;
            side_sum += processed.side;
            recovered_sum += processed.recovered;
        } else {
            let [left, right] = processed.panned(levels.pan);
            left_sum += left;
            right_sum += right;
        }
    }
    let mut output = if plan.output_neutral && unsoloed && levels.bands_neutral(plan.stereo) {
        exact_reference
    } else if !plan.stereo {
        // Mono input has no Side, so only the full-band Mid acts. Multiplying by its unity value is exact.
        [mid_sum * levels.full_band_mid; 2]
    } else if plan.centered {
        // The centred sum is already Mid and Side, and multiplying by unity full-band gains is exact.
        let mid = (if plan.recovering {
            mid_sum + recovered_sum
        } else {
            mid_sum
        }) * levels.full_band_mid;
        let side = side_sum * levels.full_band_side;
        [mid + side, mid - side]
    } else if plan.full_band_neutral {
        [left_sum, right_sum]
    } else {
        let mid = (left_sum + right_sum) * 0.5 * levels.full_band_mid;
        let side = (left_sum - right_sum) * 0.5 * levels.full_band_side;
        [mid + side, mid - side]
    };
    let reference = if unsoloed {
        exact_reference
    } else if plan.stereo {
        [reference_mid + reference_side, reference_mid - reference_side]
    } else {
        [reference_mid; 2]
    };
    // Unity compatibility Width must not introduce another Mid/Side cancellation after band reconstruction.
    if plan.stereo && levels.output_width.to_bits() != 1.0_f32.to_bits() {
        let [left, right] = output;
        let mid = (left + right) * 0.5;
        let side = (left - right) * (0.5 * levels.output_width);
        output = [mid + side, mid - side];
    }
    if levels.output_gain.to_bits() != 1.0_f32.to_bits() || levels.delta.to_bits() != 0.0_f32.to_bits() {
        for (sample, dry) in output.iter_mut().zip(reference) {
            *sample = *sample * levels.output_gain - levels.delta * dry;
        }
    }
    MixedFrame { output, reference }
}

/// Measures the correlation and width of each band and of the full band at one sample.
/// The full-band meter sums the panned bands and applies the full-band stage, before output gain and Delta.
#[inline]
#[expect(
    clippy::manual_midpoint,
    reason = "The meter observes the audio path's Mid/Side arithmetic order"
)]
pub fn observe_frame(
    correlation: &mut StereoMoments<METER_COUNT>,
    levels: &MixLevels,
    data: &BankSample<3>,
    plan: MixPlan,
) {
    let dry = DrySample::new(data.dry, plan.stereo);
    let mut sum_left = 0.0;
    let mut sum_right = 0.0;
    for (band, levels) in levels.bands.iter().enumerate() {
        let processed = ProcessedBand::new(data, dry, levels, band, plan);
        let [left, right] = if plan.stereo {
            processed.panned(levels.pan)
        } else {
            [processed.mid; 2]
        };
        correlation.push(band, left, right);
        sum_left += left;
        sum_right += right;
    }
    let mid = (sum_left + sum_right) * 0.5 * levels.full_band_mid;
    let side = if plan.stereo {
        (sum_left - sum_right) * 0.5 * levels.full_band_side
    } else {
        0.0
    };
    correlation.push(FULL_BAND_METER, mid + side, mid - side);
}

/// Returns one band from the cumulative lowpass outputs and the signal that every band sums to.
#[inline]
fn band_sample([low, low_mid, high_mid]: [f32; 3], full: f32, band: usize) -> f32 {
    match band {
        0 => low,
        1 => low_mid - low,
        2 => high_mid - low_mid,
        _ => full - high_mid,
    }
}
