//! Particles of the spectral displays and the center frequency.

use ms_control_dsp::scope::{
    LevelRange, SCOPE_BIN_WEIGHT_PER_SECOND, ScopeColors, ScopeDisplay, ScopeParticle, ScopeSpectralDrawing,
    append_spectral_particles, frequency_color, level_color, phase_color, spectral_center_frequency,
};
use plugin_shared_dsp::SpectralPoint;
use proptest::prelude::*;

use crate::support::{assert_color, assert_place, property_config, viewports};

/// Returns a bin with a frequency, position, power, coherence, and balance.
fn bin(frequency: f32, position: f32, power: f32, coherence: f32, balance: f32) -> SpectralPoint {
    let point = SpectralPoint::new(frequency, frequency, 1.0, position, power, coherence);
    point
        .and_then(|point| point.with_balance(balance))
        .expect("a valid bin")
}

/// Returns the particles of one bin from one second of audio.
fn draw(point: SpectralPoint, drawing: &ScopeSpectralDrawing) -> Vec<ScopeParticle> {
    let mut particles = Vec::new();
    append_spectral_particles(&[point], 1.0, drawing, &mut particles);
    particles
}

/// Bins at the top of the level range sit on the edge of the half disc in the direction of their content.
/// The half disc of a square plot has a radius of a half and its origin at three quarters of the height.
#[test]
fn polar_level_shows_the_direction() {
    let drawing = ScopeSpectralDrawing::default();
    let diagonal = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
    for (coherence, balance, place) in [
        (1.0, 0.0, [0.5, 0.25]),
        (0.0, 1.0, [0.5 - diagonal, 0.75 - diagonal]),
        (0.0, -1.0, [0.5 + diagonal, 0.75 - diagonal]),
        (-1.0, 0.001, [0.0, 0.75]),
        (-1.0, -0.001, [1.0, 0.75]),
    ] {
        let particles = draw(bin(1000.0, 0.5, 10.0, coherence, balance), &drawing);
        assert_eq!(particles.len(), 1);
        assert_place(particles[0].position, place, 1.0e-3);
    }
}

/// A centered anti-phase bin draws half its weight at each end of the horizontal.
#[test]
fn polar_level_splits_centered_anti_phase_bins() {
    let drawing = ScopeSpectralDrawing {
        colors: ScopeColors::Phase,
        ..ScopeSpectralDrawing::default()
    };
    let particles = draw(bin(1000.0, 0.5, 10.0, -1.0, 0.0), &drawing);
    assert_eq!(particles.len(), 2);
    assert_place(particles[0].position, [0.0, 0.75], 1.0e-6);
    assert_place(particles[1].position, [1.0, 0.75], 1.0e-6);
    let half = phase_color(-1.0).map(|channel| channel * SCOPE_BIN_WEIGHT_PER_SECOND as f32 * 0.5);
    for particle in particles {
        assert_color(particle.color, half, 1.0e-6);
    }
}

/// The Position histogram places a bin at its position from left to right and at its level in the range.
/// Bins below the range draw nothing, and bins above it sit at the edge.
#[test]
fn levels_follow_the_range() {
    let level_range = LevelRange {
        minimum_decibels: -40.0,
        maximum_decibels: 0.0,
    };
    let drawing = ScopeSpectralDrawing {
        display: ScopeDisplay::PositionHistogram,
        level_range,
        ..ScopeSpectralDrawing::default()
    };
    for (position, power, height) in [(0.0, 1.0, 0.0), (1.0, 0.1, 0.25), (0.25, 0.01, 0.5), (0.5, 100.0, 0.0)] {
        assert_place(
            draw(bin(1000.0, position, power, 1.0, 0.0), &drawing)[0].position,
            [position, height],
            1.0e-6,
        );
    }
    assert_eq!(draw(bin(1000.0, 0.5, 0.99e-4, 1.0, 0.0), &drawing).len(), 0);
    let polar = ScopeSpectralDrawing {
        display: ScopeDisplay::PolarLevel,
        ..drawing
    };
    assert_place(
        draw(bin(1000.0, 0.5, 0.01, 1.0, 0.0), &polar)[0].position,
        [0.5, 0.5],
        1.0e-6,
    );
}

/// Each scheme colors a bin from its own property, weighted by the audio time of the frame.
#[test]
fn schemes_color_the_bins() {
    let point = bin(440.0, 0.5, 0.25, 0.3, 0.0);
    for (colors, expected) in [
        (ScopeColors::Level, level_color(0.5, [1.0; 3])),
        (ScopeColors::Frequency, frequency_color(440.0)),
        (ScopeColors::Phase, phase_color(0.3)),
    ] {
        let drawing = ScopeSpectralDrawing {
            colors,
            ..ScopeSpectralDrawing::default()
        };
        let mut particles = Vec::new();
        append_spectral_particles(&[point], 0.02, &drawing, &mut particles);
        let weight = (SCOPE_BIN_WEIGHT_PER_SECOND * 0.02) as f32;
        assert_color(particles[0].color, expected.map(|channel| channel * weight), 1.0e-6);
    }
}

/// The center frequency is the power-weighted mean on the logarithmic axis.
#[test]
fn the_center_frequency_counts_octaves_alike() {
    let center = |bins: &[SpectralPoint]| spectral_center_frequency(bins);
    assert_eq!(center(&[]), None);
    let equal = [bin(100.0, 0.5, 0.1, 1.0, 0.0), bin(10_000.0, 0.5, 0.1, 1.0, 0.0)];
    assert!((center(&equal).expect("a spectral center") - 1000.0).abs() < 0.01);
    let weighted = [bin(100.0, 0.5, 0.3, 1.0, 0.0), bin(1600.0, 0.5, 0.1, 1.0, 0.0)];
    assert!((center(&weighted).expect("a spectral center") - 200.0).abs() < 0.01);
}

proptest! {
    #![proptest_config(property_config(256))]

    /// Every particle is inside its viewport for any bin, range, and place of the display.
    #[test]
    fn particles_stay_in_their_viewport(
        viewport in viewports(),
        histogram in any::<bool>(),
        minimum in -60.0_f32..-24.0,
        span in 12.0_f32..72.0,
        position in 0.0_f32..=1.0,
        decibels in -90.0_f32..40.0,
        coherence in -1.0_f32..=1.0,
        balance in -1.0_f32..=1.0,
    ) {
        let drawing = ScopeSpectralDrawing {
            viewport,
            display: if histogram { ScopeDisplay::PositionHistogram } else { ScopeDisplay::PolarLevel },
            level_range: LevelRange { minimum_decibels: minimum, maximum_decibels: minimum + span },
            ..ScopeSpectralDrawing::default()
        };
        let point = bin(1000.0, position, 10.0_f32.powf(decibels * 0.1), coherence, balance);
        for particle in draw(point, &drawing) {
            prop_assert!(viewport.contains(particle.position));
        }
    }
}
