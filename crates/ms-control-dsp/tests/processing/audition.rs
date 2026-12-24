//! Delta, Mono, and the band solos.

use ms_control_dsp::{BandParameters, Listen, MAX_BANDS, MIN_BANDS, PanLaw, StripLayout, StripParameters};
use proptest::prelude::*;

use crate::support::{
    GLIDE_SAMPLES, LAYOUTS, assert_close, assert_identical, largest_step, noise, peak, process_block, property_config,
    render, settled, shared_offsets, sines,
};

/// Layouts with different processing. Mono to stereo is stereo processing of identical channels.
const DISTINCT_LAYOUTS: [StripLayout; 2] = [StripLayout::Mono, StripLayout::Stereo];

/// Returns parameters that change every band, with recovery active in the narrowed ones.
fn active(band_count: usize) -> StripParameters {
    StripParameters {
        mid_decibels: 1.5,
        side_decibels: -3.0,
        width: 0.7,
        recover_percent: 100.0,
        crossovers: [300.0, 4000.0, 12_000.0],
        bands: [
            BandParameters {
                mid_decibels: -6.0,
                side_decibels: 1.5,
                width: 1.0,
                solo: false,
                swap: false,
                invert_left: false,
                invert_right: false,
            },
            BandParameters {
                mid_decibels: 3.5,
                side_decibels: -4.5,
                width: 0.5,
                solo: false,
                swap: false,
                invert_left: false,
                invert_right: false,
            },
            BandParameters {
                mid_decibels: -2.0,
                side_decibels: 3.0,
                width: 1.5,
                solo: false,
                swap: false,
                invert_left: false,
                invert_right: false,
            },
            BandParameters {
                mid_decibels: 2.5,
                side_decibels: -3.0,
                width: 0.8,
                solo: false,
                swap: false,
                invert_left: false,
                invert_right: false,
            },
        ],
        band_count,
        ..StripParameters::default()
    }
}

/// Returns neutral parameters of a band count.
fn neutral(band_count: usize) -> StripParameters {
    StripParameters {
        crossovers: [300.0, 4000.0, 12_000.0],
        band_count,
        ..StripParameters::default()
    }
}

/// Solos the bands of a bit mask.
fn with_solos(mut parameters: StripParameters, mask: usize) -> StripParameters {
    for (index, band) in parameters.bands.iter_mut().enumerate() {
        band.solo = mask >> index & 1 == 1;
    }
    parameters
}

/// Turns Mid and Side of every band outside a bit mask off.
fn with_only_bands(mut parameters: StripParameters, mask: usize) -> StripParameters {
    for (index, band) in parameters.bands.iter_mut().enumerate() {
        if mask >> index & 1 == 0 {
            band.mid_decibels = -60.0;
            band.side_decibels = -60.0;
        }
    }
    parameters
}

/// Renders a signal through a strip that is settled at the parameters.
fn render_settled(parameters: &StripParameters, layout: StripLayout, input: &[[f32; 2]]) -> Vec<[f32; 2]> {
    render(&mut settled(parameters, layout), input, 256)
}

/// Delta of a neutral strip is exactly silent for every layout and band count, through its switch and through Listen.
#[test]
fn delta_of_a_neutral_strip_is_silent() {
    let input = noise(50, 500);
    for layout in LAYOUTS {
        for band_count in MIN_BANDS..=MAX_BANDS {
            for (delta, listen) in [(true, Listen::Stereo), (false, Listen::Delta), (true, Listen::Side)] {
                let parameters = StripParameters {
                    delta,
                    listen,
                    ..neutral(band_count)
                };
                assert!(
                    render_settled(&parameters, layout, &input)
                        .iter()
                        .flatten()
                        .all(|&sample| sample == 0.0)
                );
            }
        }
    }
}

