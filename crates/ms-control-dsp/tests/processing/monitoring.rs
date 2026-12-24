//! Output meters, the scope queue, and their independence from the audio.

use ms_control_dsp::{
    Listen, OutputMeters, PhaseMode, SharedState, StripLayout, StripOffsets, StripParameters, StripProcessor,
};
use plugin_shared_dsp::ANALYSIS_QUEUE_CAPACITY;

use crate::support::{GLIDE_SAMPLES, LAYOUTS, SAMPLE_RATE, assert_identical, noise, render, settled};

/// Returns every queued frame of the current stream.
fn read_scope(shared: &SharedState) -> Vec<[f32; 2]> {
    let mut frames = Vec::new();
    let _ = shared.read_scope_frames(shared.scope_stream(), usize::MAX, &mut frames);
    frames
}

/// Renders a signal through a neutral strip with its meters on, and reads them after the next block began.
fn meter(layout: StripLayout, input: &[[f32; 2]]) -> OutputMeters {
    let mut processor = settled(&StripParameters::default(), layout);
    let shared = processor.shared();
    shared.set_metering_enabled(true);
    let _ = render(&mut processor, input, 128);
    processor.begin_block(&StripOffsets::default());
    shared.take_output_meters()
}

/// Returns stereo sines at 1 kHz with a phase difference in turns.
fn shifted_sines(turns: f64, frames: usize) -> Vec<[f32; 2]> {
    let sine = |phase: f64| (0.5 * (std::f64::consts::TAU * phase).sin()) as f32;
    (0..frames)
        .map(|frame| {
            let phase = frame as f64 * 1000.0 / SAMPLE_RATE;
            [sine(phase), sine(phase + turns)]
        })
        .collect()
}

/// Correlation, width, and the peaks of Mid and Side follow from the phase difference of two equal sines.
#[test]
fn meters_measure_the_output() {
    for (turns, correlation, mid, side) in [(0.0, 1.0, 0.5, 0.0), (0.5, -1.0, 0.0, 0.5)] {
        let meters = meter(StripLayout::Stereo, &shifted_sines(turns, 48_000));
        assert!((meters.correlation.expect("a correlation reading") - correlation).abs() < 1.0e-4);
        assert!((meters.mid_peak - mid).abs() < 1.0e-6);
        assert!((meters.side_peak - side).abs() < 1.0e-6);
    }
    let meters = meter(StripLayout::Stereo, &shifted_sines(0.25, 48_000));
    assert!(meters.correlation.expect("a correlation reading").abs() < 0.01);
    assert!((meters.width.expect("a width reading") - 1.0).abs() < 0.01);
    // Both Mid and Side of sines a quarter turn apart peak at the level of one of them over the square root of two.
    assert!((meters.mid_peak - 0.5 / 2.0_f32.sqrt()).abs() < 0.005);
    assert!((meters.side_peak - 0.5 / 2.0_f32.sqrt()).abs() < 0.005);
}

/// A mono output has a Mid peak and nothing else, and silence has no readings.
#[test]
fn mono_and_silence_have_no_stereo_readings() {
    let mono = meter(StripLayout::Mono, &shifted_sines(0.5, 4800));
    assert!((mono.mid_peak - 0.5).abs() < 1.0e-6);
    assert_eq!(
        mono,
        OutputMeters {
            mid_peak: mono.mid_peak,
            side_peak: 0.0,
            correlation: None,
            width: None
        }
    );
    let silent = OutputMeters {
        mid_peak: 0.0,
        side_peak: 0.0,
        correlation: None,
        width: None,
    };
    assert_eq!(meter(StripLayout::Stereo, &vec![[0.0; 2]; 4800]), silent);
}

