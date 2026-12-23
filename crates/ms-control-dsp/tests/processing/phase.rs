//! Changes of the phase mode and the slope, and processing without the linear-phase bank.

use std::time::{Duration, Instant};

use ms_control_dsp::{CrossoverSlope, PhaseMode, StripLayout, StripParameters, StripProcessor};
use proptest::prelude::*;

use crate::reference::{SLOPE_48, split};
use crate::support::{
    LAYOUTS, SAMPLE_RATE, assert_close, assert_identical, largest_step, noise, peak, process_block, property_config,
    render, settled, shared_offsets, sines,
};

/// Frames of each half of a change at the test sample rate, first the fade-out and then the fade-in.
const FADE_FRAMES: usize = 480;

/// Returns parameters whose trimmed bands make the mode and the slope audible.
fn trimmed(phase_mode: PhaseMode, slope: CrossoverSlope) -> StripParameters {
    let mut parameters = StripParameters {
        crossovers: [300.0, 4000.0, 12_000.0],
        band_count: 3,
        phase_mode,
        slope,
        ..StripParameters::default()
    };
    parameters.bands[0].mid_decibels = -6.0;
    parameters.bands[1].mid_decibels = 4.0;
    parameters.bands[2].side_decibels = -60.0;
    parameters
}

/// Fades the start of a signal in as the processor does after a switch.
fn faded_in(signal: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let step = 1.0 / FADE_FRAMES as f32;
    let gains = (1..=FADE_FRAMES)
        .map(|position| position as f32 * step)
        .chain(std::iter::repeat(1.0));
    signal
        .iter()
        .zip(gains)
        .map(|(frame, gain)| frame.map(|sample| sample * gain))
        .collect()
}

/// The steeper slope weights the textbook bands of eighth-order crossovers.
#[test]
fn the_steeper_slope_weights_the_textbook_bands() {
    let input: Vec<_> = noise(70, 3000).iter().map(|frame| [frame[0]; 2]).collect();
    let signal: Vec<_> = input.iter().map(|frame| f64::from(frame[0])).collect();
    let mut expected = vec![0.0; input.len()];
    for (band, gain) in split(&signal, &[300.0, 4000.0], SLOPE_48)
        .iter()
        .zip([-6.0_f64, 4.0, 0.0])
    {
        for (sum, sample) in expected.iter_mut().zip(band) {
            *sum += 10.0_f64.powf(gain / 20.0) * sample;
        }
    }
    let expected: Vec<_> = expected.into_iter().map(|sample| [sample as f32; 2]).collect();
    let parameters = trimmed(PhaseMode::Minimum, CrossoverSlope::Decibels48);
    let output = render(&mut settled(&parameters, StripLayout::Stereo), &input, 100);
    assert_close(&output, &expected, 1.0e-5);
}

/// A change of the mode or the slope fades the output out, starts the new path without history while it is silent,
/// and fades its input in. The output then equals that of a new strip with the same input, and never steps.
#[test]
fn changes_fade_through_silence() {
    let gentle = trimmed(PhaseMode::Minimum, CrossoverSlope::Decibels24);
    let steep = trimmed(PhaseMode::Minimum, CrossoverSlope::Decibels48);
    let linear = trimmed(PhaseMode::Linear, CrossoverSlope::Decibels24);
    let input = sines(300.0, 450.0, 14_000);
    let start = 6000;
    let switched = start + FADE_FRAMES;
    for (first, second) in [(gentle, steep), (steep, gentle), (gentle, linear), (linear, steep)] {
        for layout in LAYOUTS {
            let mut processor = settled(&first, layout);
            let mut output = render(&mut processor, &input[..start], 100);
            processor.shared().set_parameters(&second);
            output.extend(render(&mut processor, &input[start..], 100));
            assert!(peak(&output[switched - 1..switched]) < 1.0e-6);
            assert!(largest_step(&output[start - 500..]) < 2.0 * largest_step(&input));
            let expected = render(&mut settled(&second, layout), &faded_in(&input[switched..]), 100);
            assert_identical(&output[switched..], &expected);
        }
    }
}

/// A slope change without a sound of its own starts no fade in linear-phase mode, and acts at the next change of mode.
#[test]
fn the_slope_waits_in_linear_phase_mode() {
    let input = noise(71, 6000);
    let linear = trimmed(PhaseMode::Linear, CrossoverSlope::Decibels24);
    let expected = render(&mut settled(&linear, StripLayout::Stereo), &input, 100);
    let mut processor = settled(&linear, StripLayout::Stereo);
    processor
        .shared()
        .set_parameters(&trimmed(PhaseMode::Linear, CrossoverSlope::Decibels48));
    assert_identical(&render(&mut processor, &input, 100), &expected);
    let steep = trimmed(PhaseMode::Minimum, CrossoverSlope::Decibels48);
    processor.shared().set_parameters(&steep);
    let output = render(&mut processor, &input, 100);
    let expected = render(
        &mut settled(&steep, StripLayout::Stereo),
        &faded_in(&input[FADE_FRAMES..]),
        100,
    );
    assert_identical(&output[FADE_FRAMES..], &expected);
}

