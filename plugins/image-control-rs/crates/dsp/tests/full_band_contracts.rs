//! Full-band Mid, Side, and Width stage contracts with analytical expectations and exact neutral output.

use image_control_dsp::{BandControls, ControlOffsets, Imager, MultibandImager};

/// Prepared rate of every test, giving a 4352-sample latency and a 960-sample ramp.
const RATE: f32 = 48_000.0;
/// Linear ramp length of every control at the test rate.
const RAMP: usize = 960;
/// Bound on FIR band reconstruction error for unity-amplitude analytical signals.
const RECONSTRUCTION: f32 = 2.0e-6;

/// Constructs validated test controls without weakening finite-value validation.
fn control(mid: f32, side: f32, width: f32, recover: f32, pan: f32, solo: bool) -> BandControls {
    BandControls::new(mid, side, width, recover, pan, solo).expect("finite band controls")
}

/// Generates bounded stereo input exciting every band with different Mid and Side content.
fn signal(length: usize) -> Vec<[f32; 2]> {
    (0..length)
        .map(|sample| {
            let time = sample as f32 / RATE;
            let mid = (std::f32::consts::TAU * 1500.0 * time)
                .sin()
                .mul_add(0.2, (std::f32::consts::TAU * 60.0 * time).sin() * 0.3);
            let side = (std::f32::consts::TAU * 9000.0 * time)
                .sin()
                .mul_add(0.1, (std::f32::consts::TAU * 330.0 * time).cos() * 0.15);
            [mid + side, mid - side]
        })
        .collect()
}

/// Renders every frame through the imager.
fn render(imager: &mut MultibandImager, input: &[[f32; 2]]) -> Vec<[f32; 2]> {
    input.iter().map(|&frame| imager.process_frame(frame)).collect()
}

/// Returns the input frame aligned with an output index, or silence before the latency.
fn delayed(input: &[[f32; 2]], index: usize, latency: usize) -> [f32; 2] {
    index
        .checked_sub(latency)
        .and_then(|source| input.get(source))
        .copied()
        .unwrap_or_default()
}

/// Checks every output after the latency against an expectation computed from the aligned input frame.
fn assert_aligned(
    imager: &MultibandImager,
    input: &[[f32; 2]],
    output: &[[f32; 2]],
    tolerance: f32,
    expected: impl Fn([f32; 2]) -> [f32; 2],
) {
    let latency = imager.latency_samples();
    for (index, actual) in output.iter().enumerate().skip(latency) {
        let target = expected(delayed(input, index, latency));
        for (channel, (actual, target)) in actual.iter().zip(target).enumerate() {
            assert!(
                (actual - target).abs() < tolerance,
                "sample {index} channel {channel}: {actual} against {target}"
            );
        }
    }
}

/// Builds a prepared imager with the given full-band targets, settled before any audio.
fn full_band_imager(mid: f32, side: f32, width: f32) -> MultibandImager {
    let mut imager = MultibandImager::new(RATE).expect("supported rate");
    assert!(imager.set_full_band(mid, side, width));
    imager.reset();
    imager
}

#[test]
fn neutral_full_band_keeps_delayed_bits_and_panned_sums_exact() {
    let input = signal(imager_length());
    let mut neutral = full_band_imager(1.0, 1.0, 1.0);
    let output = render(&mut neutral, &input);
    for (index, actual) in output.iter().enumerate() {
        assert_eq!(
            actual.map(f32::to_bits),
            delayed(&input, index, neutral.latency_samples()).map(f32::to_bits),
            "neutral sample {index}"
        );
    }

    // A panned sum skips the Mid/Side round trip while the stage is neutral,
    // so returning to neutral reproduces the output of an imager that never left it, bit for bit.
    let panned = [
        control(1.0, 1.0, 1.0, 0.0, 0.4, false),
        control(0.8, 1.2, 1.3, 0.0, -0.3, false),
        control(1.0, 1.0, 1.0, 0.0, 0.0, false),
        control(1.1, 0.9, 0.7, 0.0, 0.2, false),
    ];
    let mut untouched = MultibandImager::new(RATE).expect("supported rate");
    let mut returned = MultibandImager::new(RATE).expect("supported rate");
    for imager in [&mut untouched, &mut returned] {
        imager.set_controls(panned);
        imager.reset();
    }
    assert!(returned.set_full_band(0.5, 2.0, 0.3));
    let _ = render(&mut returned, &input[..2048]);
    assert!(returned.set_full_band(1.0, 1.0, 1.0));
    let _ = render(&mut untouched, &input[..2048]);
    let settled = 2048 + RAMP + 512;
    let _ = render(&mut returned, &input[2048..settled]);
    let _ = render(&mut untouched, &input[2048..settled]);
    let expected = render(&mut untouched, &input[settled..]);
    let actual = render(&mut returned, &input[settled..]);
    for (index, (actual, expected)) in actual.iter().zip(&expected).enumerate() {
        assert_eq!(
            actual.map(f32::to_bits),
            expected.map(f32::to_bits),
            "panned sample {index}"
        );
    }
}