/// Reading the meters starts a new peak interval. Switching them off clears them,
/// and a new measurement or invalidated monitoring starts without the history of the previous one.
#[test]
fn meters_restart_without_history() {
    let silent = OutputMeters {
        mid_peak: 0.0,
        side_peak: 0.0,
        correlation: None,
        width: None,
    };
    let loud = shifted_sines(0.1, 4800);
    let mut processor = settled(&StripParameters::default(), StripLayout::Stereo);
    let shared = processor.shared();
    let _ = render(&mut processor, &loud, 100);
    assert_eq!(shared.take_output_meters(), silent);
    shared.set_metering_enabled(true);
    let _ = render(&mut processor, &loud, 100);
    let first = shared.take_output_meters();
    assert!(first.mid_peak > 0.4 && first.correlation.is_some());
    let second = shared.take_output_meters();
    assert_eq!(
        second,
        OutputMeters {
            mid_peak: 0.0,
            side_peak: 0.0,
            ..first
        }
    );
    shared.set_metering_enabled(false);
    assert_eq!(shared.take_output_meters(), silent);
    let _ = render(&mut processor, &loud, 100);
    assert_eq!(shared.take_output_meters(), silent);
    shared.set_metering_enabled(true);
    let _ = render(&mut processor, &[[0.0; 2]; 300], 100);
    assert_eq!(shared.take_output_meters(), silent);
    let _ = render(&mut processor, &loud, 100);
    shared.invalidate_monitoring();
    let _ = render(&mut processor, &[[0.0; 2]; 300], 100);
    assert_eq!(shared.take_output_meters(), silent);
}

/// The scope receives the final output bit for bit, through the fades of a phase change and with Mono on.
#[test]
fn the_scope_receives_the_final_output() {
    let input = noise(80, 6000);
    let parameters = StripParameters {
        width: 1.5,
        ..StripParameters::default()
    };
    for layout in LAYOUTS {
        let mut processor = settled(&parameters, layout);
        let shared = processor.shared();
        assert!(!shared.scope_stream().is_capturing());
        shared.set_scope_enabled(true);
        assert!(shared.scope_stream().is_capturing());
        shared.set_parameters(&StripParameters {
            phase_mode: PhaseMode::Linear,
            mono: true,
            ..parameters
        });
        let output = render(&mut processor, &input, 100);
        let expected = if layout == StripLayout::Mono {
            &[][..]
        } else {
            &output[..]
        };
        assert_identical(&read_scope(&shared), expected);
    }
}

/// Listen Side plays Side on both channels, and the scope turns it back to opposite channels, where Side lies.
/// Both glide together, also through Mono. Bypass plays the input, which the scope leaves as it is.
#[test]
fn side_solo_keeps_the_direction_of_side_in_the_scope() {
    let input = noise(83, 6000);
    for phase_mode in [PhaseMode::Minimum, PhaseMode::Linear] {
        let mut parameters = StripParameters {
            phase_mode,
            width: 1.5,
            ..StripParameters::default()
        };
        let mut processor = settled(&parameters, StripLayout::Stereo);
        let shared = processor.shared();
        shared.set_scope_enabled(true);
        let mut check = |parameters: &StripParameters, [first, last]: [f32; 2]| {
            shared.set_parameters(parameters);
            let output = render(&mut processor, &input, 100);
            let scope = read_scope(&shared);
            assert_eq!(scope.len(), output.len());
            for (index, (shown, played)) in scope.iter().zip(&output).enumerate() {
                let progress = ((index + 1) as f32 / GLIDE_SAMPLES as f32).min(1.0);
                let share = (last - first).mul_add(progress, first);
                assert_eq!(shown[0].to_bits(), played[0].to_bits(), "{index}");
                assert!(
                    played[1].mul_add(-2.0f32.mul_add(-share, 1.0), shown[1]).abs() < 1.0e-4,
                    "{index}"
                );
            }
        };
        parameters.listen = Listen::Side;
        check(&parameters, [0.0, 1.0]);
        parameters.mono = true;
        check(&parameters, [1.0, 1.0]);
        parameters.bypass = true;
        check(&parameters, [1.0, 0.0]);
    }
}

