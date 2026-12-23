//! The whole analysis on the queue of the real processor.

use std::sync::Arc;

use ms_control_dsp::scope::{
    HistogramBin, ScopeAnalysis, ScopeColors, ScopeDisplay, ScopeGainChoice, ScopePane, ScopeParticle, ScopeSettings,
    ScopeViewport,
};
use ms_control_dsp::{StripLayout, StripOffsets, StripProcessor};

use crate::support::{SAMPLE_RATE, sine, total_weight};

/// Returns a processor with an open scope queue at a sample rate.
fn playing(sample_rate: f64) -> StripProcessor {
    let mut processor = StripProcessor::new();
    let prepared = processor.prepare(sample_rate, StripLayout::Stereo);
    assert!(prepared.is_ok());
    processor.shared().set_scope_enabled(true);
    processor
}

/// Plays one block of a signal.
fn play(processor: &mut StripProcessor, signal: &[[f32; 2]]) {
    processor.begin_block(&StripOffsets::default());
    for &frame in signal {
        let _ = processor.process_frame(frame);
    }
}

/// Returns settings that show displays side by side in columns of one plot.
fn columns(displays: &[ScopeDisplay], colors: ScopeColors) -> ScopeSettings {
    let width = 1.0 / displays.len() as f32;
    ScopeSettings {
        panes: displays
            .iter()
            .enumerate()
            .map(|(index, &display)| ScopePane {
                display,
                viewport: ScopeViewport {
                    x: index as f32 * width,
                    width,
                    ..ScopeViewport::default()
                },
            })
            .collect(),
        colors,
        ..ScopeSettings::default()
    }
}

/// Returns how many particles lie in each of four columns.
fn particles_per_column(particles: &[ScopeParticle]) -> [usize; 4] {
    let mut counts = [0; 4];
    for (column, count) in counts.iter_mut().enumerate() {
        let left = column as f32 * 0.25;
        // Particles on a shared edge count for neither of its columns.
        *count = particles
            .iter()
            .filter(|particle| particle.position[0] > left && particle.position[0] < left + 0.25)
            .count();
    }
    counts
}

/// Returns the highest power of the position histogram, which exists once audio was read.
fn histogram_peak(analysis: &ScopeAnalysis) -> f32 {
    let histogram = analysis.histogram().expect("a running histogram");
    histogram.bins().iter().map(|bin| bin.power).fold(0.0, f32::max)
}

/// One update runs every pane, each in its own part of the plot, and none draws outside all of them.
/// The histogram is a line, so its part has no particles.
#[test]
fn every_pane_draws_in_its_place() {
    let displays = [
        ScopeDisplay::Lissajous,
        ScopeDisplay::PolarSample,
        ScopeDisplay::PolarLevel,
        ScopeDisplay::PositionHistogram,
    ];
    let mut processor = playing(SAMPLE_RATE);
    let mut analysis = ScopeAnalysis::new(processor.shared(), columns(&displays, ScopeColors::Level));
    play(&mut processor, &sine(1000.0, [0.5, 0.3], SAMPLE_RATE, 9600));
    let counts = particles_per_column(analysis.update(0.0));
    assert!(counts[..3].iter().all(|count| *count > 0));
    assert_eq!(counts[3], 0);
    assert_eq!(analysis.update(0.0).len(), 0);
}

/// Audio in one channel draws on its own side of every display.
#[test]
fn channels_keep_their_side() {
    for display in ScopeDisplay::ALL {
        for (amplitudes, side) in [([0.5, 0.0], -1.0), ([0.0, 0.5], 1.0)] {
            let mut processor = playing(SAMPLE_RATE);
            let mut analysis = ScopeAnalysis::new(processor.shared(), columns(&[display], ScopeColors::Level));
            play(&mut processor, &sine(1000.0, amplitudes, SAMPLE_RATE, 9600));
            // Lissajous draws the negative half of a sine opposite to the positive one, on the same diagonal.
            let drawn_side = |particle: &ScopeParticle| match display {
                ScopeDisplay::Lissajous => (particle.position[0] - 0.5) * (0.5 - particle.position[1]),
                _ => particle.position[0] - 0.5,
            };
            assert!(
                analysis
                    .update(0.0)
                    .iter()
                    .all(|particle| drawn_side(particle) * side >= -1.0e-6)
            );
        }
    }
}