#[test]
fn bypass_ignores_the_full_band_controls_exactly() {
    let mut imager = Imager::new();
    let shared = imager.shared();
    shared.set_full_band_parameter(0, 0.2);
    shared.set_full_band_parameter(1, 0.9);
    shared.set_full_band_parameter(2, 0.1);
    shared.set_bypass(true);
    assert!(imager.prepare(RATE));
    let latency = imager.latency_samples() as usize;
    let input = signal(latency + 4096);
    for (index, &frame) in input.iter().enumerate() {
        let actual = imager.process_frame(frame);
        assert_eq!(
            actual.map(f32::to_bits),
            delayed(&input, index, latency).map(f32::to_bits),
            "bypassed sample {index}"
        );
    }
}

#[test]
fn shared_parameters_map_to_band_gain_and_width_ranges() {
    let imager = Imager::new();
    let shared = imager.shared();
    assert_eq!(shared.full_band_parameters(), [60.0 / 72.0, 60.0 / 72.0, 0.5]);
    shared.set_full_band_parameter(0, f32::NAN);
    shared.set_full_band_parameter(3, 0.0);
    shared.set_full_band_parameter(1, 1.5);
    assert_eq!(shared.full_band_parameters(), [60.0 / 72.0, 1.0, 0.5]);

    // Mid at -6.02 dB halves a centred signal through the complete Imager path.
    let mut imager = Imager::new();
    let shared = imager.shared();
    shared.set_full_band_parameter(0, 20.0f32.mul_add(-2.0_f32.log10(), 60.0) / 72.0);
    assert!(imager.prepare(RATE));
    let latency = imager.latency_samples() as usize;
    let input: Vec<[f32; 2]> = signal(latency + 4096).into_iter().map(|[left, _]| [left; 2]).collect();
    for (index, &frame) in input.iter().enumerate() {
        let actual = imager.process_frame(frame);
        let [source, _] = delayed(&input, index, latency);
        assert!(
            f32::mul_add(source, -0.5, actual[0]).abs() < 1.0e-5,
            "sample {index}: {} against {}",
            actual[0],
            source * 0.5
        );
    }
}

#[test]
fn mid_and_side_gains_scale_their_own_components() {
    let input = signal(imager_length());
    let mut imager = full_band_imager(0.5, 2.0, 1.0);
    let output = render(&mut imager, &input);
    assert_aligned(&imager, &input, &output, RECONSTRUCTION * 4.0, |[left, right]| {
        let mid = f32::midpoint(left, right) * 0.5;
        let side = (left - right) * 0.5 * 2.0;
        [mid + side, mid - side]
    });

    let mono: Vec<[f32; 2]> = input.iter().map(|&[left, _]| [left; 2]).collect();
    let mut imager = full_band_imager(0.25, 4.0, 2.0);
    let output = render(&mut imager, &mono);
    assert_aligned(&imager, &mono, &output, RECONSTRUCTION, |[left, _]| [left * 0.25; 2]);

    let side_only: Vec<[f32; 2]> = input.iter().map(|&[left, _]| [left, -left]).collect();
    let mut imager = full_band_imager(0.0, 2.0, 1.0);
    let output = render(&mut imager, &side_only);
    assert_aligned(&imager, &side_only, &output, RECONSTRUCTION * 4.0, |[left, right]| {
        [left * 2.0, right * 2.0]
    });
}

#[test]
fn width_folds_to_mono_at_zero_and_doubles_side_at_two() {
    let input = signal(imager_length());
    let mut folded = full_band_imager(1.0, 1.0, 0.0);
    let output = render(&mut folded, &input);
    assert_aligned(&folded, &input, &output, RECONSTRUCTION, |[left, right]| {
        [f32::midpoint(left, right); 2]
    });
    let mut doubled = full_band_imager(1.0, 0.5, 2.0);
    let output = render(&mut doubled, &input);
    assert_aligned(&doubled, &input, &output, RECONSTRUCTION * 4.0, |[left, right]| {
        let mid = f32::midpoint(left, right);
        let side = (left - right) * 0.5;
        [mid + side, mid - side]
    });
}

