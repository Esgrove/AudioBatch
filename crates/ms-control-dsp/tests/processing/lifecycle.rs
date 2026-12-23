//! Layouts, preparation, reset, and the published parameters.

use ms_control_dsp::{Listen, PreparedProcessing, StripLayout, StripParameters, StripProcessor};

use crate::support::{GLIDE_SAMPLES, LAYOUTS, SAMPLE_RATE, assert_close, assert_identical, noise, render, settled};

/// Returns parameters that change a mono signal through every stage that acts on it, and no other.
fn mono_parameters() -> StripParameters {
    StripParameters {
        mid_decibels: -6.0,
        side_decibels: 9.0,
        width: 0.3,
        pan_percent: 70.0,
        output_decibels: 4.0,
        swap: true,
        invert_left: true,
        invert_right: true,
        ..StripParameters::default()
    }
}

/// Processing works before preparation, and creating the processor settles its neutral controls.
#[test]
fn an_unprepared_processor_processes() {
    let input = noise(20, 500);
    let mut processor = StripProcessor::default();
    assert_identical(&render(&mut processor, &input, 64), &input);
    processor.shared().set_parameters(&mono_parameters());
    assert!(
        render(&mut processor, &input, 64)
            .iter()
            .flatten()
            .all(|sample| sample.is_finite())
    );
}

/// Minimum-phase processing has neither latency nor a tail for any layout.
#[test]
fn preparation_reports_no_latency() {
    for layout in LAYOUTS {
        let prepared = StripProcessor::new()
            .prepare(SAMPLE_RATE, layout)
            .expect("prepared strip");
        assert_eq!(
            prepared,
            PreparedProcessing {
                latency_samples: 0,
                tail_samples: 0
            }
        );
    }
}

/// An unusable sample rate falls back to 48 kHz, so the glides take their length at that rate.
#[test]
fn an_invalid_sample_rate_falls_back() {
    let input = vec![[1.0, 1.0]; 2 * GLIDE_SAMPLES];
    let parameters = StripParameters {
        mid_decibels: -60.0,
        ..StripParameters::default()
    };
    let mut reference = settled(&StripParameters::default(), StripLayout::Stereo);
    reference.shared().set_parameters(&parameters);
    let expected = render(&mut reference, &input, 64);
    for sample_rate in [0.0, -44_100.0, f64::NAN, f64::INFINITY, 1.0e12] {
        let mut processor = StripProcessor::new();
        let _ = processor
            .prepare(sample_rate, StripLayout::Stereo)
            .expect("prepared strip");
        processor.shared().set_parameters(&parameters);
        assert_identical(&render(&mut processor, &input, 64), &expected);
    }
}

/// A glide takes 20 ms at every sample rate.
#[test]
fn glides_take_the_same_time_at_every_rate() {
    for (sample_rate, glide) in [(44_100.0, 882), (96_000.0, 1920), (192_000.0, 3840)] {
        let mut processor = StripProcessor::new();
        let _ = processor
            .prepare(sample_rate, StripLayout::Stereo)
            .expect("prepared strip");
        processor.shared().set_parameters(&StripParameters {
            mid_decibels: -60.0,
            ..StripParameters::default()
        });
        let output = render(&mut processor, &vec![[1.0, 1.0]; glide], 64);
        assert!(output[glide - 2][0] > 0.0);
        assert_identical(&output[glide - 1..], &[[0.0; 2]]);
    }
}

/// Mono to stereo is stereo processing of identical channels, whatever arrives in the second lane.
#[test]
fn mono_to_stereo_processes_identical_channels() {
    let input = noise(21, 1500);
    let doubled: Vec<_> = input.iter().map(|frame| [frame[0]; 2]).collect();
    let mut stereo = settled(&StripParameters::default(), StripLayout::Stereo);
    let mut mono = settled(&StripParameters::default(), StripLayout::MonoToStereo);
    stereo.shared().set_parameters(&mono_parameters());
    mono.shared().set_parameters(&mono_parameters());
    assert_identical(&render(&mut mono, &input, 100), &render(&mut stereo, &doubled, 100));
}

