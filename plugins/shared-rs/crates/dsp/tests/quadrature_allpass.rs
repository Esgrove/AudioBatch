//! Contracts of the quadrature allpass pair, against its transfer function evaluated independently of the design.

mod support;

use std::f64::consts::TAU;

use plugin_shared_dsp::{
    AllpassCoefficients, AllpassPath, QUADRATURE_HIGHEST_FREQUENCY, QUADRATURE_HIGHEST_SHARE,
    QUADRATURE_LOWEST_FREQUENCY, QUADRATURE_PHASE_TOLERANCE_DEGREES, QuadratureDesign,
};
use proptest::prelude::*;
use realfft::num_complex::Complex64;

use support::{logarithmic_frequencies, noise, property_config, transform};

/// Common sample rates in hertz that the design must cover.
const SAMPLE_RATES: [f32; 6] = [44_100.0, 48_000.0, 88_200.0, 96_000.0, 176_400.0, 192_000.0];
/// Lowest sample rate in hertz whose covered band the property tests check.
const LOWEST_CHECKED_RATE: f32 = 1000.0;
/// Highest sample rate in hertz at which the design meets the phase bound.
const HIGHEST_BOUNDED_RATE: f32 = 768_000.0;

/// Evaluates the documented transfer function of a path at an angular frequency in radians per sample.
/// The sections share one numerator and one denominator, so this does not repeat the design's own evaluation.
fn response(coefficients: &AllpassCoefficients, angular_frequency: f64) -> Complex64 {
    let inverse = Complex64::from_polar(1.0, -angular_frequency);
    let numerator: Complex64 = coefficients
        .sections()
        .map(|section| section - inverse * inverse)
        .product();
    let denominator: Complex64 = coefficients
        .sections()
        .map(|section| 1.0 - inverse * inverse * section)
        .product();
    let delay = if coefficients.is_delayed() {
        inverse
    } else {
        Complex64::ONE
    };
    delay * numerator / denominator
}

/// Returns the highest frequency in hertz that the phase bound covers at a sample rate.
fn highest_covered_frequency(sample_rate: f32) -> f64 {
    QUADRATURE_HIGHEST_FREQUENCY.min(f64::from(sample_rate) * QUADRATURE_HIGHEST_SHARE)
}

/// Returns by how many degrees the reference path leads the quadrature path at a frequency in hertz.
fn phase_lead(design: &QuadratureDesign, frequency: f64, sample_rate: f32) -> f64 {
    let angular = TAU * frequency / f64::from(sample_rate);
    (response(&design.reference, angular) / response(&design.quadrature, angular))
        .arg()
        .to_degrees()
}

/// At common sample rates, both paths are stable allpasses,
/// and the reference path leads by 90 degrees within the bound across the covered band.
#[test]
fn paths_are_allpass_and_in_quadrature_across_the_band() {
    for sample_rate in SAMPLE_RATES {
        let design = QuadratureDesign::new(sample_rate);
        assert!(design.phase_error_degrees <= QUADRATURE_PHASE_TOLERANCE_DEGREES);
        assert!(!design.reference.is_delayed());
        assert!(design.quadrature.is_delayed());
        for path in [&design.reference, &design.quadrature] {
            assert!(path.sections().count() >= 2);
            assert!(path.sections().all(|section| section.abs() < 1.0));
        }
        for frequency in logarithmic_frequencies(QUADRATURE_LOWEST_FREQUENCY, highest_covered_frequency(sample_rate)) {
            let angular = TAU * frequency / f64::from(sample_rate);
            for path in [&design.reference, &design.quadrature] {
                assert!((response(path, angular).norm() - 1.0).abs() < 1.0e-12);
            }
            let lead = phase_lead(&design, frequency, sample_rate);
            assert!(
                (lead - 90.0).abs() <= QUADRATURE_PHASE_TOLERANCE_DEGREES,
                "{lead} degrees at {frequency} Hz and {sample_rate} Hz"
            );
        }
    }
}

/// Above the bounded rates the largest design keeps its deviation small.
#[test]
fn the_highest_supported_rate_stays_close_to_quadrature() {
    let sample_rate = 2_822_400.0;
    let design = QuadratureDesign::new(sample_rate);
    assert!(design.phase_error_degrees < 5.0);
    for frequency in logarithmic_frequencies(QUADRATURE_LOWEST_FREQUENCY, highest_covered_frequency(sample_rate)) {
        assert!((phase_lead(&design, frequency, sample_rate) - 90.0).abs() < 5.0);
    }
}

