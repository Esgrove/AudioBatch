//! Projections, the shape of the displays, and the automatic gain.

use std::f64::consts::SQRT_2;

use ms_control_dsp::scope::{
    SCOPE_PLOT_RADIUS, ScopeDisplay, ScopeGain, ScopeGainChoice, ScopePoint, ScopeViewport, fit_scope_display,
    project_lissajous, project_polar_sample,
};
use proptest::prelude::*;

use crate::support::{SAMPLE_RATE, property_config, sine};

/// Largest automatic gain, 30 dB.
const LARGEST_GAIN: f32 = 31.622_776;

/// Follows a signal through the projection.
fn follow(gain: &mut ScopeGain, signal: &[[f32; 2]]) {
    for point in signal.iter().copied().filter_map(project_lissajous) {
        gain.follow(point);
    }
}

/// Returns the automatic gain in decibels.
fn automatic_decibels(gain: &ScopeGain) -> f64 {
    20.0 * f64::from(gain.gain(ScopeGainChoice::Automatic)).log10()
}

/// Returns the gain in decibels that brings a level in shares of the plot radius to 90% of it.
fn expected_decibels(level: f64) -> f64 {
    20.0 * (0.9 / level).log10()
}

/// Mono is vertical and reaches the plot radius at full scale, a single channel lies on the diagonal of its side,
/// and inverted polarity is horizontal.
#[test]
fn directions_follow_the_channels() {
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    for (sample, x, y) in [
        ([1.0, 1.0], 0.0, SCOPE_PLOT_RADIUS),
        ([1.0, 0.0], -diagonal, diagonal),
        ([0.0, 1.0], diagonal, diagonal),
        ([-1.0, 1.0], SCOPE_PLOT_RADIUS, 0.0),
        ([-1.0, -1.0], 0.0, -SCOPE_PLOT_RADIUS),
    ] {
        let point = project_lissajous(sample).expect("a finite projection");
        assert!((point.x - x).abs() < 1.0e-6 && (point.y - y).abs() < 1.0e-6);
    }
    let folded = project_polar_sample([-1.0, 0.0]).expect("a finite projection");
    assert!((folded.x + diagonal).abs() < 1.0e-6 && (folded.y - diagonal).abs() < 1.0e-6);
}

/// Samples that are not finite, or overflow in the plane, have no point.
#[test]
fn invalid_samples_have_no_point() {
    for sample in [
        [f32::NAN, 0.0],
        [0.0, f32::INFINITY],
        [f32::NEG_INFINITY; 2],
        [f32::MAX; 2],
    ] {
        assert_eq!(project_lissajous(sample), None);
        assert_eq!(project_polar_sample(sample), None);
    }
}

/// Lissajous is the largest square in the middle of its viewport, and the other displays the largest half disc.
#[test]
fn displays_keep_their_shape() {
    let viewport = ScopeViewport {
        x: 0.5,
        y: 0.0,
        width: 0.5,
        height: 0.5,
        plot_aspect: 2.0,
        ..ScopeViewport::default()
    };
    // The viewport is twice as wide as high, which is the shape of a half disc.
    let square = fit_scope_display(&viewport, ScopeDisplay::Lissajous);
    assert!((square.origin_x - 0.75).abs() < 1.0e-6 && (square.origin_y - 0.25).abs() < 1.0e-6);
    assert!((square.radius - 0.25).abs() < 1.0e-6);
    let half_disc = fit_scope_display(&viewport, ScopeDisplay::PolarLevel);
    assert!((half_disc.origin_x - 0.75).abs() < 1.0e-6 && (half_disc.origin_y - 0.5).abs() < 1.0e-6);
    assert!((half_disc.radius - 0.5).abs() < 1.0e-6);
}

/// Fixed gains do not depend on the signal.
#[test]
fn fixed_gains_ignore_the_signal() {
    let mut gain = ScopeGain::new(SAMPLE_RATE);
    follow(&mut gain, &sine(1000.0, [0.1; 2], SAMPLE_RATE, 48_000));
    for choice in ScopeGainChoice::ALL {
        if let Some(decibels) = choice.decibels() {
            assert!((gain.gain(choice) / 10.0_f32.powf(decibels / 20.0) - 1.0).abs() < 1.0e-5);
        }
    }
}

/// The automatic gain brings the peaks of a steady sine to 90% of the radius, between 0 and 30 dB.
#[test]
fn automatic_gain_brings_a_sine_near_the_edge() {
    for (amplitude, expected) in [(0.5, 1.8), (0.1, 9.0), (2.0, 1.0), (0.01, LARGEST_GAIN)] {
        let mut gain = ScopeGain::new(SAMPLE_RATE);
        follow(&mut gain, &sine(1000.0, [amplitude; 2], SAMPLE_RATE, 96_000));
        assert!((gain.gain(ScopeGainChoice::Automatic) / expected - 1.0).abs() < 0.02);
    }
}