/// A longer persistence lowers the weight of each particle, but not by as much as it collects more of them.
#[test]
fn a_long_persistence_draws_lighter_particles() {
    for display in [ScopeDisplay::Lissajous, ScopeDisplay::PolarLevel] {
        let weight = |persistence_seconds| {
            let mut processor = playing(SAMPLE_RATE);
            let settings = ScopeSettings {
                persistence_seconds,
                ..columns(&[display], ScopeColors::Phase)
            };
            let mut analysis = ScopeAnalysis::new(processor.shared(), settings);
            play(&mut processor, &sine(1000.0, [0.5; 2], SAMPLE_RATE, 9600));
            total_weight(analysis.update(0.0))[2]
        };
        let normal = weight(0.3);
        assert!((weight(1.2) / normal - 0.5).abs() < 1.0e-3);
        assert!((weight(0.075) / normal - 2.0).abs() < 1.0e-3);
    }
}

/// Each display alone gives its particles, and the histogram and the history follow the audio only when shown.
#[test]
fn only_the_shown_displays_run() {
    for display in ScopeDisplay::ALL {
        for colors in ScopeColors::ALL {
            let mut processor = playing(SAMPLE_RATE);
            let mut analysis = ScopeAnalysis::new(processor.shared(), columns(&[display], colors));
            assert!(analysis.history().is_none());
            play(&mut processor, &sine(1000.0, [0.5, 0.3], SAMPLE_RATE, 9600));
            let shows_history = display == ScopeDisplay::MidSideHistory;
            assert_eq!(analysis.update(0.0).is_empty(), !display.draws_particles());
            assert_eq!(
                histogram_peak(&analysis) > 0.0,
                display == ScopeDisplay::PositionHistogram
            );
            let history = analysis.history().expect("a running history");
            assert_eq!(history.buckets().len(), if shows_history { 4 } else { 0 });
            let centered = history
                .buckets()
                .any(|bucket| bucket.readings.center_frequency.is_some());
            assert_eq!(centered, shows_history && colors == ScopeColors::Frequency);
            for frequency in history
                .buckets()
                .skip(1)
                .filter_map(|bucket| bucket.readings.center_frequency)
            {
                assert!((frequency / 1000.0 - 1.0).abs() < 0.02);
            }
        }
    }
}

/// The histogram keeps its level between two host blocks, and fades with the display when the host stops.
/// It starts empty when it is shown again.
#[test]
fn the_histogram_fades_without_audio() {
    let mut processor = playing(SAMPLE_RATE);
    let settings = columns(&[ScopeDisplay::PositionHistogram], ScopeColors::Level);
    let mut analysis = ScopeAnalysis::new(processor.shared(), settings.clone());
    play(&mut processor, &sine(1000.0, [0.5; 2], SAMPLE_RATE, 9600));
    let _ = analysis.update(0.02);
    let level = histogram_peak(&analysis);
    let _ = analysis.update(0.2);
    assert_eq!(histogram_peak(&analysis), level);
    // The host now counts as stopped, and a persistence of 0.3 seconds passes.
    let _ = analysis.update(0.3);
    assert!((histogram_peak(&analysis) / level - (-1.0_f32).exp()).abs() < 1.0e-4);
    analysis.set_settings(columns(&[ScopeDisplay::Lissajous], ScopeColors::Level));
    analysis.set_settings(settings);
    let bins = analysis.histogram().expect("a running histogram").bins();
    assert!(bins.iter().all(|bin| *bin == HistogramBin::default()));
}

/// The picture does not depend on how often the scope reads the queue within the blocks that it reads.
#[test]
fn refreshes_do_not_change_the_picture() {
    let signal = sine(997.0, [0.5, 0.3], SAMPLE_RATE, 10_240);
    let displays = [
        ScopeDisplay::Lissajous,
        ScopeDisplay::PolarLevel,
        ScopeDisplay::MidSideHistory,
    ];
    let settings = columns(&displays, ScopeColors::Frequency);
    let mut whole = playing(SAMPLE_RATE);
    let mut whole_analysis = ScopeAnalysis::new(whole.shared(), settings.clone());
    play(&mut whole, &signal);
    let expected = whole_analysis.update(0.0).to_vec();
    let mut parts = playing(SAMPLE_RATE);
    let mut parts_analysis = ScopeAnalysis::new(parts.shared(), settings);
    let mut particles = Vec::new();
    for block in signal.chunks(1024) {
        play(&mut parts, block);
        particles.extend_from_slice(parts_analysis.update(0.0));
    }
    assert_eq!(particles, expected);
    let [whole, parts] = [&whole_analysis, &parts_analysis].map(|analysis| {
        analysis
            .history()
            .map(|history| history.buckets().copied().collect::<Vec<_>>())
    });
    assert_eq!(whole, parts);
}

