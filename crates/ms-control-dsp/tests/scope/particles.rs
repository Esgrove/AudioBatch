//! Particles of the sample displays: places, weights, the connected trace, and the limit.

use ms_control_dsp::scope::{
    MAX_SCOPE_PARTICLES, SCOPE_BAND_COUNT, SCOPE_PARTICLE_WEIGHT_PER_SECOND, ScopeColors, ScopeDisplay, ScopeDrawing,
    ScopeParticle, ScopeParticleBuilder, ScopeTrace, ScopeViewport, phase_color,
};
use proptest::prelude::*;

use crate::support::{SAMPLE_RATE, assert_color, assert_place, property_config, sine, total_weight, viewports};

/// Returns the particles of a signal in blocks of one size.
fn particles_of(
    signal: &[[f32; 2]],
    drawing: &ScopeDrawing,
    colors: ScopeColors,
    block_frames: usize,
) -> Vec<ScopeParticle> {
    let mut builder = ScopeParticleBuilder::new(SAMPLE_RATE, colors);
    let mut particles = Vec::new();
    for block in signal.chunks(block_frames) {
        builder.append(block, drawing, &mut particles);
    }
    particles
}

/// Returns the drawing of a display over a square plot with separate dots.
fn dots(display: ScopeDisplay) -> ScopeDrawing {
    ScopeDrawing {
        display,
        trace: ScopeTrace::Dots,
        ..ScopeDrawing::default()
    }
}

/// Mono, single channels, and inverted polarity draw at the edges of the display that belong to their direction,
/// and the gain scales the distance from the origin.
#[test]
fn full_scale_reaches_the_edge() {
    let diagonal = 0.25;
    for (sample, place) in [
        ([1.0, 1.0], [0.5, 0.0]),
        ([-1.0, -1.0], [0.5, 1.0]),
        ([1.0, 0.0], [0.5 - diagonal, 0.5 - diagonal]),
        ([-1.0, 1.0], [1.0, 0.5]),
    ] {
        let drawn = particles_of(&[sample], &dots(ScopeDisplay::Lissajous), ScopeColors::Level, 1);
        assert_place(drawn[0].position, place, 1.0e-6);
    }
    let louder = ScopeDrawing {
        gain: 2.0,
        ..dots(ScopeDisplay::Lissajous)
    };
    assert_place(
        particles_of(&[[0.25; 2]], &louder, ScopeColors::Level, 1)[0].position,
        [0.5, 0.25],
        1.0e-6,
    );
    assert_eq!(particles_of(&[[0.6; 2]], &louder, ScopeColors::Level, 1).len(), 0);
    // The half disc fills the width of a square plot, with its origin a quarter below the center.
    let polar = particles_of(&[[-1.0; 2]], &dots(ScopeDisplay::PolarSample), ScopeColors::Level, 1);
    assert_place(polar[0].position, [0.5, 0.25], 1.0e-6);
}

/// The connected trace fills the way between two samples evenly, and folds at the bottom of the half disc.
#[test]
fn the_connected_trace_fills_segments() {
    let signal = [[-0.5; 2], [0.5; 2]];
    let connected = ScopeDrawing::default();
    let line = particles_of(&signal, &connected, ScopeColors::Level, 2);
    assert_eq!(line.len(), 10);
    for (step, particle) in line[1..].iter().enumerate() {
        assert_place(particle.position, [0.5, 0.75 - 0.5 * (step + 1) as f32 / 9.0], 1.0e-6);
    }
    let polar = ScopeDrawing {
        display: ScopeDisplay::PolarSample,
        ..connected
    };
    let folded = particles_of(&signal, &polar, ScopeColors::Level, 2);
    assert_eq!(folded.len(), 10);
    assert!(folded.iter().all(|particle| particle.position[1] <= 0.75));
    // A short way needs no particles in between.
    assert_eq!(
        particles_of(&[[0.1; 2], [0.105; 2]], &connected, ScopeColors::Level, 2).len(),
        2
    );
}

/// One second of a color weighs the same at every sample rate, with every trace.
#[test]
fn weights_follow_the_audio_time() {
    for sample_rate in [44_100.0, 48_000.0, 96_000.0] {
        for trace in ScopeTrace::ALL {
            let drawing = ScopeDrawing {
                trace,
                ..ScopeDrawing::default()
            };
            let mut builder = ScopeParticleBuilder::new(sample_rate, ScopeColors::Phase);
            let mut particles = Vec::new();
            for block in sine(1000.0, [0.5; 2], sample_rate, sample_rate as usize).chunks(512) {
                builder.append(block, &drawing, &mut particles);
            }
            for (total, color) in total_weight(&particles).iter().zip(phase_color(1.0)) {
                let expected = SCOPE_PARTICLE_WEIGHT_PER_SECOND * f64::from(color);
                assert!((total / expected - 1.0).abs() < 0.01);
            }
        }
    }
}