/// Delta stays silent when only the filters act: with recovery that finds no removed Side,
/// and with a split whose only trimmed band belongs to a signal without content there.
#[test]
fn delta_leaves_out_the_phase_of_the_filters() {
    let input = noise(51, 2000);
    let recovering = StripParameters {
        recover_percent: 100.0,
        delta: true,
        ..neutral(2)
    };
    let output = render_settled(&recovering, StripLayout::Stereo, &input);
    assert!(peak(&output) < 1.0e-6);
    // Identical channels have no Side, so its trim changes nothing while it engages the crossovers.
    let identical: Vec<_> = input.iter().map(|frame| [frame[0]; 2]).collect();
    for band_count in MIN_BANDS..=MAX_BANDS {
        let mut parameters = StripParameters {
            delta: true,
            ..neutral(band_count)
        };
        parameters.bands[0].side_decibels = -20.0;
        let output = render_settled(&parameters, StripLayout::Stereo, &identical);
        assert!(peak(&output) < 1.0e-6);
    }
}

/// Delta plays the difference to the input that the matrix makes, here half of Mid on both channels.
#[test]
fn delta_plays_what_the_processing_changes() {
    let input = noise(52, 500);
    let half = 20.0 * 0.5_f32.log10();
    let parameters = StripParameters {
        mid_decibels: half,
        delta: true,
        ..StripParameters::default()
    };
    let expected: Vec<_> = input.iter().map(|&[left, right]| [-0.25 * (left + right); 2]).collect();
    assert_close(
        &render_settled(&parameters, StripLayout::Stereo, &input),
        &expected,
        1.0e-6,
    );
}

/// The output is the sum of its Delta and the unprocessed signal behind the same filters,
/// which a strip whose gains are neutral but whose filters run gives without Delta.
#[test]
fn delta_and_the_reference_sum_to_the_output() {
    let input = noise(53, 2000);
    let processed = StripParameters {
        swap: true,
        pan_percent: -30.0,
        pan_law: PanLaw::Balance,
        ..active(3)
    };
    let whole = render_settled(&processed, StripLayout::Stereo, &input);
    let delta = render_settled(
        &StripParameters {
            delta: true,
            ..processed
        },
        StripLayout::Stereo,
        &input,
    );
    // Soloing nothing but a barely trimmed band keeps both the crossovers and the allpass paths engaged.
    let mut unprocessed = StripParameters {
        recover_percent: 100.0,
        ..neutral(3)
    };
    unprocessed.bands[0].mid_decibels = 0.0051;
    let reference = render_settled(&unprocessed, StripLayout::Stereo, &input);
    let sum: Vec<_> = delta
        .iter()
        .zip(&reference)
        .map(|(delta, reference)| [delta[0] + reference[0], delta[1] + reference[1]])
        .collect();
    assert_close(&sum, &whole, 1.0e-3);
}

/// Mono folds the final output equally into both channels, after Listen, and also folds the bypassed input.
/// It changes nothing of a mono output.
#[test]
fn mono_folds_the_final_output() {
    let input = noise(54, 1000);
    for parameters in [
        active(2),
        StripParameters {
            bypass: true,
            ..active(2)
        },
        StripParameters::default(),
    ] {
        let expected: Vec<_> = render_settled(&parameters, StripLayout::Stereo, &input)
            .into_iter()
            .map(|[left, right]| [left.midpoint(right); 2])
            .collect();
        let folded = StripParameters {
            mono: true,
            ..parameters
        };
        assert_identical(&render_settled(&folded, StripLayout::Stereo, &input), &expected);
        assert_identical(
            &render_settled(&folded, StripLayout::Mono, &input),
            &render_settled(&parameters, StripLayout::Mono, &input),
        );
    }
}

/// Soloed bands play what turning the other bands off plays. Soloing every band plays all of them,
/// and the solo of a band above the count does nothing.
#[test]
fn solos_play_only_the_soloed_bands() {
    let input = noise(55, 1000);
    for band_count in MIN_BANDS..=MAX_BANDS {
        let every = (1 << band_count) - 1;
        let base = active(band_count);
        for layout in DISTINCT_LAYOUTS {
            let whole = render_settled(&base, layout, &input);
            for mask in 1..every {
                let soloed = render_settled(&with_solos(base, mask), layout, &input);
                assert_close(
                    &soloed,
                    &render_settled(&with_only_bands(base, mask), layout, &input),
                    1.0e-6,
                );
                assert_ne!(soloed, whole);
            }
            assert_identical(&render_settled(&with_solos(base, every), layout, &input), &whole);
            assert_identical(
                &render_settled(&with_solos(base, 0b1111 & !every), layout, &input),
                &whole,
            );
        }
    }
}

