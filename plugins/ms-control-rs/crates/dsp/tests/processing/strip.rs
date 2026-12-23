//! The matrix of the settled strip, its exact neutral settings, and the glides of its controls.

use ms_control_dsp::{Listen, PanLaw, StripLayout, StripOffsets, StripParameters};
use proptest::prelude::*;

use crate::support::{
    GLIDE_SAMPLES, LAYOUTS, assert_close, assert_identical, noise, process_block, property_config, render, settled,
};

/// Largest single-precision rounding error of the whole matrix for samples within half of full scale.
const MATRIX_TOLERANCE: f32 = 4.0e-6;

/// Returns arbitrary parameters of the strip over their whole ranges.
fn any_parameters() -> impl Strategy<Value = StripParameters> {
    (
        (-60.0_f32..=12.0, -60.0_f32..=12.0, 0.0_f32..=2.0, -100.0_f32..=100.0),
        -24.0_f32..=12.0,
        0_usize..2,
        0_usize..3,
        any::<[bool; 3]>(),
    )
        .prop_map(
            |(gains, output_decibels, law, listen, [swap, invert_left, invert_right])| {
                let (mid_decibels, side_decibels, width, pan_percent) = gains;
                StripParameters {
                    mid_decibels,
                    side_decibels,
                    width,
                    pan_percent,
                    output_decibels,
                    pan_law: PanLaw::from_index(law),
                    listen: Listen::from_index(listen),
                    swap,
                    invert_left,
                    invert_right,
                    ..StripParameters::default()
                }
            },
        )
}

/// Evaluates the documented formula of the strip in double precision, independently of its stages.
fn expected_stereo(parameters: &StripParameters, [left, right]: [f32; 2]) -> [f32; 2] {
    let gain = |decibels: f32| {
        if decibels <= -60.0 {
            0.0
        } else {
            10.0_f64.powf(f64::from(decibels) / 20.0)
        }
    };
    let sign = |inverted: bool| if inverted { -1.0 } else { 1.0 };
    let [first, second] = if parameters.swap { [right, left] } else { [left, right] };
    let left = f64::from(first) * sign(parameters.invert_left);
    let right = f64::from(second) * sign(parameters.invert_right);
    let mid = f64::midpoint(left, right) * gain(parameters.mid_decibels);
    let side = (left - right) * 0.5 * gain(parameters.side_decibels) * f64::from(parameters.width);
    let [mut left, mut right] = [mid + side, mid - side];
    let pan = if parameters.pan_percent.abs() < 0.5 {
        0.0
    } else {
        f64::from(parameters.pan_percent) / 100.0
    };
    let transferred = if parameters.pan_law == PanLaw::Transfer {
        1.0
    } else {
        0.0
    };
    if pan > 0.0 {
        right = left.mul_add(transferred * pan, right);
        left *= 1.0 - pan;
    } else {
        left = right.mul_add(transferred * -pan, left);
        right *= 1.0 + pan;
    }
    let output = gain(parameters.output_decibels.max(-59.0));
    let [left, right] = [left * output, right * output];
    match parameters.listen {
        Listen::Stereo => [left as f32, right as f32],
        Listen::Mid => [left.midpoint(right) as f32; 2],
        Listen::Side => [((left - right) * 0.5) as f32; 2],
    }
}

/// Returns parameters that engage every stage.
fn engaged() -> StripParameters {
    StripParameters {
        mid_decibels: -4.0,
        side_decibels: 5.0,
        width: 1.4,
        pan_percent: 35.0,
        output_decibels: -3.0,
        pan_law: PanLaw::Balance,
        swap: true,
        invert_left: true,
        ..StripParameters::default()
    }
}

/// Neutral settings return the input bit for bit for every layout, including values that arithmetic would change.
#[test]
fn neutral_settings_return_the_input() {
    let mut input = noise(1, 2000);
    input.extend([[1.0e-42, -0.0], [f32::MAX, f32::MAX], [-3.0e30, 1.0e-30]]);
    for layout in LAYOUTS {
        let expected: Vec<_> = match layout {
            StripLayout::Stereo => input.clone(),
            StripLayout::Mono | StripLayout::MonoToStereo => input.iter().map(|frame| [frame[0]; 2]).collect(),
        };
        let mut processor = settled(&StripParameters::default(), layout);
        assert_identical(&render(&mut processor, &input, 128), &expected);
    }
}

/// Settled Bypass returns the input bit for bit whatever the other controls are.
#[test]
fn settled_bypass_returns_the_input() {
    let input = noise(2, 2000);
    let parameters = StripParameters {
        bypass: true,
        listen: Listen::Side,
        ..engaged()
    };
    let mut processor = settled(&parameters, StripLayout::Stereo);
    assert_identical(&render(&mut processor, &input, 128), &input);
}

