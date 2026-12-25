//! Level, frequency, and phase colors.

use ms_control_dsp::scope::{
    DEFAULT_ALERT_COLOR, SCOPE_BAND_COUNT, ScopeColoring, ScopeColors, frequency_color, level_color, linear_from_srgb,
    phase_color,
};

use crate::support::{SAMPLE_RATE, assert_color, sine};

/// Levels from -1 dBFS have the alert color, and lower ones run from blue through green and yellow to amber.
#[test]
fn level_colors_follow_the_level() {
    let alert = [0.9, 0.1, 0.2];
    let color = |decibels: f32| level_color(10.0_f32.powf(decibels / 20.0), alert);
    assert_color(color(-0.99), alert, 0.0);
    assert_color(color(-1.01), linear_from_srgb([1.0, 0.72, 0.08]), 1.0e-6);
    assert_color(level_color(0.0, alert), linear_from_srgb([0.08, 0.1, 0.35]), 0.0);
    assert_color(color(-60.0), linear_from_srgb([0.08, 0.1, 0.35]), 1.0e-5);
    let [red, green, blue] = color(-42.0);
    assert!(blue > green && green > red);
    let [red, green, blue] = color(-16.0);
    assert!(green > red && green > blue);
    let [red, green, blue] = color(-6.0);
    assert!(red > green && green > blue);
}

/// Levels 6 dB apart have clearly different colors over the range of music.
#[test]
fn typical_levels_have_distinct_colors() {
    let color = |decibels: f32| level_color(10.0_f32.powf(decibels / 20.0), DEFAULT_ALERT_COLOR);
    for decibels in [-42.0, -36.0, -30.0, -24.0, -18.0, -12.0] {
        let louder = color(decibels + 6.0);
        let difference: f32 = color(decibels)
            .iter()
            .zip(louder)
            .map(|(quieter, louder)| (louder - quieter).abs())
            .sum();
        assert!(difference > 0.25, "{decibels} dB differs by {difference}");
    }
    assert_color(
        linear_from_srgb([221.0, 139.0, 101.0].map(|channel| channel / 255.0)),
        DEFAULT_ALERT_COLOR,
        1.0e-6,
    );
}

/// The palette has its colors at their frequencies, mixes them halfway on the logarithmic axis, and ends at its ends.
/// The ends have a tolerance because an optimized build can round the `powf` of the two sides differently.
#[test]
fn frequency_colors_follow_the_palette() {
    assert_color(frequency_color(1000.0), linear_from_srgb([0.2, 1.0, 0.15]), 1.0e-5);
    assert_color(frequency_color(5.0), linear_from_srgb([1.0, 0.06, 0.04]), 1.0e-6);
    assert_color(frequency_color(40_000.0), linear_from_srgb([0.95, 0.3, 1.0]), 1.0e-6);
    let [low, high] = [[0.1, 0.9, 1.0], [0.2, 0.45, 1.0]].map(linear_from_srgb);
    let mut middle = low;
    for (channel, high) in middle.iter_mut().zip(high) {
        *channel = channel.midpoint(high);
    }
    assert_color(frequency_color(32_000_000.0_f32.sqrt()), middle, 1.0e-5);
}

/// A sine draws mostly in the band of its frequency, and the band colors add to white.
#[test]
fn sines_fall_into_their_bands() {
    for (band, frequency) in [50.0, 1000.0, 12_000.0].into_iter().enumerate() {
        let mut coloring = ScopeColoring::new(SAMPLE_RATE, ScopeColors::Frequency);
        let mut energies = [0.0_f32; SCOPE_BAND_COUNT];
        let mut white = [0.0; 3];
        for frame in sine(frequency, [0.5, -0.25], SAMPLE_RATE, 9600) {
            let bands = coloring.process(frame);
            assert_eq!(bands.len(), SCOPE_BAND_COUNT);
            white = [0.0; 3];
            for (energy, band) in energies.iter_mut().zip(bands) {
                assert!(band.sample[1].mul_add(2.0, band.sample[0]).abs() < 1.0e-6);
                *energy += band.sample[0].powi(2);
                for (sum, channel) in white.iter_mut().zip(band.color) {
                    *sum += channel;
                }
            }
        }
        assert_color(white, [1.0; 3], 1.0e-6);
        let total: f32 = energies.iter().sum();
        assert!(energies[band] > 0.98 * total);
    }
}

/// The phase colors follow the correlation within a few times 10 ms, and a single channel has the middle color.
#[test]
fn phase_colors_follow_the_correlation() {
    let mut coloring = ScopeColoring::new(SAMPLE_RATE, ScopeColors::Phase);
    for (amplitudes, correlation) in [([0.5, 0.25], 1.0), ([0.5, -0.5], -1.0), ([0.5, 0.0], 0.0)] {
        let mut color = [0.0; 3];
        for frame in sine(1000.0, amplitudes, SAMPLE_RATE, 9600) {
            color = coloring.process(frame)[0].color;
        }
        assert_color(color, phase_color(correlation), 1.0e-3);
    }
    assert_color(phase_color(1.0), [0.1, 0.45, 1.0], 0.0);
    assert_color(phase_color(-1.0), [1.0, 0.07, 0.1], 1.0e-6);
}

/// Samples that are not finite draw nothing and leave no trace in the following colors.
#[test]
fn invalid_samples_change_no_color() {
    for colors in ScopeColors::ALL {
        let mut clean = ScopeColoring::new(SAMPLE_RATE, colors);
        let mut disturbed = ScopeColoring::new(SAMPLE_RATE, colors);
        for frame in sine(500.0, [0.5, 0.2], SAMPLE_RATE, 500) {
            for invalid in [[f32::NAN, 0.0], [0.0, f32::INFINITY]] {
                assert_eq!(disturbed.process(invalid).len(), 0);
            }
            assert_eq!(disturbed.process(frame), clean.process(frame));
        }
    }
}
