//! Analytical contracts of the shared correlation and width estimator.

use plugin_shared_dsp::StereoMoments;

/// Meter after the four bands, as a plugin with a full-band sum uses it.
const FULL_BAND_METER: usize = 4;

/// Returns the reading of the full-band meter.
const fn full_band([.., reading]: [f32; 5]) -> f32 {
    reading
}

/// Checks a finite correlation against an independent analytical expectation.
fn close(actual: f32, expected: f64, tolerance: f64) {
    assert!(actual.is_finite(), "expected {expected}, got unavailable");
    assert!(
        (f64::from(actual) - expected).abs() < tolerance,
        "correlation {actual}, expected {expected} within {tolerance}"
    );
}

#[test]
fn centered_estimator_distinguishes_polarity_orthogonality_and_dc_offsets() {
    let mut correlation = StereoMoments::<5>::new(8000.0);
    for sample in 0..48_000 {
        let phase = std::f64::consts::TAU * 200.0 * f64::from(sample) / 8000.0;
        let sine = phase.sin() as f32;
        let cosine = phase.cos() as f32;
        correlation.push(0, sine, sine * 0.3);
        correlation.push(1, sine, sine * -0.7);
        correlation.push(2, sine, cosine);
        correlation.push(3, sine + 2.0, cosine - 3.0);
    }
    correlation.publish();
    let [positive, negative, orthogonal, offset, _] = correlation.correlations();
    close(positive, 1.0, 1.0e-6);
    close(negative, -1.0, 1.0e-6);
    close(orthogonal, 0.0, 0.004);
    close(offset, f64::from(orthogonal), 1.0e-6);

    correlation.reset();
    for _ in 0..48_000 {
        correlation.push(0, 1.0, -2.0);
    }
    correlation.publish();
    assert!(
        correlation.correlations().into_iter().all(f32::is_nan),
        "DC is not channel variance"
    );
}

#[test]
fn silence_one_sided_low_power_and_non_finite_samples_are_unavailable() {
    let mut correlation = StereoMoments::<5>::new(8000.0);
    assert!(correlation.correlations().into_iter().all(f32::is_nan));
    let initial_revision = correlation.revision();
    for sample in 0..8000 {
        let value = if sample % 2 == 0 { 1.0 } else { -1.0 };
        correlation.push(0, 0.0, 0.0);
        correlation.push(1, value, 0.0);
        correlation.push(2, value * 1.0e-6, value * 1.0e-6);
        correlation.push(3, value * 2.0e-5, value * 2.0e-5);
    }
    correlation.publish();
    assert_eq!(correlation.revision(), initial_revision + 1);
    let [silent, one_sided, low, sufficient, _] = correlation.correlations();
    assert!([silent, one_sided, low].into_iter().all(f32::is_nan));
    close(sufficient, 1.0, 1.0e-6);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        correlation.push(3, bad, 1.0);
        correlation.publish();
        assert!(correlation.correlations().into_iter().all(f32::is_nan));
        for value in [1.0, -1.0] {
            correlation.push(3, value, value);
        }
        correlation.publish();
        close(
            correlation.correlations().get(3).copied().expect("fourth meter"),
            1.0,
            1.0e-6,
        );
        correlation.push(3, 1.0, bad);
        correlation.publish();
        assert!(correlation.correlations().into_iter().all(f32::is_nan));
    }
    correlation.reset();
    assert!(correlation.correlations().into_iter().all(f32::is_nan));
}

#[test]
fn integration_time_is_150_milliseconds_at_every_prepared_rate() {
    for rate in [8000_u32, 44_100, 48_000, 96_000, 192_000] {
        let mut correlation = StereoMoments::<5>::new(rate as f32);
        // Alternating signs give known unit second moments and negligible bounded exponentially weighted means.
        for sample in 0..rate * 4 {
            let value = if sample % 2 == 0 { 1.0 } else { -1.0 };
            correlation.push(0, value, value);
        }
        for step in 1..=3 {
            let count = rate * 15 / 100;
            for sample in 0..count {
                let value = if sample % 2 == 0 { 1.0 } else { -1.0 };
                correlation.push(0, value, -value);
            }
            correlation.publish();
            let elapsed = f64::from(count * step) / f64::from(rate);
            let expected = 2.0_f64.mul_add((-elapsed / 0.15).exp(), -1.0);
            close(
                correlation.correlations().first().copied().expect("first band"),
                expected,
                2.0e-6,
            );
        }
    }
}

