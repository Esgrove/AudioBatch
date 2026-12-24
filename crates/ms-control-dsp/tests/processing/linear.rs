//! Linear-phase processing: exact neutral delay, analytical magnitudes, recovery, and auditions.

use std::f64::consts::{PI, SQRT_2, TAU};

use ms_control_dsp::{
    BandParameters, Listen, MAX_BANDS, MIN_BANDS, PhaseMode, PreparedProcessing, StripLayout, StripParameters,
    StripProcessor,
};
use proptest::prelude::*;

use crate::support::{
    GLIDE_SAMPLES, LAYOUTS, SAMPLE_RATE, assert_close, assert_identical, largest_step, measure, noise, peak,
    process_block, property_config, render, settled, shared_offsets, sines,
};

/// Latency of the mode at the test sample rate: the half length of its kernels and one partition.
const LATENCY: usize = 4352;
/// Half length of the kernels at the test sample rate.
const HALF_LENGTH: usize = 4096;
/// Crossovers of the tests in hertz.
const TEST_CROSSOVERS: [f32; 3] = [300.0, 4000.0, 12_000.0];

/// Returns neutral linear-phase parameters of a band count.
fn neutral(band_count: usize) -> StripParameters {
    StripParameters {
        phase_mode: PhaseMode::Linear,
        crossovers: TEST_CROSSOVERS,
        band_count,
        ..StripParameters::default()
    }
}

/// Returns linear-phase parameters that change every band.
fn active(band_count: usize) -> StripParameters {
    let mut parameters = StripParameters {
        mid_decibels: 1.5,
        width: 0.7,
        recover_percent: 100.0,
        swap: true,
        invert_left: true,
        ..neutral(band_count)
    };
    let trims = [[-6.0, 1.5, 1.0], [3.5, -4.5, 0.5], [-2.0, 3.0, 1.5], [2.5, -3.0, 0.8]];
    for (band, [mid_decibels, side_decibels, width]) in parameters.bands.iter_mut().zip(trims) {
        *band = BandParameters {
            mid_decibels,
            side_decibels,
            width,
            solo: false,
            swap: false,
            invert_left: false,
            invert_right: false,
        };
    }
    parameters
}

/// Solos one band.
fn with_solo(mut parameters: StripParameters, band: usize) -> StripParameters {
    if let Some(band) = parameters.bands.get_mut(band) {
        band.solo = true;
    }
    parameters
}

/// Renders a signal and the silence that flushes the latency through a settled strip.
fn render_settled(parameters: &StripParameters, layout: StripLayout, input: &[[f32; 2]]) -> Vec<[f32; 2]> {
    render(&mut settled(parameters, layout), input, 500)
}

/// Delays a signal by the latency without changing its length.
fn delayed(input: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let silence = std::iter::repeat_n([0.0; 2], LATENCY);
    silence.chain(input.iter().copied()).take(input.len()).collect()
}

/// Adds the frames of a signal to a sum.
fn accumulate(sum: &mut [[f32; 2]], signal: &[[f32; 2]]) {
    for (sum, frame) in sum.iter_mut().zip(signal) {
        for (sum, sample) in sum.iter_mut().zip(frame) {
            *sum += sample;
        }
    }
}

/// Neutral settings and a settled Bypass return the input delayed by the latency bit for bit,
/// for every layout and band count.
#[test]
fn neutral_output_is_the_delayed_input() {
    let input = noise(60, LATENCY + 1000);
    for layout in LAYOUTS {
        let heard: Vec<_> = match layout {
            StripLayout::Stereo => input.clone(),
            StripLayout::Mono | StripLayout::MonoToStereo => input.iter().map(|frame| [frame[0]; 2]).collect(),
        };
        for band_count in MIN_BANDS..=MAX_BANDS {
            let bypassed = StripParameters {
                bypass: true,
                delta: true,
                ..active(band_count)
            };
            for parameters in [neutral(band_count), bypassed] {
                assert_identical(&render_settled(&parameters, layout, &input), &delayed(&heard));
            }
        }
    }
}

/// The latency and tail follow the kernels of the sample rate, and are those of the published phase mode at once.
#[test]
fn latency_and_tail_follow_the_mode_and_the_rate() {
    for (sample_rate, half_length) in [(44_100.0, 4096), (48_000.0, 4096), (96_000.0, 8192)] {
        let linear = PreparedProcessing {
            latency_samples: half_length + 256,
            tail_samples: half_length,
        };
        let mut processor = StripProcessor::new();
        let shared = processor.shared();
        shared.set_parameters(&neutral(2));
        assert_eq!(shared.prepared_processing(), PreparedProcessing::default());
        assert_eq!(
            processor
                .prepare(sample_rate, StripLayout::Stereo)
                .expect("prepared strip"),
            linear
        );
        shared.set_parameters(&StripParameters::default());
        assert_eq!(shared.prepared_processing(), PreparedProcessing::default());
        assert_eq!(shared.linear_processing(), linear);
        shared.set_parameters(&neutral(2));
        assert_eq!(shared.prepared_processing(), linear);
        processor.release();
        assert_eq!(shared.prepared_processing(), PreparedProcessing::default());
        assert_eq!(shared.linear_processing(), PreparedProcessing::default());
    }
}

