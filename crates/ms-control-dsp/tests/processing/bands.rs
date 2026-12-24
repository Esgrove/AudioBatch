//! Band trims against textbook filters, the exact skip of neutral bands, transitions, and stability.

use ms_control_dsp::{
    BandParameters, CrossoverSlope, MAX_BANDS, MIN_BANDS, PhaseMode, StripLayout, StripParameters, StripProcessor,
};
use proptest::prelude::*;

use crate::reference::{SLOPE_24, split};
use crate::support::{
    GLIDE_SAMPLES, LAYOUTS, assert_close, assert_identical, largest_step, noise, peak, process_block, property_config,
    render, settled, shared_offsets, sines,
};

/// Crossovers of the band tests in hertz.
const TEST_CROSSOVERS: [f32; 3] = [300.0, 4000.0, 12_000.0];
/// Trims that differ in every band and control.
const TEST_BANDS: [BandParameters; MAX_BANDS] = [
    BandParameters {
        mid_decibels: -6.0,
        side_decibels: 5.0,
        width: 1.2,
        solo: false,
        swap: false,
        invert_left: false,
        invert_right: false,
    },
    BandParameters {
        mid_decibels: 4.0,
        side_decibels: -60.0,
        width: 0.5,
        solo: false,
        swap: false,
        invert_left: false,
        invert_right: false,
    },
    BandParameters {
        mid_decibels: -60.0,
        side_decibels: 3.0,
        width: 2.0,
        solo: false,
        swap: false,
        invert_left: false,
        invert_right: false,
    },
    BandParameters {
        mid_decibels: 2.0,
        side_decibels: -4.0,
        width: 0.0,
        solo: false,
        swap: false,
        invert_left: false,
        invert_right: false,
    },
];

/// Returns parameters that trim every band and scale them globally.
fn trimmed(band_count: usize) -> StripParameters {
    StripParameters {
        mid_decibels: 3.0,
        side_decibels: -2.0,
        width: 0.8,
        crossovers: TEST_CROSSOVERS,
        bands: TEST_BANDS,
        band_count,
        ..StripParameters::default()
    }
}

/// Converts decibels to a linear gain, where the lowest value is silent.
fn gain(decibels: f32) -> f64 {
    if decibels <= -60.0 {
        0.0
    } else {
        10.0_f64.powf(f64::from(decibels) / 20.0)
    }
}

/// Sums the textbook bands of a signal, each with a gain.
fn weighted_sum(signal: &[f64], band_count: usize, weight: impl Fn(&BandParameters) -> f64) -> Vec<f64> {
    let crossovers: Vec<_> = TEST_CROSSOVERS
        .iter()
        .take(band_count - 1)
        .copied()
        .map(f64::from)
        .collect();
    let mut sum = vec![0.0; signal.len()];
    for (samples, band) in split(signal, &crossovers, SLOPE_24).iter().zip(&TEST_BANDS) {
        for (sum, sample) in sum.iter_mut().zip(samples) {
            *sum = sample.mul_add(weight(band), *sum);
        }
    }
    sum
}

/// While every band in use is neutral, every band count returns the input bit for bit,
/// whatever the trims of the bands above the count are.
#[test]
fn neutral_bands_skip_the_crossovers() {
    let input = noise(30, 1000);
    for band_count in MIN_BANDS..=MAX_BANDS {
        let mut bands = TEST_BANDS;
        bands[..band_count].fill(BandParameters::default());
        let parameters = StripParameters {
            bands,
            band_count,
            ..StripParameters::default()
        };
        let mut processor = settled(&parameters, StripLayout::Stereo);
        assert_identical(&render(&mut processor, &input, 64), &input);
    }
}

