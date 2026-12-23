//! Recovery of the Side that narrowing removes, checked with a Side tone and exact comparisons.

use std::f64::consts::SQRT_2;

use ms_control_dsp::{BandParameters, StripLayout, StripParameters};

use crate::support::{GLIDE_SAMPLES, LAYOUTS, assert_identical, largest_step, noise, render, settled, sines};

/// Frames before a measurement, which lets the allpass paths settle.
const SETTLE_FRAMES: usize = 24_000;
/// Frames of a measurement, a whole number of periods of every test tone.
const MEASURE_FRAMES: usize = 4800;

/// Levels of Mid and Side and how alike they are.
struct Measurement {
    /// Root mean square of Mid.
    mid: f64,
    /// Root mean square of Side.
    side: f64,
    /// Normalized correlation between Mid and Side.
    correlation: f64,
}

/// Processes a pure Side tone within half of full scale through a settled strip and measures its end.
fn measure_side_tone(parameters: &StripParameters, frequency: f64) -> Measurement {
    let input: Vec<_> = sines(frequency, frequency, SETTLE_FRAMES + MEASURE_FRAMES)
        .into_iter()
        .map(|[left, right]| [left, -right])
        .collect();
    let output = render(&mut settled(parameters, StripLayout::Stereo), &input, 480);
    let [mut mid_energy, mut side_energy, mut product] = [0.0_f64; 3];
    for &[left, right] in output.iter().skip(SETTLE_FRAMES) {
        let mid = f64::from(left).midpoint(f64::from(right));
        let side = (f64::from(left) - f64::from(right)) * 0.5;
        mid_energy = mid.mul_add(mid, mid_energy);
        side_energy = side.mul_add(side, side_energy);
        product = mid.mul_add(side, product);
    }
    Measurement {
        mid: (mid_energy / MEASURE_FRAMES as f64).sqrt(),
        side: (side_energy / MEASURE_FRAMES as f64).sqrt(),
        correlation: product / (mid_energy * side_energy).sqrt().max(f64::MIN_POSITIVE),
    }
}

/// Below Width one, Recover adds the removed share of Side to Mid at 90 degrees, and Side keeps its level.
#[test]
fn recovery_returns_the_removed_side_in_quadrature() {
    let input_level = 0.5 / SQRT_2;
    let remaining = 0.5 * input_level;
    for recover_percent in [100.0, 200.0] {
        let parameters = StripParameters {
            width: 0.5,
            recover_percent,
            ..StripParameters::default()
        };
        for frequency in [50.0, 1000.0, 10_000.0] {
            let measured = measure_side_tone(&parameters, frequency);
            let recovered = f64::from(recover_percent) / 100.0 * remaining;
            assert!((measured.side - remaining).abs() < 0.002 * input_level);
            assert!((measured.mid - recovered).abs() < 0.002 * input_level);
            // The paths are designed within one degree of a quarter turn.
            assert!(measured.correlation.abs() < 1.0_f64.to_radians().sin());
        }
    }
}

/// Recover adds nothing while Width removes nothing, and nothing of a Side that is off.
#[test]
fn recovery_needs_a_removed_side() {
    let input: Vec<_> = noise(40, 3000).into_iter().map(|[side, _]| [side, -side]).collect();
    for (width, side_decibels) in [(1.0, 0.0), (1.6, 0.0), (0.5, -60.0)] {
        let parameters = StripParameters {
            width,
            side_decibels,
            recover_percent: 200.0,
            ..StripParameters::default()
        };
        let output = render(&mut settled(&parameters, StripLayout::Stereo), &input, 64);
        assert!(output.iter().all(|&[left, right]| left + right == 0.0));
    }
}

/// Recovery follows the Width of each band, so only a narrowed band returns its Side in Mid.
#[test]
fn recovery_follows_each_band() {
    let mut parameters = StripParameters {
        recover_percent: 100.0,
        crossovers: [300.0, 4000.0, 12_000.0],
        ..StripParameters::default()
    };
    parameters.bands[1] = BandParameters {
        width: 0.5,
        ..BandParameters::default()
    };
    let narrowed = measure_side_tone(&parameters, 8000.0);
    assert!((narrowed.mid - narrowed.side).abs() < 0.005 * narrowed.side);
    let untouched = measure_side_tone(&parameters, 40.0);
    assert!(untouched.mid < 0.005 * untouched.side);
}

/// The allpass paths run while recovery is off, so once its glide ends the output is that of a strip that always had it.
/// Turning it off returns to the direct signal bit for bit.
#[test]
fn recovery_engages_with_a_current_history() {
    let input = sines(300.0, 700.0, 6 * GLIDE_SAMPLES);
    let direct = StripParameters {
        width: 0.4,
        ..StripParameters::default()
    };
    let recovering = StripParameters {
        recover_percent: 150.0,
        ..direct
    };
    let start = 3 * GLIDE_SAMPLES;
    for (first, second) in [(direct, recovering), (recovering, direct)] {
        let expected = render(&mut settled(&second, StripLayout::Stereo), &input, 100);
        let mut processor = settled(&first, StripLayout::Stereo);
        let mut output = render(&mut processor, &input[..start], 100);
        processor.shared().set_parameters(&second);
        output.extend(render(&mut processor, &input[start..], 100));
        assert_identical(&output[start + GLIDE_SAMPLES..], &expected[start + GLIDE_SAMPLES..]);
        assert!(largest_step(&output[start - 100..]) < 2.0 * largest_step(&input));
    }
}

/// A strip that was neutral or bypassed also engages recovery with a current history.
#[test]
fn a_neutral_strip_keeps_the_history_current() {
    let input = noise(41, 4 * GLIDE_SAMPLES);
    let recovering = StripParameters {
        width: 0.4,
        recover_percent: 150.0,
        swap: true,
        ..StripParameters::default()
    };
    let start = 2 * GLIDE_SAMPLES;
    let expected = render(&mut settled(&recovering, StripLayout::Stereo), &input, 100);
    let mut processor = settled(
        &StripParameters {
            bypass: true,
            ..recovering
        },
        StripLayout::Stereo,
    );
    let _ = render(&mut processor, &input[..start], 100);
    processor.shared().set_parameters(&recovering);
    let output = render(&mut processor, &input[start..], 100);
    assert_identical(&output[GLIDE_SAMPLES..], &expected[start + GLIDE_SAMPLES..]);
}

/// Recover does nothing for a mono input, which has no Side, so it stays bit for bit neutral.
#[test]
fn mono_input_ignores_recovery() {
    let input = noise(42, 1000);
    let expected: Vec<_> = input.iter().map(|frame| [frame[0]; 2]).collect();
    let parameters = StripParameters {
        recover_percent: 200.0,
        ..StripParameters::default()
    };
    for layout in LAYOUTS.into_iter().filter(|&layout| layout != StripLayout::Stereo) {
        assert_identical(&render(&mut settled(&parameters, layout), &input, 64), &expected);
    }
}