/// The bands heard one by one sum to the delayed input, because they are differences of the same lowpasses.
#[test]
fn bands_sum_to_the_delayed_input() {
    let input = noise(61, LATENCY + 1000);
    for band_count in MIN_BANDS..=MAX_BANDS {
        let mut sum = vec![[0.0; 2]; input.len()];
        for band in 0..band_count {
            accumulate(
                &mut sum,
                &render_settled(&with_solo(neutral(band_count), band), StripLayout::Stereo, &input),
            );
        }
        assert_close(&sum[LATENCY..], &delayed(&input)[LATENCY..], 1.0e-5);
    }
}

/// The lowest band follows a raised cosine over one octave around its crossover, the highest the rest,
/// and their impulse responses are symmetric about the latency, so every frequency is delayed alike.
#[test]
fn bands_follow_the_crossover_target_with_linear_phase() {
    let mut impulse = vec![[0.0; 2]; LATENCY + HALF_LENGTH + 1];
    impulse[0] = [1.0; 2];
    let magnitude = |response: &[[f32; 2]], frequency: f64| {
        let step = TAU * frequency / SAMPLE_RATE;
        let [mut real, mut imaginary] = [0.0_f64; 2];
        for (index, frame) in response.iter().enumerate() {
            let (sine, cosine) = (step * index as f64).sin_cos();
            real = f64::from(frame[0]).mul_add(cosine, real);
            imaginary = f64::from(frame[0]).mul_add(sine, imaginary);
        }
        real.hypot(imaginary)
    };
    let low = render_settled(&with_solo(neutral(2), 0), StripLayout::Stereo, &impulse);
    let high = render_settled(&with_solo(neutral(2), 1), StripLayout::Stereo, &impulse);
    for frequency in [40.0, 150.0, 250.0, 300.0, 360.0, 600.0, 2000.0, 12_000.0] {
        let octaves = (frequency / f64::from(TEST_CROSSOVERS[0])).log2().clamp(-0.5, 0.5);
        let lowpass = 0.5_f64.mul_add(-(PI * octaves).sin(), 0.5);
        assert!((magnitude(&low, frequency) - lowpass).abs() < 0.01);
        assert!((magnitude(&high, frequency) - (1.0 - lowpass)).abs() < 0.01);
    }
    for offset in 1..=HALF_LENGTH {
        assert!((low[LATENCY - offset][0] - low[LATENCY + offset][0]).abs() < 1.0e-6);
    }
}

/// Recovery adds the removed Side to Mid at a quarter turn, and leaves Mid itself only delayed.
#[test]
fn recovery_adds_the_side_in_quadrature() {
    let parameters = StripParameters {
        width: 0.5,
        recover_percent: 100.0,
        ..neutral(2)
    };
    let settle = 2 * LATENCY;
    let tone: Vec<_> = sines(1000.0, 1000.0, settle + 4800)
        .iter()
        .map(|&[left, _]| [left, -left])
        .collect();
    let output = render_settled(&parameters, StripLayout::Stereo, &tone);
    let measured = measure(&output[settle..]);
    let remaining = 0.25 / SQRT_2;
    assert!((measured.mid - remaining).abs() < 0.005 * remaining);
    assert!((measured.side - remaining).abs() < 0.001 * remaining);
    assert!(measured.correlation.abs() < 1.0e-3);
    let mono: Vec<_> = noise(62, LATENCY + 500).iter().map(|frame| [frame[0]; 2]).collect();
    assert_identical(
        &render_settled(&parameters, StripLayout::Stereo, &mono),
        &delayed(&mono),
    );
}

/// Delta of a neutral strip is exactly silent, and also silent for the soloed bands of the input.
#[test]
fn neutral_delta_is_silent() {
    let input = noise(63, LATENCY + 1000);
    for layout in LAYOUTS {
        let whole = StripParameters {
            delta: true,
            ..neutral(3)
        };
        assert_eq!(peak(&render_settled(&whole, layout, &input)), 0.0);
        for band in 0..3 {
            assert!(peak(&render_settled(&with_solo(whole, band), layout, &input)) < 1.0e-6);
        }
    }
}