#[test]
fn mono_input_uses_only_the_full_band_mid() {
    let input: Vec<[f32; 2]> = signal(imager_length())
        .into_iter()
        .map(|[left, _]| [left, 0.0])
        .collect();
    let mut neutral = MultibandImager::new(RATE).expect("supported rate");
    assert!(neutral.set_channels(1));
    assert!(neutral.set_full_band(1.0, 0.0, 0.0));
    neutral.reset();
    let latency = neutral.latency_samples();
    for (index, &frame) in input.iter().enumerate() {
        let [source, _] = delayed(&input, index, latency);
        assert_eq!(
            neutral.process_mono(frame[0]).to_bits(),
            source.to_bits(),
            "Side and Width do not act on mono input, sample {index}"
        );
    }

    let mut halved = MultibandImager::new(RATE).expect("supported rate");
    assert!(halved.set_channels(1));
    assert!(halved.set_full_band(0.5, 3.0, 2.0));
    halved.reset();
    for (index, &frame) in input.iter().enumerate() {
        let [source, _] = delayed(&input, index, latency);
        let actual = halved.process_mono(frame[0]);
        assert!(
            f32::mul_add(source, -0.5, actual).abs() < RECONSTRUCTION,
            "sample {index}: {actual} against {}",
            source * 0.5
        );
    }
}

#[test]
fn full_band_changes_ramp_continuously_from_their_event_sample() {
    let mut imager = MultibandImager::new(RATE).expect("supported rate");
    let constant = [0.5_f32, 0.5];
    // Whole partitions of constant input fill every FIR, so the band sum reconstructs the constant.
    let warmup = (imager.latency_samples() + imager.tail_samples()).div_ceil(256) * 256;
    let _ = render(&mut imager, &vec![constant; warmup]);
    let event = 100;
    let offsets = ControlOffsets {
        full_band_mid: event,
        ..ControlOffsets::default()
    };
    assert!(imager.set_full_band_at(0.25, 1.0, 1.0, &offsets));
    let output = render(&mut imager, &vec![constant; 256 + event as usize + RAMP + 512]);
    // Ramps act on the partition computed after the buffered one, so the event's output sample is a partition later.
    let start = 256 + event as usize;
    for (index, [left, right]) in output.iter().enumerate() {
        assert_eq!(left.to_bits(), right.to_bits(), "a centred signal stays centred");
        let advanced = (index + 1).saturating_sub(start);
        let expected = if advanced >= RAMP {
            0.125
        } else {
            0.5 - 0.375 * advanced as f32 / RAMP as f32
        };
        assert!(
            (left - expected).abs() < 1.0e-5,
            "sample {index}: {left} against {expected}"
        );
    }
}

#[test]
fn delta_measures_the_change_of_the_full_band_stage() {
    let input = signal(imager_length());
    let mut imager = MultibandImager::new(RATE).expect("supported rate");
    assert!(imager.set_full_band(0.5, 1.0, 0.0));
    assert!(imager.set_output_controls(1.0, 1.0, true));
    imager.reset();
    let output = render(&mut imager, &input);
    assert_aligned(&imager, &input, &output, RECONSTRUCTION * 4.0, |[left, right]| {
        let mid = f32::midpoint(left, right) * 0.5;
        [mid - left, mid - right]
    });
}

#[test]
fn invalid_full_band_targets_keep_the_previous_ones() {
    let mut imager = MultibandImager::new(RATE).expect("supported rate");
    for [mid, side, width] in [
        [f32::NAN, 1.0, 1.0],
        [1.0, f32::INFINITY, 1.0],
        [1.0, 1.0, f32::NAN],
        [-0.1, 1.0, 1.0],
        [16.5, 1.0, 1.0],
        [1.0, 1.0, 2.5],
    ] {
        assert!(!imager.set_full_band(mid, side, width));
    }
    let input = signal(imager_length());
    let output = render(&mut imager, &input);
    for (index, actual) in output.iter().enumerate() {
        assert_eq!(
            actual.map(f32::to_bits),
            delayed(&input, index, imager.latency_samples()).map(f32::to_bits)
        );
    }
}

/// Length of every rendered test signal: the latency plus enough settled frames to check.
const fn imager_length() -> usize {
    4352 + 6144
}