/// In a mono signal only the left polarity, the Mid gain, and the output gain act,
/// and Listen to Side is silent, because it has none.
#[test]
fn mono_uses_only_the_controls_that_apply() {
    let input = noise(22, 500);
    let gain = -(10.0_f64.powf(-6.0 / 20.0) * 10.0_f64.powf(4.0 / 20.0)) as f32;
    let expected: Vec<_> = input.iter().map(|frame| [frame[0] * gain; 2]).collect();
    let mut processor = settled(&mono_parameters(), StripLayout::Mono);
    assert_close(&render(&mut processor, &input, 64), &expected, 1.0e-6);
    let side = StripParameters {
        listen: Listen::Side,
        ..mono_parameters()
    };
    let mut processor = settled(&side, StripLayout::Mono);
    assert_identical(&render(&mut processor, &input, 64), &[[0.0; 2]; 500]);
}

/// Resetting ends every glide, and changing the layout keeps the parameters.
#[test]
fn reset_and_layout_changes_settle_the_controls() {
    let input = noise(23, 300);
    let expected = render(&mut settled(&mono_parameters(), StripLayout::Stereo), &input, 64);
    let mut processor = settled(&StripParameters::default(), StripLayout::Mono);
    processor.shared().set_parameters(&mono_parameters());
    let _ = render(&mut processor, &input, 64);
    processor.set_layout(StripLayout::Stereo);
    assert_identical(&render(&mut processor, &input, 64), &expected);
    processor.reset();
    assert_identical(&render(&mut processor, &input, 64), &expected);
}

/// The shared state orders the published crossovers for display as the processing does.
#[test]
fn applied_crossovers_are_ordered() {
    let shared = StripProcessor::new().shared();
    let publish = |crossovers| {
        shared.set_parameters(&StripParameters {
            crossovers,
            ..StripParameters::default()
        });
        shared.applied_crossovers()
    };
    assert_eq!(
        publish([200.0, 3000.0, 9000.0]).map(f32::to_bits),
        [200.0_f32, 3000.0, 9000.0].map(f32::to_bits)
    );
    let [low, middle, high] = publish([1000.0, 900.0, 800.0]);
    let ratio = 2.0_f32.cbrt();
    assert_eq!(low.to_bits(), 1000.0_f32.to_bits());
    assert!((middle / low - ratio).abs() < 1.0e-5);
    assert!((high / middle - ratio).abs() < 1.0e-5);
}

/// Published parameters read back clamped to their ranges, and a non-finite number keeps the previous one.
#[test]
fn published_parameters_are_finite_and_in_range() {
    let shared = StripProcessor::new().shared();
    shared.set_parameters(&StripParameters {
        mid_decibels: 100.0,
        side_decibels: f32::NAN,
        width: f32::INFINITY,
        pan_percent: -500.0,
        output_decibels: -90.0,
        ..StripParameters::default()
    });
    let expected = StripParameters {
        mid_decibels: 12.0,
        pan_percent: -100.0,
        output_decibels: -24.0,
        ..StripParameters::default()
    };
    assert_eq!(shared.parameters(), expected);
}

/// The shared state names the layout of the latest preparation or change, and which sides of it are mono.
#[test]
fn the_shared_state_names_the_layout() {
    let mut processor = StripProcessor::new();
    let shared = processor.shared();
    assert_eq!(shared.layout(), StripLayout::Stereo);
    for (layout, mono_input, mono_output) in [
        (StripLayout::Mono, true, true),
        (StripLayout::Stereo, false, false),
        (StripLayout::MonoToStereo, true, false),
    ] {
        processor.prepare(48_000.0, layout).expect("prepared strip");
        assert_eq!(shared.layout(), layout);
        assert_eq!(layout.has_mono_input(), mono_input);
        assert_eq!(layout.has_mono_output(), mono_output);
    }
    processor.set_layout(StripLayout::Mono);
    assert_eq!(shared.layout(), StripLayout::Mono);
}