/// A closed scope receives nothing, and a scope that opens starts with the next block and without older frames.
#[test]
fn a_reopened_scope_starts_with_the_next_block() {
    let input = noise(81, 100);
    let mut processor = settled(&StripParameters::default(), StripLayout::Stereo);
    let shared = processor.shared();
    let _ = render(&mut processor, &input, 100);
    assert_eq!(read_scope(&shared).len(), 0);
    shared.set_scope_enabled(true);
    let _ = render(&mut processor, &input, 100);
    let earlier = shared.scope_stream();
    shared.set_scope_enabled(false);
    shared.set_scope_enabled(true);
    assert_ne!(shared.scope_stream(), earlier);
    // This frame still belongs to the block that began before the scope opened again.
    let _ = processor.process_frame([0.5; 2]);
    let _ = render(&mut processor, &input[..10], 10);
    let mut frames = Vec::new();
    assert_eq!(shared.read_scope_frames(shared.scope_stream(), 50, &mut frames), 50);
    assert_eq!(frames.len(), 0);
    assert_identical(&read_scope(&shared), &input[..10]);
}

/// A full queue drops the newest frames without changing the audio, and accepts frames again once it is read.
#[test]
fn a_full_queue_drops_frames() {
    let input = noise(82, ANALYSIS_QUEUE_CAPACITY + 5000);
    let mut processor = settled(&StripParameters::default(), StripLayout::Stereo);
    let shared = processor.shared();
    shared.set_scope_enabled(true);
    assert_identical(&render(&mut processor, &input, 512), &input);
    assert_identical(&read_scope(&shared), &input[..ANALYSIS_QUEUE_CAPACITY]);
    let _ = render(&mut processor, &input[..700], 512);
    assert_identical(&read_scope(&shared), &input[..700]);
}

/// The stream carries the prepared sample rate, and a changed rate or invalidated monitoring starts another one.
#[test]
fn a_new_rate_starts_a_new_stream() {
    let mut processor = StripProcessor::new();
    let shared = processor.shared();
    shared.set_scope_enabled(true);
    let mut streams = vec![shared.scope_stream()];
    for sample_rate in [44_100.0_f32, 96_000.0] {
        let _ = processor
            .prepare(f64::from(sample_rate), StripLayout::Stereo)
            .expect("prepared strip");
        streams.push(shared.scope_stream());
        assert!(shared.scope_stream().is_capturing());
        assert_eq!(shared.scope_stream().sample_rate().to_bits(), sample_rate.to_bits());
        let _ = processor
            .prepare(f64::from(sample_rate), StripLayout::Stereo)
            .expect("prepared strip");
        assert_eq!(Some(&shared.scope_stream()), streams.last());
    }
    shared.invalidate_monitoring();
    streams.push(shared.scope_stream());
    for (index, stream) in streams.iter().enumerate() {
        assert!(!streams[..index].contains(stream));
    }
}

/// The output is the same bit for bit with the meters and the scope on, off, and switched during playback.
#[test]
fn monitoring_never_changes_the_output() {
    let input = noise(83, 4 * GLIDE_SAMPLES);
    let mut parameters = StripParameters {
        width: 0.6,
        recover_percent: 80.0,
        ..StripParameters::default()
    };
    parameters.bands[1].side_decibels = 4.0;
    let expected = render(&mut settled(&parameters, StripLayout::Stereo), &input, 100);
    let mut processor = settled(&parameters, StripLayout::Stereo);
    let shared = processor.shared();
    let mut output = Vec::new();
    for (index, block) in input.chunks(100).enumerate() {
        shared.set_metering_enabled(index % 3 != 0);
        shared.set_scope_enabled(index % 4 < 2);
        output.extend(render(&mut processor, block, 100));
    }
    assert_identical(&output, &expected);
}