/// Every band count weights the textbook Linkwitz-Riley bands by the band trims on top of the global controls.
/// An untrimmed Side or Mid would sum to the same allpasses, so this also covers the phase of the sum.
#[test]
fn trims_weight_the_textbook_bands() {
    let input = noise(31, 3000);
    let mids: Vec<_> = input
        .iter()
        .map(|&[left, right]| f64::from(left).midpoint(f64::from(right)))
        .collect();
    let sides: Vec<_> = input
        .iter()
        .map(|&[left, right]| (f64::from(left) - f64::from(right)) * 0.5)
        .collect();
    for band_count in MIN_BANDS..=MAX_BANDS {
        let parameters = trimmed(band_count);
        let mid = weighted_sum(&mids, band_count, |band| gain(3.0) * gain(band.mid_decibels));
        let side = weighted_sum(&sides, band_count, |band| {
            gain(-2.0) * gain(band.side_decibels) * f64::from(0.8_f32) * f64::from(band.width)
        });
        let expected: Vec<_> = mid
            .iter()
            .zip(&side)
            .map(|(mid, side)| [(mid + side) as f32, (mid - side) as f32])
            .collect();
        let mut processor = settled(&parameters, StripLayout::Stereo);
        assert_close(&render(&mut processor, &input, 128), &expected, 1.0e-5);
    }
}

/// A mono signal passes only the Mid trims of its bands.
#[test]
fn mono_bands_apply_the_mid_trims() {
    let input = noise(32, 2000);
    let mids: Vec<_> = input.iter().map(|frame| f64::from(frame[0])).collect();
    for band_count in MIN_BANDS..=MAX_BANDS {
        let expected: Vec<_> = weighted_sum(&mids, band_count, |band| gain(3.0) * gain(band.mid_decibels))
            .into_iter()
            .map(|sample| [sample as f32; 2])
            .collect();
        let mut processor = settled(&trimmed(band_count), StripLayout::Mono);
        assert_close(&render(&mut processor, &input, 128), &expected, 1.0e-5);
    }
}

/// Crossovers out of order play as the ordered crossovers that keep a third of an octave between them.
#[test]
fn crossovers_play_in_order() {
    let ratio = 2.0_f32.cbrt();
    let input = noise(33, 1000);
    let with_crossovers = |crossovers| StripParameters {
        crossovers,
        ..trimmed(4)
    };
    let output = render(
        &mut settled(&with_crossovers([1000.0, 900.0, 800.0]), StripLayout::Stereo),
        &input,
        64,
    );
    let ordered = with_crossovers([1000.0, 1000.0 * ratio, 1000.0 * ratio * ratio]);
    assert_close(
        &output,
        &render(&mut settled(&ordered, StripLayout::Stereo), &input, 64),
        1.0e-5,
    );
}

/// The first trim fades the crossovers in and the last one to return fades them out without a step,
/// and the output is the input bit for bit again afterwards.
#[test]
fn crossovers_fade_with_the_trims() {
    let input = sines(300.0, 450.0, 3 * GLIDE_SAMPLES);
    for band_count in [2, 4] {
        let neutral = StripParameters {
            crossovers: TEST_CROSSOVERS,
            band_count,
            ..StripParameters::default()
        };
        let mut processor = settled(&neutral, StripLayout::Stereo);
        let mut output = Vec::new();
        for parameters in [trimmed(band_count), neutral, neutral] {
            processor.shared().set_parameters(&parameters);
            output.extend(render(&mut processor, &input, 100));
        }
        // The sine restarts with every stage at a zero crossing, so the joints step no more than the sine does.
        assert!(largest_step(&output) < 3.0 * largest_step(&input));
        assert_identical(&output[6 * GLIDE_SAMPLES..], &input);
        assert_ne!(output[..input.len()], input[..]);
    }
}

/// A trim or a solo that engages again after neutral bands starts its crossovers from silence,
/// so nothing of the audio from before the pause sounds in digital silence, also not through Delta.
#[test]
fn bands_engage_again_without_old_audio() {
    let audio = noise(37, 3 * GLIDE_SAMPLES);
    let silence = vec![[0.0; 2]; 3 * GLIDE_SAMPLES];
    let mut soloed = [BandParameters::default(); MAX_BANDS];
    soloed[0].solo = true;
    for slope in [CrossoverSlope::Decibels24, CrossoverSlope::Decibels48] {
        for (layout, band_count) in LAYOUTS
            .into_iter()
            .flat_map(|layout| (MIN_BANDS..=MAX_BANDS).map(move |band_count| (layout, band_count)))
        {
            let neutral = StripParameters {
                band_count,
                slope,
                ..StripParameters::default()
            };
            for bands in [TEST_BANDS, soloed] {
                for delta in [false, true] {
                    let engaged = StripParameters { bands, ..neutral };
                    let mut processor = settled(&engaged, layout);
                    let _ = render(&mut processor, &audio, 100);
                    processor.shared().set_parameters(&neutral);
                    let _ = render(&mut processor, &audio, 100);
                    let _ = render(&mut processor, &silence, 100);
                    processor.shared().set_parameters(&StripParameters { delta, ..engaged });
                    assert_eq!(
                        peak(&render(&mut processor, &silence, 100)),
                        0.0,
                        "{layout:?} with {band_count} bands and {slope:?}, Delta {delta}"
                    );
                }
            }
        }
    }
}