/// A pane has the same weight for its area at every size, so the grid is as bright as a single display.
#[test]
fn weights_follow_the_area_of_the_display() {
    let signal = sine(1000.0, [0.5; 2], SAMPLE_RATE, 480);
    for display in [ScopeDisplay::Lissajous, ScopeDisplay::PolarSample] {
        let weight = |viewport| {
            let drawing = ScopeDrawing {
                viewport,
                ..dots(display)
            };
            total_weight(&particles_of(&signal, &drawing, ScopeColors::Phase, 480))[2]
        };
        let whole = weight(ScopeViewport::default());
        let quadrant = weight(ScopeViewport {
            width: 0.5,
            height: 0.5,
            ..ScopeViewport::default()
        });
        let larger = weight(ScopeViewport {
            plot_height: 2.0 * ScopeViewport::default().plot_height,
            ..ScopeViewport::default()
        });
        assert!((quadrant / whole - 0.25).abs() < 1.0e-3);
        assert!((larger / whole - 4.0).abs() < 1.0e-3);
    }
}

/// A block with more particles than the limit keeps its whole weight.
#[test]
fn the_limit_keeps_the_weight() {
    let signal = sine(997.0, [0.5, 0.25], SAMPLE_RATE, 50_000);
    for colors in ScopeColors::ALL {
        for trace in ScopeTrace::ALL {
            let drawing = ScopeDrawing {
                trace,
                ..ScopeDrawing::default()
            };
            let limited = particles_of(&signal, &drawing, colors, signal.len());
            assert!(limited.len() <= MAX_SCOPE_PARTICLES && limited.len() > MAX_SCOPE_PARTICLES / 4);
            let whole = total_weight(&particles_of(&signal, &drawing, colors, 500));
            for (limited, whole) in total_weight(&limited).iter().zip(whole) {
                assert!((limited / whole - 1.0).abs() < 0.01);
            }
        }
    }
}

/// Every sample draws its three bands in the frequency colors, whose weights add to white.
#[test]
fn frequency_colors_draw_every_band() {
    let signal = sine(1000.0, [0.5; 2], SAMPLE_RATE, 480);
    let particles = particles_of(&signal, &dots(ScopeDisplay::Lissajous), ScopeColors::Frequency, 480);
    assert_eq!(particles.len(), 480 * SCOPE_BAND_COUNT);
    let weight = (SCOPE_PARTICLE_WEIGHT_PER_SECOND / SAMPLE_RATE) as f32;
    let sum = total_weight(&particles[..SCOPE_BAND_COUNT]).map(|channel| channel as f32);
    assert_color(sum, [weight; 3], 1.0e-6);
}

/// Samples that are not finite draw nothing, and the trace starts again after them.
#[test]
fn invalid_samples_break_the_trace() {
    let signal = [
        [-0.5; 2],
        [f32::NAN, 0.5],
        [0.5; 2],
        [f32::INFINITY, 0.5],
        [-0.5, f32::NEG_INFINITY],
    ];
    for colors in ScopeColors::ALL {
        let particles = particles_of(&signal, &ScopeDrawing::default(), colors, 5);
        assert_eq!(particles.len(), 2 * colors.band_count());
        assert_eq!(particles_of(&[], &ScopeDrawing::default(), colors, 5).len(), 0);
    }
}

proptest! {
    #![proptest_config(property_config(100))]

    /// Every particle is finite and inside its viewport for any signal, gain, and place of the display.
    #[test]
    fn particles_stay_in_their_viewport(
        viewport in viewports(),
        polar in any::<bool>(),
        connected in any::<bool>(),
        colors in prop::sample::select(ScopeColors::ALL.to_vec()),
        gain in 0.1_f32..40.0,
        signal in prop::collection::vec(prop_oneof![
            4 => prop::array::uniform2(-2.0_f32..2.0),
            1 => any::<[f32; 2]>(),
        ], 1..80),
    ) {
        let drawing = ScopeDrawing {
            viewport,
            display: if polar { ScopeDisplay::PolarSample } else { ScopeDisplay::Lissajous },
            trace: if connected { ScopeTrace::Connected } else { ScopeTrace::Dots },
            gain,
            weight: 1.0,
        };
        let ScopeViewport { x, y, width, height, .. } = viewport;
        for particle in particles_of(&signal, &drawing, colors, 80) {
            let [across, down] = particle.position;
            prop_assert!((x..=x + width).contains(&across) && (y..=y + height).contains(&down));
            prop_assert!(particle.color.iter().all(|channel| channel.is_finite() && *channel >= 0.0));
        }
    }

    /// The particles do not depend on how the signal is split into blocks.
    #[test]
    fn block_splits_do_not_change_the_particles(
        block_frames in 1_usize..600,
        colors in prop::sample::select(ScopeColors::ALL.to_vec()),
    ) {
        let signal = sine(777.0, [0.6, -0.2], SAMPLE_RATE, 600);
        let drawing = ScopeDrawing::default();
        prop_assert_eq!(
            particles_of(&signal, &drawing, colors, block_frames),
            particles_of(&signal, &drawing, colors, 600)
        );
    }
}