/// Feeds one band at the given rate with analytical Mid and Side signals of the given amplitudes.
/// The Mid is a sine and the Side a cosine of the same frequency, so their covariance vanishes over whole periods.
fn feed_mid_side(correlation: &mut StereoMoments<5>, band: usize, mid: f64, side: f64) {
    for sample in 0..48_000 {
        let phase = std::f64::consts::TAU * 200.0 * f64::from(sample) / 8000.0;
        let mid_value = mid * phase.sin();
        let side_value = side * phase.cos();
        correlation.push(band, (mid_value + side_value) as f32, (mid_value - side_value) as f32);
    }
}

#[test]
fn width_is_the_side_to_mid_rms_ratio_of_the_centered_moments() {
    let mut correlation = StereoMoments::<5>::new(8000.0);
    assert!(correlation.widths().into_iter().all(f32::is_nan));
    feed_mid_side(&mut correlation, 0, 0.5, 0.0);
    feed_mid_side(&mut correlation, 1, 0.5, 0.25);
    feed_mid_side(&mut correlation, 2, 0.25, 0.5);
    feed_mid_side(&mut correlation, 3, 0.0, 0.5);
    correlation.publish();
    let [pure_mid, half, double, pure_side, _] = correlation.widths();
    close(pure_mid, 0.0, 1.0e-6);
    close(half, 0.5, 0.005);
    close(double, 2.0, 0.02);
    assert_eq!(pure_side, f32::INFINITY, "Side alone is infinitely wide");
}

#[test]
fn one_sided_bands_have_unit_width_and_silence_has_none() {
    let mut correlation = StereoMoments::<5>::new(8000.0);
    for sample in 0..8000 {
        let value = if sample % 2 == 0 { 0.5 } else { -0.5 };
        correlation.push(0, value, 0.0);
        correlation.push(1, 0.0, value);
        correlation.push(2, 0.0, 0.0);
        correlation.push(3, value * 1.0e-6, value * 1.0e-6);
    }
    correlation.publish();
    let [left, right, silent, low, _] = correlation.widths();
    close(left, 1.0, 1.0e-6);
    close(right, 1.0, 1.0e-6);
    assert!(silent.is_nan() && low.is_nan(), "no Mid or Side power is unavailable");
    let [left_correlation, ..] = correlation.correlations();
    assert!(
        left_correlation.is_nan(),
        "a one-sided band has width but no correlation"
    );

    correlation.push(0, f32::NAN, 0.0);
    correlation.publish();
    assert!(
        correlation.widths()[0].is_nan(),
        "a non-finite sample clears the band's width"
    );
    correlation.reset();
    assert!(correlation.widths().into_iter().all(f32::is_nan));
}

/// The full-band meter keeps its own moments, so it reads independently of every band and clears on its own.
#[test]
fn full_band_meter_is_independent_of_the_band_meters() {
    let mut correlation = StereoMoments::<5>::new(8000.0);
    assert!(full_band(correlation.correlations()).is_nan());
    assert!(full_band(correlation.widths()).is_nan());
    for sample in 0..48_000 {
        let phase = std::f64::consts::TAU * 200.0 * f64::from(sample) / 8000.0;
        let sine = phase.sin() as f32;
        correlation.push(0, sine, sine);
        correlation.push(FULL_BAND_METER, sine, -sine);
    }
    correlation.publish();
    close(correlation.correlations()[0], 1.0, 1.0e-6);
    close(full_band(correlation.correlations()), -1.0, 1.0e-6);
    assert_eq!(
        full_band(correlation.widths()),
        f32::INFINITY,
        "Side alone has infinite width"
    );
    correlation.push(FULL_BAND_METER, f32::NAN, 0.0);
    correlation.publish();
    assert!(full_band(correlation.correlations()).is_nan());
    close(correlation.correlations()[0], 1.0, 1.0e-6);
    correlation.push(FULL_BAND_METER + 1, 1.0, 1.0);
    correlation.reset();
    assert!(full_band(correlation.widths()).is_nan());
}
