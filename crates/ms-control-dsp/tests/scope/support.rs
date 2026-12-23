//! Signals and measurements that the scope tests share.

use std::f64::consts::TAU;

use ms_control_dsp::scope::{ScopeParticle, ScopeViewport};
use proptest::prelude::*;

/// Sample rate of the tests in hertz.
pub const SAMPLE_RATE: f64 = 48_000.0;

/// Returns the property test configuration for a default number of cases, which `PROPTEST_CASES` overrides.
/// Failures are kept as named unit tests, never as persisted seed files.
pub fn property_config(default_cases: u32) -> ProptestConfig {
    let cases = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(default_cases);
    ProptestConfig {
        cases,
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

/// Returns a sine with an amplitude for each channel, where a negative one inverts the polarity.
pub fn sine(frequency: f64, amplitudes: [f64; 2], sample_rate: f64, frames: usize) -> Vec<[f32; 2]> {
    (0..frames)
        .map(|frame| {
            let value = (TAU * frequency * frame as f64 / sample_rate).sin();
            amplitudes.map(|amplitude| (amplitude * value) as f32)
        })
        .collect()
}

/// Returns the sum of every color channel of the particles.
pub fn total_weight(particles: &[ScopeParticle]) -> [f64; 3] {
    let mut total = [0.0; 3];
    for particle in particles {
        for (total, channel) in total.iter_mut().zip(particle.color) {
            *total += f64::from(channel);
        }
    }
    total
}

/// Asserts that every channel of two colors differs by at most a tolerance.
#[track_caller]
pub fn assert_color(actual: [f32; 3], expected: [f32; 3], tolerance: f32) {
    let close = actual
        .iter()
        .zip(expected)
        .all(|(actual, expected)| (actual - expected).abs() <= tolerance);
    assert!(close, "{actual:?} is not {expected:?}");
}

/// Asserts that a place differs from the expected one by at most a tolerance.
#[track_caller]
pub fn assert_place([x, y]: [f32; 2], [expected_x, expected_y]: [f32; 2], tolerance: f32) {
    assert!(
        (x - expected_x).abs() <= tolerance && (y - expected_y).abs() <= tolerance,
        "[{x}, {y}] is not [{expected_x}, {expected_y}]"
    );
}

prop_compose! {
    /// Returns a viewport inside the plot.
    pub fn viewports()(
        x in 0.0_f32..0.9,
        y in 0.0_f32..0.9,
        width in 0.05_f32..1.0,
        height in 0.05_f32..1.0,
        plot_aspect in 0.2_f32..5.0,
        plot_height in 20.0_f32..2000.0,
    ) -> ScopeViewport {
        ScopeViewport { x, y, width: width.min(1.0 - x), height: height.min(1.0 - y), plot_aspect, plot_height }
    }
}