/// Changing the band count crossfades between the splits.
#[test]
fn band_count_changes_are_continuous() {
    let input = sines(50.0, 75.0, 12 * GLIDE_SAMPLES);
    let mut processor = settled(&trimmed(2), StripLayout::Stereo);
    let mut output = Vec::new();
    for (stage, block) in input.chunks(3 * GLIDE_SAMPLES).enumerate() {
        processor.shared().set_parameters(&trimmed([2, 4, 3, 2][stage]));
        output.extend(render(&mut processor, block, 100));
    }
    assert!(largest_step(&output) < 4.0 * largest_step(&input));
}

/// A crossover that sweeps across a low sine keeps the sum of nearly neutral bands close to its static magnitude.
/// Filters with a direct form would build up state while their coefficients glide and swell far above the input.
#[test]
fn crossover_glides_do_not_swell() {
    let input = sines(50.0, 50.0, 2 * GLIDE_SAMPLES);
    for band_count in MIN_BANDS..=MAX_BANDS {
        let mut bands = [BandParameters::default(); MAX_BANDS];
        bands[0].side_decibels = 0.01;
        let with_lowest = |lowest| StripParameters {
            crossovers: [lowest, 8000.0, 16_000.0],
            bands,
            band_count,
            ..StripParameters::default()
        };
        let mut processor = settled(&with_lowest(20.0), StripLayout::Stereo);
        let _ = render(&mut processor, &input, 64);
        for stage in 0..8 {
            processor
                .shared()
                .set_parameters(&with_lowest(if stage % 2 == 0 { 2000.0 } else { 20.0 }));
            let output = render(&mut processor, &input, 64);
            assert!(output.iter().flatten().all(|sample| sample.abs() < 0.75));
        }
    }
}

/// A settled Bypass returns the input bit for bit while the crossovers keep running,
/// so releasing it returns to the output of a strip that was never bypassed.
#[test]
fn bypass_keeps_the_crossovers_running() {
    let input = noise(34, 6 * GLIDE_SAMPLES);
    let parameters = trimmed(3);
    let expected = render(&mut settled(&parameters, StripLayout::Stereo), &input, 100);
    let mut processor = settled(
        &StripParameters {
            bypass: true,
            ..parameters
        },
        StripLayout::Stereo,
    );
    let start = 3 * GLIDE_SAMPLES;
    assert_identical(&render(&mut processor, &input[..start], 100), &input[..start]);
    processor.shared().set_parameters(&parameters);
    let output = render(&mut processor, &input[start..], 100);
    assert_identical(&output[GLIDE_SAMPLES..], &expected[start + GLIDE_SAMPLES..]);
}

/// A non-finite input sample does not stay in the filters: the output continues like that of a cleared strip.
#[test]
fn filters_recover_from_non_finite_input() {
    let input = noise(35, 1000);
    let parameters = StripParameters {
        recover_percent: 100.0,
        ..trimmed(4)
    };
    for layout in LAYOUTS {
        let expected = render(&mut settled(&parameters, layout), &input, 64);
        for broken in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut processor = settled(&parameters, layout);
            let _ = render(&mut processor, &input, 64);
            let _ = render(&mut processor, &[[broken, 0.5]], 64);
            assert_identical(&render(&mut processor, &input, 64), &expected);
        }
    }
}

/// A soloed band sees the swapped channels before its polarity, gains and quadrature recovery.
#[test]
fn band_switches_process_only_stereo_inputs() {
    let input = noise(27, 7000);
    let transformed: Vec<_> = input.iter().map(|&[left, right]| [right, -left]).collect();
    for phase_mode in [PhaseMode::Minimum, PhaseMode::Linear] {
        let mut plain = StripParameters {
            phase_mode,
            recover_percent: 100.0,
            width: 0.25,
            mid_decibels: -6.0,
            ..StripParameters::default()
        };
        plain.bands[1].solo = true;
        let mut changed = plain;
        changed.bands[1].swap = true;
        changed.bands[1].invert_right = true;
        for layout in LAYOUTS {
            let output = render(&mut settled(&changed, layout), &input, 127);
            let source = if layout == StripLayout::Stereo {
                &transformed
            } else {
                &input
            };
            let expected = render(&mut settled(&plain, layout), source, 191);
            assert!(peak(&expected) > 0.01);
            assert_close(&output, &expected, 1e-6);
        }
    }
}