/// A steady level rises by its attack time of 10 ms and falls by its release time of 1.5 seconds.
#[test]
fn automatic_gain_follows_its_time_constants() {
    let value = 0.5_f64;
    let settled = value * (1.0 + SQRT_2) * 0.5;
    let steady = [[0.5_f32; 2]; 480];
    let mut gain = ScopeGain::new(SAMPLE_RATE);
    follow(&mut gain, &steady);
    let risen = -(-1.0_f64).exp_m1();
    let level = value * SQRT_2.mul_add(risen.sqrt(), risen) * 0.5;
    assert!((automatic_decibels(&gain) - expected_decibels(level)).abs() < 0.01);
    for _ in 0..100 {
        follow(&mut gain, &steady);
    }
    assert!((automatic_decibels(&gain) - expected_decibels(settled)).abs() < 0.01);
    follow(&mut gain, &vec![[0.0; 2]; 72_000]);
    // The mean square decays before the RMS envelope is free to fall, which delays the release slightly.
    let expected = expected_decibels(settled * (-1.0_f64).exp());
    assert!((automatic_decibels(&gain) - expected).abs() < 0.1);
}

/// A level 60 dB below the radius or less holds the gain, and invalid points change nothing.
#[test]
fn automatic_gain_holds_without_a_level() {
    let mut gain = ScopeGain::new(SAMPLE_RATE);
    follow(&mut gain, &sine(1000.0, [0.0009; 2], SAMPLE_RATE, 48_000));
    assert_eq!(gain.gain(ScopeGainChoice::Automatic).to_bits(), 1.0_f32.to_bits());
    follow(&mut gain, &sine(1000.0, [0.0011; 2], SAMPLE_RATE, 48_000));
    assert!((gain.gain(ScopeGainChoice::Automatic) - LARGEST_GAIN).abs() < 1.0e-4);
    follow(&mut gain, &sine(1000.0, [0.25; 2], SAMPLE_RATE, 48_000));
    let before = gain.gain(ScopeGainChoice::Automatic);
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        gain.follow(ScopePoint { x: invalid, y: 0.0 });
        gain.follow(ScopePoint { x: 0.0, y: invalid });
    }
    assert_eq!(gain.gain(ScopeGainChoice::Automatic).to_bits(), before.to_bits());
}

/// The gain follows the same curve in seconds at every sample rate.
#[test]
fn automatic_gain_does_not_depend_on_the_sample_rate() {
    let rates = [44_100.0, 96_000.0];
    let mut gains = rates.map(ScopeGain::new);
    for step in 0..200 {
        let amplitude = if step < 50 { 0.5 } else { 0.05 };
        for (gain, rate) in gains.iter_mut().zip(rates) {
            follow(gain, &sine(1000.0, [amplitude; 2], rate, (rate * 0.01) as usize));
        }
        let [low, high] = gains.each_ref().map(automatic_decibels);
        assert!((low - high).abs() < 0.1);
    }
}

proptest! {
    #![proptest_config(property_config(256))]

    /// The projection is a rotation, swapping the channels mirrors it, and Polar sample only folds its lower half.
    #[test]
    fn projections_rotate(left in -4.0_f32..4.0, right in -4.0_f32..4.0) {
        let point = project_lissajous([left, right]).expect("a finite projection");
        let energy = f64::from(left).mul_add(f64::from(left), f64::from(right).powi(2));
        let projected = f64::from(point.x).mul_add(f64::from(point.x), f64::from(point.y).powi(2));
        prop_assert!((energy - projected).abs() <= 1.0e-6 * energy.max(1.0e-6));
        let swapped = project_lissajous([right, left]).expect("a finite projection");
        prop_assert_eq!(swapped, ScopePoint { x: -point.x, y: point.y });
        let polar = project_polar_sample([left, right]).expect("a finite projection");
        let sign = if point.y < 0.0 { -1.0 } else { 1.0 };
        prop_assert!(polar.y >= 0.0);
        prop_assert_eq!(polar, ScopePoint { x: sign * point.x, y: sign * point.y });
    }

    /// The automatic gain stays between 0 and 30 dB for any input, however extreme.
    #[test]
    fn automatic_gain_stays_within_its_bounds(
        sample_rate in 8000.0_f64..768_000.0,
        samples in prop::collection::vec(any::<[f32; 2]>(), 1..200),
    ) {
        let mut gain = ScopeGain::new(sample_rate);
        for [x, y] in samples {
            gain.follow(ScopePoint { x, y });
            let automatic = gain.gain(ScopeGainChoice::Automatic);
            prop_assert!((1.0..=LARGEST_GAIN).contains(&automatic));
        }
    }
}