/// Resetting completes a change at once without fades.
#[test]
fn reset_completes_a_change() {
    let input = noise(72, 6000);
    let linear = trimmed(PhaseMode::Linear, CrossoverSlope::Decibels24);
    let mut processor = settled(
        &trimmed(PhaseMode::Minimum, CrossoverSlope::Decibels48),
        StripLayout::Stereo,
    );
    let _ = render(&mut processor, &input, 100);
    processor.shared().set_parameters(&linear);
    processor.reset();
    let expected = render(&mut settled(&linear, StripLayout::Stereo), &input, 100);
    assert_identical(&render(&mut processor, &input, 100), &expected);
}

/// Linear-phase processing is silent before preparation and after release, and the zero-latency mode keeps working.
#[test]
fn linear_phase_needs_preparation() {
    let input = noise(73, 1000);
    let linear = trimmed(PhaseMode::Linear, CrossoverSlope::Decibels24);
    let mut unprepared = StripProcessor::new();
    unprepared.shared().set_parameters(&linear);
    unprepared.reset();
    let mut released = settled(&linear, StripLayout::Stereo);
    released.release();
    let check = |mut processor: StripProcessor| {
        assert_eq!(peak(&render(&mut processor, &input, 100)), 0.0);
        processor.shared().set_parameters(&StripParameters::default());
        processor.reset();
        assert_identical(&render(&mut processor, &input, 100), &input);
        assert!(processor.prepare(SAMPLE_RATE, StripLayout::Stereo).is_ok());
    };
    check(unprepared);
    check(released);
}

/// While the zero-latency mode plays, the bank follows the crossovers in the background,
/// so a change to linear phase starts with the kernels of the newest request.
#[test]
fn the_idle_bank_follows_the_crossovers() {
    let input = noise(74, 7000);
    let moved = |lowest, phase_mode| StripParameters {
        crossovers: [lowest, 6000.0, 12_000.0],
        ..trimmed(phase_mode, CrossoverSlope::Decibels24)
    };
    let expected = render(
        &mut settled(&moved(450.0, PhaseMode::Linear), StripLayout::Stereo),
        &faded_in(&input[FADE_FRAMES..]),
        100,
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let mut processor = settled(&moved(100.0, PhaseMode::Minimum), StripLayout::Stereo);
        for lowest in [200.0, 450.0] {
            processor.shared().set_parameters(&moved(lowest, PhaseMode::Minimum));
            for _ in 0..20 {
                let _ = render(&mut processor, &input[..100], 100);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        processor.shared().set_parameters(&moved(450.0, PhaseMode::Linear));
        let output = render(&mut processor, &input, 100);
        if output[FADE_FRAMES..] == expected[..] {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the idle bank never reached the newest crossovers"
        );
    }
}

proptest! {
    #![proptest_config(property_config(12))]

    /// A change at any sample gives the same output for any host block split, also with another one during its fades.
    #[test]
    fn block_splits_do_not_change_the_fades(
        change in 0_usize..1000,
        distance in 0_usize..1200,
        block_frames in 1_usize..700,
        modes in prop::array::uniform3(any::<(bool, bool)>()),
    ) {
        let [first, second, third] = modes.map(|(linear, steep)| {
            trimmed(
                if linear { PhaseMode::Linear } else { PhaseMode::Minimum },
                if steep { CrossoverSlope::Decibels48 } else { CrossoverSlope::Decibels24 },
            )
        });
        let input = noise(75, 4000);
        let later = change + distance;
        let mut whole = settled(&first, StripLayout::Stereo);
        whole.shared().set_parameters(&second);
        let mut expected = process_block(&mut whole, &shared_offsets(change as u32), &input[..later]);
        whole.shared().set_parameters(&third);
        expected.extend(process_block(&mut whole, &shared_offsets(0), &input[later..]));
        let mut parts = settled(&first, StripLayout::Stereo);
        let mut output = render(&mut parts, &input[..change], block_frames);
        parts.shared().set_parameters(&second);
        output.extend(render(&mut parts, &input[change..later], block_frames));
        parts.shared().set_parameters(&third);
        output.extend(render(&mut parts, &input[later..], block_frames));
        assert_identical(&output, &expected);
    }
}
