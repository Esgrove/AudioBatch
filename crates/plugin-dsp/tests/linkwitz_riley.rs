//! Contracts of the minimum-phase band split, against responses derived from the analog Butterworth prototypes.

mod support;

use std::f64::consts::{PI, SQRT_2, TAU};

use plugin_shared_dsp::{
    CrossoverSlope, LinkwitzRileySplitter, MAX_DESIGN_FREQUENCY_RATIO, SplitBands, SplitCoefficients, order_crossovers,
};
use proptest::prelude::*;
use realfft::num_complex::Complex64;

use support::{logarithmic_frequencies, noise, property_config, transform};

/// Sample rate of the response tests, in hertz.
const SAMPLE_RATE: f32 = 48_000.0;
/// Crossovers of the response tests in hertz, of which a split uses the lowest ones.
const CROSSOVERS: [f32; 3] = [300.0, 4000.0, 12_000.0];
/// Both crossover slopes.
const SLOPES: [CrossoverSlope; 2] = [CrossoverSlope::Decibels24, CrossoverSlope::Decibels48];
/// Samples of a measured impulse response, over 60 time constants of the slowest test filter.
const IMPULSE_SAMPLES: usize = 4096;
/// Largest difference between a measured and an analytical complex response in double precision.
const RESPONSE_TOLERANCE: f64 = 1.0e-10;

/// Analytical responses of one crossover at one frequency.
#[derive(Clone, Copy)]
struct CrossoverResponse {
    /// Squared Butterworth lowpass.
    lowpass: Complex64,
    /// Squared Butterworth highpass.
    highpass: Complex64,
    /// Butterworth denominator mirrored over its own, which the lowpass and highpass sum to.
    allpass: Complex64,
}

/// Evaluates one crossover from its analog Butterworth prototype through
/// the bilinear transform with the crossover frequency prewarped.
fn crossover_response(
    crossover: f64,
    slope: CrossoverSlope,
    sample_rate: f64,
    angular_frequency: f64,
) -> CrossoverResponse {
    let inverse = Complex64::from_polar(1.0, -angular_frequency);
    let normalized = (1.0 - inverse) / ((1.0 + inverse) * (PI * crossover / sample_rate).tan());
    let section = |damping: f64| normalized * (normalized + damping) + 1.0;
    let dampings = match slope {
        CrossoverSlope::Decibels24 => vec![SQRT_2],
        CrossoverSlope::Decibels48 => vec![2.0 * (PI / 8.0).sin(), 2.0 * (3.0 * PI / 8.0).sin()],
    };
    let denominator: Complex64 = dampings.iter().map(|&damping| section(damping)).product();
    let mirrored: Complex64 = dampings.iter().map(|&damping| section(-damping)).product();
    let numerator: Complex64 = dampings.iter().map(|_| normalized * normalized).product();
    CrossoverResponse {
        lowpass: denominator.inv().powi(2),
        highpass: (numerator / denominator).powi(2),
        allpass: mirrored / denominator,
    }
}

/// Returns the impulse response of every band of a split.
fn impulse_response<const COUNT: usize>(coefficients: &SplitCoefficients<COUNT>) -> Vec<SplitBands<COUNT>> {
    let mut splitter = LinkwitzRileySplitter::new();
    (0..IMPULSE_SAMPLES)
        .map(|sample| splitter.process(if sample == 0 { 1.0 } else { 0.0 }, coefficients))
        .collect()
}

/// Expects every band and the band sum of a split to follow the analytical responses at every comparison frequency.
fn expect_analytical_bands<const COUNT: usize>(
    frequencies: [f32; COUNT],
    designed: [f64; COUNT],
    sample_rate: f32,
    slope: CrossoverSlope,
) {
    let impulse = impulse_response(&SplitCoefficients::design(frequencies, sample_rate, slope));
    let sample_rate = f64::from(sample_rate);
    for frequency in logarithmic_frequencies(20.0, sample_rate * 0.45) {
        let angular = TAU * frequency / sample_rate;
        let responses = designed.map(|crossover| crossover_response(crossover, slope, sample_rate, angular));
        let mut upward = Complex64::ONE;
        let mut expected = Vec::new();
        for (index, response) in responses.iter().enumerate() {
            let compensation: Complex64 = responses.iter().skip(index + 1).map(|higher| higher.allpass).product();
            expected.push(upward * response.lowpass * compensation);
            upward *= response.highpass;
        }
        expected.push(upward);
        for (band, expected) in expected.into_iter().enumerate() {
            let measured = transform(
                impulse.iter().map(|bands| bands.iter().nth(band).expect("band")),
                angular,
            );
            assert!(
                (measured - expected).norm() < RESPONSE_TOLERANCE,
                "band {band} of {COUNT} crossovers, {slope:?}, {frequency} Hz: {measured} vs {expected}"
            );
        }
        let sum = transform(impulse.iter().map(|bands| bands.iter().sum()), angular);
        let allpass: Complex64 = responses.iter().map(|response| response.allpass).product();
        assert!((sum - allpass).norm() < RESPONSE_TOLERANCE, "sum at {frequency} Hz");
        assert!((sum.norm() - 1.0).abs() < RESPONSE_TOLERANCE, "level at {frequency} Hz");
    }
}

/// Each band of two to four follows its analytical filter at both slopes,
/// and all bands sum to an allpass with a flat level.
#[test]
fn bands_match_the_analog_prototypes_and_sum_flat() {
    let [first, second, third] = CROSSOVERS;
    for slope in SLOPES {
        expect_analytical_bands([first], [first].map(f64::from), SAMPLE_RATE, slope);
        expect_analytical_bands([first, second], [first, second].map(f64::from), SAMPLE_RATE, slope);
        expect_analytical_bands([first, second, third], CROSSOVERS.map(f64::from), SAMPLE_RATE, slope);
    }
}

