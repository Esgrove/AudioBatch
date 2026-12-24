//! Real processing-to-worker contracts using deterministic audio and a bounded completion deadline.

use std::time::{Duration, Instant};

use image_control_dsp::{AnalysisTap, AnalysisWorker, DisplayPreferences, FrequencyScale, Imager, PositionProfile};

#[test]
fn worker_applies_projection_discontinuities_and_compatible_live_stereo_curve_edits() {
    let mut imager = Imager::new();
    assert!(imager.prepare(48_000.0));
    let shared = imager.shared();
    shared.set_analysis_tap(AnalysisTap::Pre);
    let worker = AnalysisWorker::new(std::sync::Arc::clone(&shared)).expect("worker");
    for (mel_scale, midpoint, edge, difference, expected_position) in [
        (false, 12.0, 32.0, 12.0, 0.25),
        (true, 6.0, 18.0, 6.0, 0.25),
        (true, 6.0, 18.0, 18.0, 0.005),
        (false, 24.0, 60.0, 24.0, 0.25),
    ] {
        let previous = shared.display_preferences();
        let previous_generation = shared.analysis_generation();
        let preferences = DisplayPreferences {
            mel_scale,
            pan_midpoint_db: midpoint,
            pan_edge_db: edge,
            ..DisplayPreferences::default()
        };
        assert!(shared.set_display_preferences(preferences));
        let generation = shared.analysis_generation();
        let compatible = previous.analysis_compatible(preferences);
        assert_eq!(generation == previous_generation, compatible);
        let mut discarded = Vec::new();
        assert_eq!(worker.drain_batch(&mut discarded).generation, generation);
        if !compatible {
            assert!(discarded.is_empty(), "old generation cannot survive projection changes");
        }
        let quiet = 10.0_f32.powf(-difference / 20.0);
        imager.begin_block();
        for index in 0..4096 {
            let sine = (std::f32::consts::TAU * 750.0 * index as f32 / 48_000.0).sin() * 0.5;
            let _ = imager.process_frame([sine, sine * quiet]);
        }
        let scale = if mel_scale {
            FrequencyScale::Mel
        } else {
            FrequencyScale::Logarithmic
        };
        let expected_frequency = scale.normalized(750.0) as f32;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut particles = Vec::new();
        let mut observed = false;
        while !observed && Instant::now() < deadline {
            let update = worker.drain_batch(&mut particles);
            assert_eq!(update.generation, generation);
            observed = particles.iter().any(|particle| {
                (particle.position()[0] - expected_frequency).abs() < 0.0002
                    && (particle.position()[1] - expected_position).abs() < 0.0002
            });
            std::thread::yield_now();
        }
        assert!(
            observed,
            "worker projects the independent 750 Hz signal with the selected curve and axis"
        );
    }
}

#[test]
fn actual_audio_reaches_worker_projected_spatial_particles() {
    let mut imager = Imager::new();
    assert!(imager.prepare(48_000.0));
    let worker = AnalysisWorker::new(imager.shared()).expect("analysis worker");
    imager.begin_block();
    for index in 0..8192 {
        let sine = (std::f32::consts::TAU * 750.0 * index as f32 / 48_000.0).sin() * 0.5;
        let _ = imager.process_frame([sine, sine]);
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut particles = Vec::new();
    while particles.is_empty() && Instant::now() < deadline {
        worker.drain(&mut particles);
        std::thread::yield_now();
    }
    assert!(!particles.is_empty(), "analysis did not complete before its deadline");
    assert!(particles.iter().all(|particle| {
        let [frequency, position] = particle.position();
        (0.0..=1.0).contains(&frequency)
            && (position - 0.5).abs() < 0.001
            && particle.color().iter().all(|value| value.is_finite() && *value >= 0.0)
    }));
}

/// Processes a stereo tone whose channels have separate amplitudes.
fn process_tone(imager: &mut Imager, frames: usize, amplitudes: [f32; 2]) {
    imager.begin_block();
    for index in 0..frames {
        let sine = (std::f32::consts::TAU * 750.0 * index as f32 / 48_000.0).sin();
        let _ = imager.process_frame(amplitudes.map(|amplitude| sine * amplitude));
    }
}

/// Waits for a condition of the worker's position profile, waking the worker as an open editor does.
fn wait_for_profile(worker: &AnalysisWorker, condition: impl Fn(&PositionProfile) -> bool) -> PositionProfile {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        worker.wake();
        let profile = worker.position_profile();
        if condition(&profile) {
            return profile;
        }
        assert!(Instant::now() < deadline, "the profile missed its deadline");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Returns the bin with the most energy.
fn peak_bin(profile: &PositionProfile) -> Option<usize> {
    profile
        .levels()
        .iter()
        .enumerate()
        .max_by(|(_, first), (_, second)| first.total_cmp(second))
        .map(|(bin, _)| bin)
}

/// The profile peaks where the signal sits, and disappears at once when its stream changes or it is turned off.
#[test]
fn position_profile_follows_the_signal_and_its_stream() {
    let holds_energy = |profile: &PositionProfile| *profile != PositionProfile::EMPTY;
    for (amplitudes, expected) in [([0.5, 0.0], 0), ([0.5, 0.5], 64), ([0.0, 0.5], 127)] {
        let mut imager = Imager::new();
        assert!(imager.prepare(48_000.0));
        let shared = imager.shared();
        shared.set_analysis_tap(AnalysisTap::Pre);
        let worker = AnalysisWorker::new(std::sync::Arc::clone(&shared)).expect("worker");
        worker.set_position_profile_enabled(true);
        // The worker takes the request before it drains the audio of the same pass.
        process_tone(&mut imager, 8192, amplitudes);
        let profile = wait_for_profile(&worker, holds_energy);
        let peak = peak_bin(&profile).expect("bins");
        assert!(peak.abs_diff(expected) <= 1, "bin {peak} instead of {expected}");
        shared.set_analysis_tap(AnalysisTap::Post);
        assert_eq!(worker.position_profile(), PositionProfile::EMPTY);
        shared.set_analysis_tap(AnalysisTap::Pre);
        process_tone(&mut imager, 8192, amplitudes);
        let _ = wait_for_profile(&worker, holds_energy);
        worker.set_position_profile_enabled(false);
        assert_eq!(worker.position_profile(), PositionProfile::EMPTY);
    }
}

/// Once the host stops, the profile of a quiet tone fades with Persistence until it draws nothing.
#[test]
fn position_profile_fades_after_the_host_stops() {
    let mut imager = Imager::new();
    assert!(imager.prepare(48_000.0));
    let shared = imager.shared();
    shared.set_analysis_tap(AnalysisTap::Pre);
    assert!(shared.set_display_preferences(DisplayPreferences {
        persistence_seconds: 0.05,
        ..DisplayPreferences::default()
    }));
    let worker = AnalysisWorker::new(std::sync::Arc::clone(&shared)).expect("worker");
    worker.set_position_profile_enabled(true);
    process_tone(&mut imager, 8192, [0.001; 2]);
    let draws = |profile: &PositionProfile| profile.shares(36.0).into_iter().any(|share| share > 0.0);
    let _ = wait_for_profile(&worker, draws);
    let _ = wait_for_profile(&worker, |profile| !draws(profile));
}