/// A solo engages the crossovers of neutral bands, and the solos of all bands leave the input untouched.
#[test]
fn solos_split_neutral_bands() {
    let input = noise(56, 1000);
    let mut sum = vec![[0.0_f32; 2]; input.len()];
    for band in 0..3 {
        let soloed = render_settled(&with_solos(neutral(3), 1 << band), StripLayout::Stereo, &input);
        for (sum, frame) in sum.iter_mut().zip(soloed) {
            *sum = [sum[0] + frame[0], sum[1] + frame[1]];
        }
    }
    let mut engaged = neutral(3);
    engaged.bands[0].mid_decibels = 0.0051;
    assert_close(&sum, &render_settled(&engaged, StripLayout::Stereo, &input), 1.0e-3);
    let all = with_solos(neutral(3), 0b111);
    assert_identical(&render_settled(&all, StripLayout::Stereo, &input), &input);
}

/// With solos, Delta subtracts only the heard bands of the input.
/// Neutral bands are silent, and the Deltas of the bands soloed one by one sum to the Delta of all of them.
#[test]
fn delta_subtracts_only_the_soloed_bands() {
    let input = noise(57, 1000);
    for band_count in MIN_BANDS..=MAX_BANDS {
        let changed = StripParameters {
            swap: true,
            invert_left: true,
            delta: true,
            ..active(band_count)
        };
        for layout in DISTINCT_LAYOUTS {
            let whole = render_settled(&changed, layout, &input);
            let mut sum = vec![[0.0_f32; 2]; input.len()];
            for band in 0..band_count {
                let silent = with_solos(
                    StripParameters {
                        delta: true,
                        ..neutral(band_count)
                    },
                    1 << band,
                );
                assert!(peak(&render_settled(&silent, layout, &input)) < 1.0e-6);
                for (sum, frame) in sum
                    .iter_mut()
                    .zip(render_settled(&with_solos(changed, 1 << band), layout, &input))
                {
                    *sum = [sum[0] + frame[0], sum[1] + frame[1]];
                }
            }
            assert_close(&sum, &whole, 1.0e-5);
        }
    }
}

/// Every audition control fades in and out without a step.
#[test]
fn audition_controls_glide() {
    let input = sines(300.0, 450.0, 2 * GLIDE_SAMPLES);
    let base = active(3);
    let auditions = [
        StripParameters { delta: true, ..base },
        StripParameters { mono: true, ..base },
        StripParameters {
            listen: Listen::Delta,
            ..base
        },
        with_solos(base, 0b010),
    ];
    for audition in auditions {
        let mut processor = settled(&base, StripLayout::Stereo);
        let mut output = render(&mut processor, &input, 100);
        for parameters in [audition, base] {
            processor.shared().set_parameters(&parameters);
            output.extend(render(&mut processor, &input, 100));
        }
        assert!(largest_step(&output[GLIDE_SAMPLES..]) < 4.0 * largest_step(&input));
    }
}

proptest! {
    #![proptest_config(property_config(32))]

    /// Any audition change at any sample gives the same output for any host block split.
    #[test]
    fn block_splits_do_not_change_auditions(
        masks in prop::array::uniform2(0_usize..16),
        switches in any::<[bool; 4]>(),
        listen in 0_usize..4,
        change in 0_usize..1000,
        block_frames in 1_usize..700,
        layout in 0_usize..3,
    ) {
        let input = noise(58, 2500);
        let first = StripParameters { delta: switches[0], mono: switches[1], ..with_solos(active(3), masks[0]) };
        let second = StripParameters {
            delta: switches[2],
            mono: switches[3],
            listen: Listen::from_index(listen),
            ..with_solos(active(4), masks[1])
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
}