/// Soloed bands play what turning the other bands off plays, in stereo and mono.
#[test]
fn solos_play_only_the_soloed_bands() {
    let input = noise(64, LATENCY + 1000);
    for band_count in MIN_BANDS..=MAX_BANDS {
        for layout in [StripLayout::Mono, StripLayout::Stereo] {
            for band in 0..band_count {
                let mut others_off = active(band_count);
                for (index, trims) in others_off.bands.iter_mut().enumerate() {
                    if index != band {
                        *trims = BandParameters {
                            mid_decibels: -60.0,
                            side_decibels: -60.0,
                            ..*trims
                        };
                    }
                }
                let soloed = render_settled(&with_solo(active(band_count), band), layout, &input);
                assert_close(&soloed, &render_settled(&others_off, layout, &input), 1.0e-6);
                assert!(peak(&soloed) > 1.0e-3);
            }
        }
    }
}

/// The Deltas of the bands soloed one by one sum to the Delta of all of them, and the Listen choice equals the switch.
#[test]
fn delta_subtracts_only_the_soloed_bands() {
    let input = noise(65, LATENCY + 1000);
    for layout in [StripLayout::Mono, StripLayout::Stereo] {
        let changed = StripParameters {
            delta: true,
            ..active(3)
        };
        let whole = render_settled(&changed, layout, &input);
        let mut sum = vec![[0.0; 2]; input.len()];
        for band in 0..3 {
            accumulate(&mut sum, &render_settled(&with_solo(changed, band), layout, &input));
        }
        assert_close(&sum, &whole, 1.0e-5);
        let listened = StripParameters {
            listen: Listen::Delta,
            ..active(3)
        };
        assert_identical(&render_settled(&listened, layout, &input), &whole);
    }
}

/// Without crossovers the strip gives the delayed output of the zero-latency mode, and Mono folds it.
#[test]
fn unsplit_processing_equals_the_other_mode() {
    let input = noise(66, LATENCY + 1000);
    let linear = StripParameters {
        width: 1.4,
        pan_percent: -30.0,
        side_decibels: -3.0,
        swap: true,
        invert_right: true,
        ..neutral(2)
    };
    for layout in LAYOUTS {
        for mono in [false, true] {
            let linear = StripParameters { mono, ..linear };
            let minimum = StripParameters {
                phase_mode: PhaseMode::Minimum,
                ..linear
            };
            let expected = delayed(&render_settled(&minimum, layout, &input));
            assert_close(&render_settled(&linear, layout, &input), &expected, 1.0e-6);
        }
    }
}

/// Every control glides without a step while the kernels stay the same.
#[test]
fn controls_glide() {
    let input = sines(300.0, 450.0, LATENCY + 4 * GLIDE_SAMPLES);
    let start = LATENCY + GLIDE_SAMPLES;
    let solo = with_solo(neutral(3), 1);
    let targets = [
        active(3),
        solo,
        StripParameters { bypass: true, ..solo },
        StripParameters { delta: true, ..solo },
    ];
    for parameters in targets {
        let mut processor = settled(&neutral(3), StripLayout::Stereo);
        let _ = render(&mut processor, &input[..start], 100);
        processor.shared().set_parameters(&parameters);
        let output = render(&mut processor, &input[start..], 100);
        assert!(largest_step(&output) < 4.0 * largest_step(&input));
    }
}

proptest! {
    #![proptest_config(property_config(12))]

    /// Offline rendering gives the same output for any host block split,
    /// also while the crossovers change, because their kernels are designed on the processing thread.
    #[test]
    fn offline_block_splits_do_not_change_the_output(
        crossover in 20.0_f32..20_000.0,
        change in 0_usize..3000,
        block_frames in 1_usize..700,
        layout in 0_usize..3,
        delta in any::<bool>(),
    ) {
        let input = noise(67, LATENCY + 2000);
        let first = active(3);
        let second = StripParameters { crossovers: [crossover, 900.0, 7000.0], delta, ..with_solo(active(4), 1) };
        let mut whole = settled(&first, LAYOUTS[layout]);
        whole.set_offline(true).expect("offline kernels");
        whole.shared().set_parameters(&second);
        let expected = process_block(&mut whole, &shared_offsets(change as u32), &input);
        let mut parts = settled(&first, LAYOUTS[layout]);
        parts.set_offline(true).expect("offline kernels");
        let mut output = render(&mut parts, &input[..change], block_frames);
        parts.shared().set_parameters(&second);
        output.extend(render(&mut parts, &input[change..], block_frames));
        assert_identical(&output, &expected);
    }
}