/// Bypassing a neutral strip changes no sample, not even during the crossfade.
#[test]
fn bypassing_a_neutral_strip_changes_nothing() {
    let input = noise(3, 3 * GLIDE_SAMPLES);
    let mut processor = settled(&StripParameters::default(), StripLayout::Stereo);
    for bypass in [true, false] {
        processor.shared().set_parameters(&StripParameters {
            bypass,
            ..StripParameters::default()
        });
        assert_identical(&render(&mut processor, &input, 100), &input);
    }
}

/// Values within half a parameter step of neutral count as neutral, as a host may store them with a rounding error.
#[test]
fn rounded_neutral_values_are_exact() {
    let input = noise(4, 500);
    let parameters = StripParameters {
        mid_decibels: 0.004,
        side_decibels: -0.004,
        pan_percent: 0.4,
        output_decibels: -0.004,
        ..StripParameters::default()
    };
    let mut processor = settled(&parameters, StripLayout::Stereo);
    assert_identical(&render(&mut processor, &input, 64), &input);
}

/// Swapping the channels and inverting them move and negate the samples exactly.
#[test]
fn swap_and_polarity_are_exact() {
    let input = noise(5, 500);
    let parameters = StripParameters {
        swap: true,
        invert_left: true,
        ..StripParameters::default()
    };
    let expected: Vec<_> = input.iter().map(|&[left, right]| [-right, left]).collect();
    let mut processor = settled(&parameters, StripLayout::Stereo);
    assert_identical(&render(&mut processor, &input, 64), &expected);
}

/// A gain glides linearly over 20 ms, starts on the first sample of its block, and lands exactly on its target.
#[test]
fn a_gain_glides_linearly_from_the_first_sample() {
    let input = vec![[1.0, 1.0]; GLIDE_SAMPLES + 100];
    let mut processor = settled(&StripParameters::default(), StripLayout::Stereo);
    processor.shared().set_parameters(&StripParameters {
        mid_decibels: -60.0,
        ..StripParameters::default()
    });
    let output = render(&mut processor, &input, 64);
    let expected: Vec<_> = (1..=input.len())
        .map(|sample| [(1.0 - sample as f32 / GLIDE_SAMPLES as f32).max(0.0); 2])
        .collect();
    assert_close(&output, &expected, 3.0e-5);
    assert_identical(&output[GLIDE_SAMPLES - 1..], &[[0.0; 2]; 101]);
}

/// Repeating a parameter in later blocks does not restart its glide.
#[test]
fn an_unchanged_target_keeps_its_glide() {
    let input = noise(6, 2 * GLIDE_SAMPLES);
    let mut repeated = settled(&StripParameters::default(), StripLayout::Stereo);
    let mut whole = settled(&StripParameters::default(), StripLayout::Stereo);
    repeated.shared().set_parameters(&engaged());
    whole.shared().set_parameters(&engaged());
    let output = render(&mut repeated, &input, 7);
    assert_identical(&output, &render(&mut whole, &input, input.len()));
}

/// Every control change fades without a jump, seen as a bounded step between neighboring outputs of a constant input.
#[test]
fn every_transition_is_free_of_jumps() {
    let input = vec![[0.8, -0.3]; 2 * GLIDE_SAMPLES];
    let changes = [
        StripParameters {
            swap: true,
            ..StripParameters::default()
        },
        StripParameters {
            invert_left: true,
            ..StripParameters::default()
        },
        StripParameters {
            invert_right: true,
            ..StripParameters::default()
        },
        StripParameters {
            listen: Listen::Mid,
            ..StripParameters::default()
        },
        StripParameters {
            listen: Listen::Side,
            ..StripParameters::default()
        },
        StripParameters {
            pan_percent: 100.0,
            ..StripParameters::default()
        },
        StripParameters {
            bypass: true,
            ..engaged()
        },
        engaged(),
    ];
    for parameters in changes {
        let mut processor = settled(&StripParameters::default(), StripLayout::Stereo);
        processor.shared().set_parameters(&parameters);
        let output = render(&mut processor, &input, 256);
        let largest = output
            .windows(2)
            .flat_map(|pair| [(pair[1][0] - pair[0][0]).abs(), (pair[1][1] - pair[0][1]).abs()])
            .fold(0.0_f32, f32::max);
        assert!(largest < 0.01, "a step of {largest} for {parameters:?}");
    }
}