/// The processed impulse response of each path is that of its transfer function.
#[test]
fn paths_process_their_transfer_functions() {
    /// Rate at which the slowest section decays within the measured samples.
    const SAMPLE_RATE: f32 = 8000.0;
    let design = QuadratureDesign::new(SAMPLE_RATE);
    for coefficients in [&design.reference, &design.quadrature] {
        let mut path = AllpassPath::new(coefficients.clone());
        let impulse: Vec<_> = (0..16_384)
            .map(|sample| path.process(if sample == 0 { 1.0 } else { 0.0 }))
            .collect();
        for frequency in logarithmic_frequencies(QUADRATURE_LOWEST_FREQUENCY, highest_covered_frequency(SAMPLE_RATE)) {
            let angular = TAU * frequency / f64::from(SAMPLE_RATE);
            let measured = transform(impulse.iter().copied(), angular);
            assert!(
                (measured - response(coefficients, angular)).norm() < 1.0e-9,
                "{frequency} Hz"
            );
        }
    }
}

/// A cosine on the reference path comes out as the matching sine on the quadrature path,
/// which fixes the sign of the 90 degrees.
#[test]
fn the_quadrature_path_turns_a_cosine_into_a_sine() {
    let sample_rate = 48_000.0;
    let design = QuadratureDesign::new(sample_rate);
    for frequency in [60.0, 1000.0, 15_000.0] {
        let mut reference = AllpassPath::new(design.reference.clone());
        let mut quadrature = AllpassPath::new(design.quadrature.clone());
        let angular = TAU * frequency / f64::from(sample_rate);
        let shift = response(&design.reference, angular).arg();
        let mut worst = 0.0_f64;
        for sample in 0..48_000 {
            let phase = angular * f64::from(sample);
            let input = phase.cos();
            let outputs = [reference.process(input), quadrature.process(input)];
            if sample >= 40_000 {
                let expected = [(phase + shift).cos(), (phase + shift).sin()];
                for (output, expected) in outputs.into_iter().zip(expected) {
                    worst = worst.max((output - expected).abs());
                }
            }
        }
        assert!(
            worst <= QUADRATURE_PHASE_TOLERANCE_DEGREES.to_radians(),
            "{worst} at {frequency} Hz"
        );
    }
}

/// A non-finite sample is reported until a reset, after which the path starts without history.
#[test]
fn non_finite_input_is_reported_and_reset_clears_it() {
    let design = QuadratureDesign::new(48_000.0);
    for coefficients in [&design.reference, &design.quadrature] {
        for poison in [f64::NAN, f64::NEG_INFINITY] {
            let mut path = AllpassPath::new(coefficients.clone());
            let _ = path.process(poison);
            assert!(!path.has_finite_state());
            for _ in 0..100 {
                let _ = path.process(0.0);
            }
            assert!(!path.has_finite_state());
            path.reset();
            assert!(path.has_finite_state());
            let mut fresh = AllpassPath::new(coefficients.clone());
            for sample in [1.0, -0.5, 0.25, 0.0] {
                assert_eq!(path.process(sample).to_bits(), fresh.process(sample).to_bits());
            }
        }
    }
}

proptest! {
    #![proptest_config(property_config(32))]

    /// The phase bound holds at any frequency of the covered band for any sample rate up to the highest bounded one.
    #[test]
    fn any_rate_keeps_the_phase_bound(
        sample_rate in prop_oneof![LOWEST_CHECKED_RATE..8000.0, 8000.0_f32..=HIGHEST_BOUNDED_RATE],
        position in 0.0_f64..=1.0,
    ) {
        let design = QuadratureDesign::new(sample_rate);
        let highest = highest_covered_frequency(sample_rate);
        let frequency = QUADRATURE_LOWEST_FREQUENCY * (highest / QUADRATURE_LOWEST_FREQUENCY).powf(position);
        let lead = phase_lead(&design, frequency, sample_rate);
        // The search measures the bound at discrete points, between which the ripple may rise slightly higher.
        prop_assert!((lead - 90.0).abs() <= QUADRATURE_PHASE_TOLERANCE_DEGREES + 0.01, "{lead} at {frequency} Hz");
    }

    /// Both paths are stable at any sample rate, and never put out more energy than they received,
    /// as a lossless allpass without history guarantees.
    #[test]
    fn any_rate_is_stable_and_lossless(sample_rate in 1.0_f32..=2_822_400.0, low_rate in 1.0_f32..100.0, seed in any::<u64>()) {
        for sample_rate in [sample_rate, low_rate] {
            let design = QuadratureDesign::new(sample_rate);
            for coefficients in [design.reference, design.quadrature] {
                prop_assert!(coefficients.sections().all(|section| section.abs() < 1.0));
                let mut path = AllpassPath::new(coefficients);
                let mut received = 0.0;
                let mut sent = 0.0;
                for input in noise(seed).take(2000) {
                    received += input.powi(2);
                    sent += path.process(input).powi(2);
                    prop_assert!(sent <= received * (1.0 + 1.0e-9), "{sent} of {received}");
                }
                prop_assert!(path.has_finite_state());
            }
        }
    }
}