/// Pausing keeps the history, and opening the scope again or a new sample rate restarts everything.
#[test]
fn a_new_stream_restarts_the_analysis() {
    let mut processor = playing(SAMPLE_RATE);
    let shared = processor.shared();
    let settings = columns(
        &[ScopeDisplay::MidSideHistory, ScopeDisplay::Lissajous],
        ScopeColors::Level,
    );
    let mut analysis = ScopeAnalysis::new(Arc::clone(&shared), settings);
    let signal = sine(1000.0, [0.5; 2], SAMPLE_RATE, 9600);
    play(&mut processor, &signal);
    let _ = analysis.update(0.0);
    let buckets = |analysis: &ScopeAnalysis| analysis.history().map(|history| history.buckets().len());
    assert_eq!(buckets(&analysis), Some(4));
    shared.set_scope_enabled(false);
    play(&mut processor, &signal);
    assert_eq!(analysis.update(0.0).len(), 0);
    assert_eq!(buckets(&analysis), Some(4));
    shared.set_scope_enabled(true);
    let _ = analysis.update(0.0);
    assert_eq!(buckets(&analysis), Some(0));
    play(&mut processor, &signal);
    let _ = analysis.update(0.0);
    assert_eq!(buckets(&analysis), Some(4));
    assert!(processor.prepare(96_000.0, StripLayout::Stereo).is_ok());
    play(&mut processor, &signal);
    let _ = analysis.update(0.0);
    // The same number of frames lasts half as long at twice the sample rate.
    assert_eq!(buckets(&analysis), Some(2));
    assert_eq!(
        analysis.stream().map(|stream| stream.sample_rate().to_bits()),
        Some(96_000.0_f32.to_bits())
    );
}

/// A changed size, trace, or gain keeps the history, and a history that comes back starts empty.
#[test]
fn settings_restart_only_what_they_change() {
    let mut processor = playing(SAMPLE_RATE);
    let settings = columns(
        &[ScopeDisplay::MidSideHistory, ScopeDisplay::Lissajous],
        ScopeColors::Level,
    );
    let mut analysis = ScopeAnalysis::new(processor.shared(), settings.clone());
    play(&mut processor, &sine(1000.0, [0.5; 2], SAMPLE_RATE, 9600));
    let _ = analysis.update(0.0);
    let mut resized = settings.clone();
    resized.gain = ScopeGainChoice::Decibels24;
    resized.panes[1].viewport.height = 0.5;
    analysis.set_settings(resized.clone());
    assert_eq!(analysis.settings(), &resized);
    assert_eq!(analysis.history().expect("a running history").buckets().len(), 4);
    analysis.set_settings(columns(&[ScopeDisplay::Lissajous], ScopeColors::Level));
    analysis.set_settings(settings);
    assert_eq!(analysis.history().expect("a running history").buckets().len(), 0);
}

/// Before a preparation there is no time to measure, and a rate beyond the spectral analysis only disables that.
#[test]
fn unusual_rates_are_safe() {
    let displays = [ScopeDisplay::Lissajous, ScopeDisplay::PolarLevel];
    let signal = sine(1000.0, [0.5; 2], SAMPLE_RATE, 9600);
    let mut processor = StripProcessor::new();
    processor.shared().set_scope_enabled(true);
    let mut analysis = ScopeAnalysis::new(processor.shared(), columns(&displays, ScopeColors::Level));
    play(&mut processor, &signal);
    assert_eq!(analysis.update(0.0).len(), 0);
    assert!(processor.prepare(1_536_000.0, StripLayout::Stereo).is_ok());
    play(&mut processor, &signal);
    let drawn = analysis.update(0.0);
    assert!(!drawn.is_empty() && drawn.iter().all(|particle| particle.position[0] < 0.5));
}