/// A crossover above 95 percent of the Nyquist frequency splits as one at that frequency,
/// and one just below it keeps its own frequency.
#[test]
fn crossovers_near_nyquist_are_designed_at_the_limit() {
    let sample_rate = 16_000.0_f32;
    let limit = MAX_DESIGN_FREQUENCY_RATIO * f64::from(sample_rate);
    assert!((limit - 7600.0).abs() < 1.0e-9);
    for slope in SLOPES {
        expect_analytical_bands([1000.0, 7599.0], [1000.0, 7599.0], sample_rate, slope);
        for above in [7601.0, 8000.0, 20_000.0] {
            expect_analytical_bands([1000.0, above], [1000.0, limit], sample_rate, slope);
        }
    }
}

/// The lowest crossovers taken from a larger split are those of a split designed for them alone.
#[test]
fn splits_share_the_designs_of_their_lowest_crossovers() {
    let [first, second, _] = CROSSOVERS;
    for slope in SLOPES {
        let all = SplitCoefficients::design(CROSSOVERS, SAMPLE_RATE, slope);
        assert_eq!(all.lowest(), SplitCoefficients::design([first], SAMPLE_RATE, slope));
        assert_eq!(
            all.lowest(),
            SplitCoefficients::design([first, second], SAMPLE_RATE, slope)
        );
        assert_eq!(all.lowest(), all);
    }
}

/// A non-finite sample is reported until a reset, after which the splitter starts without history.
#[test]
fn non_finite_input_is_reported_and_reset_clears_it() {
    for slope in SLOPES {
        let coefficients = SplitCoefficients::design(CROSSOVERS, SAMPLE_RATE, slope);
        for poison in [f64::NAN, f64::INFINITY] {
            let mut splitter = LinkwitzRileySplitter::new();
            let _ = splitter.process(0.5, &coefficients);
            assert!(splitter.has_finite_state());
            let _ = splitter.process(poison, &coefficients);
            for _ in 0..100 {
                let _ = splitter.process(0.0, &coefficients);
            }
            assert!(!splitter.has_finite_state());
            splitter.reset();
            assert!(splitter.has_finite_state());
            let mut fresh = LinkwitzRileySplitter::new();
            for sample in [1.0, -0.5, 0.25] {
                assert_eq!(
                    splitter.process(sample, &coefficients),
                    fresh.process(sample, &coefficients)
                );
            }
        }
    }
}

/// Returns the time constant in samples of the slowest pole pair that either slope gives a crossover.
/// The analog poles have half the lowest damping of the prototypes, and the bilinear transform maps them.
fn decay_samples(crossover: f32, sample_rate: f32) -> f64 {
    let share = (f64::from(crossover) / f64::from(sample_rate)).min(MAX_DESIGN_FREQUENCY_RATIO);
    let real_part = (PI / 8.0).sin();
    let pole = Complex64::new(-real_part, (PI / 8.0).cos()) * (PI * share).tan();
    let mapped = (1.0 + pole) / (1.0 - pole);
    -1.0 / mapped.norm().ln()
}

/// Three crossovers in the plugin's ordered range.
fn ordered_crossovers() -> impl Strategy<Value = [f32; 3]> {
    prop::array::uniform3(20.0_f32..=20_000.0).prop_map(|requested| order_crossovers(requested).expect("finite"))
}

/// One of the two slopes.
fn slope() -> impl Strategy<Value = CrossoverSlope> {
    prop::sample::select(SLOPES.to_vec())
}

proptest! {
    #![proptest_config(property_config(64))]

    /// Any glide between ordered crossovers keeps noise bounded at any sample rate.
    /// The bands stay finite, and silence after the glide lets them ring out, as only stable filters do.
    #[test]
    fn any_crossover_glide_stays_stable_at_any_rate(
        sample_rate in prop_oneof![1.0_f32..8000.0, 8000.0_f32..=2_822_400.0],
        start in ordered_crossovers(),
        end in ordered_crossovers(),
        glide_samples in 1_usize..2000,
        slope in slope(),
        seed in any::<u64>(),
    ) {
        let mut splitter = LinkwitzRileySplitter::new();
        for (sample, input) in noise(seed).take(3000).enumerate() {
            let share = (sample as f32 / glide_samples as f32).min(1.0);
            let mut frequencies = start;
            for (frequency, target) in frequencies.iter_mut().zip(end) {
                *frequency = (target - *frequency).mul_add(share, *frequency);
            }
            let coefficients = SplitCoefficients::design(frequencies, sample_rate, slope);
            let bands = splitter.process(input, &coefficients);
            prop_assert!(bands.iter().all(|band| band.abs() < 16.0), "sample {sample}: {bands:?}");
        }
        prop_assert!(splitter.has_finite_state());

        let coefficients = SplitCoefficients::design(end, sample_rate, slope);
        let slowest = end.into_iter().map(|crossover| decay_samples(crossover, sample_rate)).fold(0.0, f64::max);
        let ring_out = (slowest * 30.0) as usize + 100;
        // At high rates the decay takes too many samples for a unit test, and the bound above still holds.
        prop_assume!(ring_out <= 60_000);
        let mut last = 0.0_f64;
        for sample in 0..ring_out + 100 {
            let bands = splitter.process(0.0, &coefficients);
            if sample >= ring_out {
                last = bands.iter().fold(last, |peak, band| peak.max(band.abs()));
            }
        }
        prop_assert!(last < 1.0e-3, "still ringing at {last}");
    }
}