/// Each control waits for its own offset, which gives the same output as a block that starts there.
#[test]
fn every_offset_equals_a_block_that_starts_there() {
    let offsets = StripOffsets {
        mid: 10,
        side: 20,
        width: 30,
        pan: 40,
        output: 50,
        pan_law: 60,
        listen: 70,
        swap: 80,
        invert_left: 90,
        invert_right: 100,
        bypass: 110,
    };
    let target = StripParameters {
        listen: Listen::Mid,
        invert_right: true,
        bypass: true,
        ..engaged()
    };
    let neutral = StripParameters::default();
    let mut steps = vec![neutral; 12];
    for (index, step) in steps.iter_mut().enumerate() {
        let reached = |position: usize| index >= position;
        if reached(1) {
            step.mid_decibels = target.mid_decibels;
        }
        if reached(2) {
            step.side_decibels = target.side_decibels;
        }
        if reached(3) {
            step.width = target.width;
        }
        if reached(4) {
            step.pan_percent = target.pan_percent;
        }
        if reached(5) {
            step.output_decibels = target.output_decibels;
        }
        if reached(6) {
            step.pan_law = target.pan_law;
        }
        if reached(7) {
            step.listen = target.listen;
        }
        step.swap = reached(8);
        step.invert_left = reached(9);
        step.invert_right = reached(10);
        step.bypass = reached(11);
    }
    let input = noise(7, 2 * GLIDE_SAMPLES);
    let mut stepped = settled(&neutral, StripLayout::Stereo);
    let mut expected = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        let end = if index + 1 == steps.len() {
            input.len()
        } else {
            (index + 1) * 10
        };
        stepped.shared().set_parameters(step);
        expected.extend(process_block(
            &mut stepped,
            &StripOffsets::default(),
            &input[index * 10..end],
        ));
    }
    let mut automated = settled(&neutral, StripLayout::Stereo);
    automated.shared().set_parameters(&target);
    assert_identical(&process_block(&mut automated, &offsets, &input), &expected);
}

proptest! {
    #![proptest_config(property_config(64))]

    /// Every settled setting follows the documented formula.
    #[test]
    fn settled_controls_follow_the_matrix(parameters in any_parameters(), seed in any::<u64>()) {
        let input = noise(seed, 64);
        let expected: Vec<_> = input.iter().map(|&frame| expected_stereo(&parameters, frame)).collect();
        let largest = expected.iter().flatten().fold(1.0_f32, |largest, sample| largest.max(sample.abs()));
        let mut processor = settled(&parameters, StripLayout::Stereo);
        assert_close(&render(&mut processor, &input, 64), &expected, MATRIX_TOLERANCE * largest);
    }

    /// Mirroring the input and every directional control mirrors the output.
    #[test]
    fn mirrored_controls_mirror_the_output(parameters in any_parameters(), seed in any::<u64>()) {
        let mirrored = StripParameters {
            pan_percent: -parameters.pan_percent,
            invert_left: parameters.invert_right,
            invert_right: parameters.invert_left,
            ..parameters
        };
        prop_assume!(parameters.listen != Listen::Side);
        let input = noise(seed, 64);
        let swapped: Vec<_> = input.iter().map(|&[left, right]| [right, left]).collect();
        let expected: Vec<_> = render(&mut settled(&parameters, StripLayout::Stereo), &input, 64)
            .into_iter()
            .map(|[left, right]| [right, left])
            .collect();
        let output = render(&mut settled(&mirrored, StripLayout::Stereo), &swapped, 64);
        assert_close(&output, &expected, 1.0e-4);
    }

    /// Any split of the same automation into host blocks gives the same output.
    #[test]
    fn block_splits_do_not_change_the_output(
        first in any_parameters(),
        second in any_parameters(),
        change in 0_usize..1500,
        block_frames in 1_usize..700,
        layout in 0_usize..3,
    ) {
        let input = noise(11, 3000);
        let mut whole = settled(&first, LAYOUTS[layout]);
        whole.shared().set_parameters(&second);
        let start = change as u32;
        let offsets = StripOffsets {
            mid: start,
            side: start,
            width: start,
            pan: start,
            output: start,
            pan_law: start,
            listen: start,
            swap: start,
            invert_left: start,
            invert_right: start,
            bypass: start,
        };
        let expected = process_block(&mut whole, &offsets, &input);
        let mut split = settled(&first, LAYOUTS[layout]);
        let mut output = render(&mut split, &input[..change], block_frames);
        split.shared().set_parameters(&second);
        output.extend(render(&mut split, &input[change..], block_frames));
        assert_identical(&output, &expected);
    }
}