/// A switch alone engages the split. Its offset matches a block boundary and clearing it restores the exact dry path.
#[test]
fn band_switches_respect_event_offsets_and_restore_the_neutral_skip() {
    let input = noise(73, 8192);
    for phase_mode in [PhaseMode::Minimum, PhaseMode::Linear] {
        let plain = StripParameters {
            phase_mode,
            delta: true,
            ..StripParameters::default()
        };
        let mut changed = plain;
        changed.bands[1].invert_left = true;
        let mut automated = settled(&plain, StripLayout::Stereo);
        let mut split = settled(&plain, StripLayout::Stereo);
        let _ = render(&mut automated, &input, 64);
        let _ = render(&mut split, &input, 64);
        let mut offsets = shared_offsets(0);
        offsets.bands[1].invert_left = 41;
        automated.shared().set_parameters(&changed);
        let actual = process_block(&mut automated, &offsets, &input[..1200]);
        let mut expected = render(&mut split, &input[..41], 41);
        assert_eq!(peak(&expected), 0.0);
        split.shared().set_parameters(&changed);
        expected.extend(render(&mut split, &input[41..1200], 97));
        assert_identical(&actual, &expected);
        assert!(peak(&actual) > 0.1);
        assert!(peak(&actual[41..45]) < 0.01);
        automated.shared().set_parameters(&plain);
        let cleared = render(&mut automated, &input[..1200], 127);
        assert_eq!(peak(&cleared[GLIDE_SAMPLES..]), 0.0);
    }
}

proptest! {
    #![proptest_config(property_config(32))]

    /// Trims, crossovers, and a band count that change inside a block play the same for any host block split.
    #[test]
    fn block_splits_do_not_change_the_bands(
        band_counts in prop::array::uniform2(MIN_BANDS..=MAX_BANDS),
        crossover in 20.0_f32..20_000.0,
        bypass in any::<bool>(),
        recover_percent in 0.0_f32..200.0,
        change in 0_usize..1000,
        block_frames in 1_usize..700,
        layout in 0_usize..3,
    ) {
        let input = noise(36, 2500);
        let first = trimmed(band_counts[0]);
        let second = StripParameters {
            crossovers: [crossover, 900.0, 7000.0],
            bands: [TEST_BANDS[1], TEST_BANDS[0], BandParameters::default(), TEST_BANDS[2]],
            band_count: band_counts[1],
            recover_percent,
            bypass,
            ..first
        };
        let mut whole = settled(&first, LAYOUTS[layout]);
        whole.shared().set_parameters(&second);
        let expected = process_block(&mut whole, &shared_offsets(change as u32), &input);
        let mut parts = settled(&first, LAYOUTS[layout]);
        let mut output = render(&mut parts, &input[..change], block_frames);
        parts.shared().set_parameters(&second);
        output.extend(render(&mut parts, &input[change..], block_frames));
        assert_identical(&output, &expected);
    }

    /// The bands stay finite and bounded at every sample rate while their crossovers glide anywhere.
    #[test]
    fn bands_are_stable_at_every_rate(
        sample_rate in 8000.0_f64..192_000.0,
        targets in prop::collection::vec(prop::array::uniform3(20.0_f32..=20_000.0), 1..5),
        seed in any::<u64>(),
    ) {
        let input = noise(seed, 1000);
        let mut processor = StripProcessor::new();
        processor.shared().set_parameters(&trimmed(4));
        let _ = processor.prepare(sample_rate, StripLayout::Stereo).expect("prepared strip");
        for crossovers in targets {
            processor.shared().set_parameters(&StripParameters { crossovers, ..trimmed(4) });
            let output = render(&mut processor, &input, 256);
            prop_assert!(output.iter().flatten().all(|sample| sample.abs() < 16.0));
        }
    }
}
