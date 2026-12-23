//! Contracts of the analyzer's tier layouts and of the channel balance on each point.

#[path = "support/properties.rs"]
mod properties;

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use plugin_shared_dsp::{AnalysisLayout, SpatialAnalyzer, SpectralFrameInfo, SpectralPoint, StereoPositionCurve};
use proptest::prelude::*;

use properties::property_config;

/// Sample rate of the tests in hertz.
const SAMPLE_RATE: f32 = 48_000.0;
/// Window length of the single tier at the test sample rate, after which a frame holds only pushed samples.
const SINGLE_TIER_WINDOW: usize = 8192;
/// Samples between frames of the single tier at the test sample rate.
const SINGLE_TIER_HOP: usize = 1024;

/// One analyzed frame with its own copy of the points.
#[derive(Clone, Debug, PartialEq)]
struct Frame {
    /// Audio time of the frame.
    info: SpectralFrameInfo,
    /// Observations of the frame.
    points: Vec<SpectralPoint>,
}

/// Returns a stereo sine with an amplitude per channel and a phase lead of the right channel in radians.
fn sine(length: usize, frequency: f64, [left, right]: [f64; 2], right_phase: f64) -> Vec<[f32; 2]> {
    (0..length)
        .map(|sample| {
            let phase = TAU * frequency * sample as f64 / f64::from(SAMPLE_RATE);
            [
                (phase.sin() * left) as f32,
                ((phase + right_phase).sin() * right) as f32,
            ]
        })
        .collect()
}

/// Returns independent uniform noise with an amplitude per channel, from a multiplicative generator.
fn noise(length: usize, gains: [f32; 2], seed: u32) -> Vec<[f32; 2]> {
    let mut state = u64::from(seed) * 2 + 1;
    (0..length)
        .map(|_| {
            gains.map(|gain| {
                state = state.wrapping_mul(0xd134_2543_de82_ef95).wrapping_add(0x9e37_79b9);
                ((state >> 40) as f32 / 16_777_216.0).mul_add(2.0, -1.0) * gain
            })
        })
        .collect()
}

/// Analyzes audio in chunks and returns every frame.
fn analyze(input: &[[f32; 2]], sample_rate: f32, layout: AnalysisLayout, chunk: usize) -> Vec<Frame> {
    let mut analyzer = SpatialAnalyzer::with_layout(sample_rate, layout).expect("supported rate");
    let mut frames = Vec::new();
    for chunk in input.chunks(chunk) {
        analyzer
            .push_frames(chunk, |points, info| {
                frames.push(Frame {
                    info,
                    points: points.to_vec(),
                });
            })
            .expect("analysis");
    }
    frames
}

/// Returns the strongest point of the newest single-tier frame of audio.
fn single_tier_peak(input: &[[f32; 2]]) -> SpectralPoint {
    let frames = analyze(input, SAMPLE_RATE, AnalysisLayout::SingleTier, input.len());
    strongest(&frames.last().expect("frame").points)
}

/// Returns the point with the most power.
fn strongest(points: &[SpectralPoint]) -> SpectralPoint {
    points
        .iter()
        .copied()
        .max_by(|first, second| first.power().total_cmp(&second.power()))
        .expect("points")
}

/// The single tier reports the whole display range in one frame per hop, at every rate.
#[test]
fn single_tier_covers_the_whole_range_in_one_frame_per_hop() {
    for (sample_rate, scale) in [(44_100.0, 1), (48_000.0, 1), (96_000.0, 2), (192_000.0, 4)] {
        let hop = SINGLE_TIER_HOP * scale;
        let input = noise(hop * 9, [0.5, 0.3], 7);
        let frames = analyze(&input, sample_rate, AnalysisLayout::SingleTier, input.len());
        assert_eq!(frames.len(), 9);
        let spacing = sample_rate / (SINGLE_TIER_WINDOW * scale * 2) as f32;
        for (index, Frame { info, points }) in frames.iter().enumerate() {
            assert_eq!(info.tier_index, 0);
            assert!(info.last_at_time);
            assert!((info.frame_seconds - hop as f64 / f64::from(sample_rate)).abs() < 1.0e-12);
            assert!((info.end_seconds - ((index + 1) * hop) as f64 / f64::from(sample_rate)).abs() < 1.0e-12);
            let first = points.first().expect("lowest point");
            let last = points.last().expect("highest point");
            assert!((20.0..20.0 + spacing).contains(&first.frequency()));
            assert!((20_000.0 - spacing..=20_000.0).contains(&last.frequency()));
            assert!(points.iter().all(|point| (point.spacing() - spacing).abs() < 1.0e-6));
        }
    }
}

/// Chunk sizes and non-finite samples, which count as silence, do not change any single-tier frame.
#[test]
fn single_tier_frames_depend_on_neither_chunks_nor_non_finite_samples() {
    let mut input = noise(SINGLE_TIER_HOP * 9, [0.5, 0.3], 87);
    let mut clean = input.clone();
    for (sample, poison) in [(17, f32::NAN), (1027, f32::INFINITY), (2333, f32::NEG_INFINITY)] {
        input[sample][0] = poison;
        clean[sample][0] = 0.0;
    }
    let expected = analyze(&clean, SAMPLE_RATE, AnalysisLayout::SingleTier, clean.len());
    for chunk in [37, 1023, 1025] {
        assert_eq!(
            analyze(&input, SAMPLE_RATE, AnalysisLayout::SingleTier, chunk),
            expected
        );
    }
}

/// The default constructor analyzes in several resolutions.
#[test]
fn the_default_layout_has_several_resolutions() {
    assert_eq!(AnalysisLayout::default(), AnalysisLayout::MultiResolution);
    let input = noise(4096, [0.5, 0.3], 3);
    let mut analyzer = SpatialAnalyzer::new(SAMPLE_RATE).expect("rate");
    let mut frames = Vec::new();
    analyzer
        .push_frames(&input, |points, info| {
            frames.push(Frame {
                info,
                points: points.to_vec(),
            });
        })
        .expect("analysis");
    assert_eq!(
        frames,
        analyze(&input, SAMPLE_RATE, AnalysisLayout::MultiResolution, input.len())
    );
    assert_eq!(frames.iter().map(|frame| frame.info.tier_index).max(), Some(5));
}

/// A panned sine has the balance of its channel powers in both layouts,
/// and the position that the curve gives the same level difference.
#[test]
fn panned_sines_have_the_balance_of_their_powers() {
    let midpoint_argument = 0.5_f64.atanh();
    let exponent = (0.99_f64.atanh() / midpoint_argument).log(32.0_f64 / 12.0);
    let scale = 12.0 / midpoint_argument.powf(1.0 / exponent);
    for difference in [0.0, 6.0, 12.0, 20.0, 32.0] {
        let quieter = 0.5 * 10.0_f64.powf(-difference / 20.0);
        let power_ratio = 10.0_f64.powf(-difference / 10.0);
        let balance = (1.0 - power_ratio) / (1.0 + power_ratio);
        let share = (difference / scale).powf(exponent).tanh();
        for (gains, sign) in [([0.5, quieter], 1.0), ([quieter, 0.5], -1.0)] {
            let expected_balance = sign * balance;
            let expected_position = (sign * share).mul_add(-0.5, 0.5);
            let input = sine(SINGLE_TIER_WINDOW, 1000.0, gains, 0.0);
            let multi = analyze(&input, SAMPLE_RATE, AnalysisLayout::MultiResolution, input.len());
            let mids = multi
                .iter()
                .rev()
                .find(|frame| frame.info.tier_index == 4)
                .expect("mids");
            for peak in [single_tier_peak(&input), strongest(&mids.points)] {
                assert!((peak.reassigned_frequency() - 1000.0).abs() < 0.5);
                assert!(
                    (f64::from(peak.balance()) - expected_balance).abs() < 1.0e-4,
                    "{difference} dB"
                );
                assert!(
                    (f64::from(peak.position()) - expected_position).abs() < 1.0e-3,
                    "{difference} dB"
                );
            }
        }
    }
}

/// Content in one channel has a balance of one or minus one at any frequency of the single tier,
/// and equal levels have none, whatever their phase, which only the coherence tells apart.
#[test]
fn hard_panned_and_centred_sines_have_their_balance() {
    for frequency in [40.0, 1000.0, 12_000.0] {
        let left = single_tier_peak(&sine(SINGLE_TIER_WINDOW, frequency, [0.5, 0.0], 0.0));
        assert!((f64::from(left.frequency()) - frequency).abs() < 3.0);
        assert!((left.balance() - 1.0).abs() < 1.0e-6);
        let right = single_tier_peak(&sine(SINGLE_TIER_WINDOW, frequency, [0.0, 0.5], 0.0));
        assert!((right.balance() + 1.0).abs() < 1.0e-6);
        for (phase, coherence) in [(0.0, 1.0), (FRAC_PI_2, 0.0), (PI, -1.0)] {
            let centred = single_tier_peak(&sine(SINGLE_TIER_WINDOW, frequency, [0.5, 0.5], phase));
            assert!(centred.balance().abs() < 0.01);
            assert!(
                (centred.coherence() - coherence).abs() < 0.01,
                "{frequency} Hz, {phase}"
            );
        }
    }
}

/// The balance ignores the display curve that shapes the position.
#[test]
fn the_position_curve_does_not_change_the_balance() {
    let input = noise(SINGLE_TIER_HOP, [0.5, 0.2], 11);
    let balances = |curve: StereoPositionCurve| {
        let mut analyzer = SpatialAnalyzer::with_layout(SAMPLE_RATE, AnalysisLayout::SingleTier).expect("rate");
        analyzer.set_position_curve(curve);
        let mut points = Vec::new();
        analyzer.push(&input, &mut points).expect("analysis");
        points.iter().map(|point| point.balance().to_bits()).collect::<Vec<_>>()
    };
    let default = balances(StereoPositionCurve::default());
    assert_ne!(default, [] as [u32; 0]);
    assert_eq!(default, balances(StereoPositionCurve::new(5.0, 50.0).expect("curve")));
}

/// A supplied observation is balanced until it gets another balance, which must lie between the channels.
#[test]
fn supplied_points_validate_their_balance() {
    let point = SpectralPoint::new(1000.0, 1000.0, 10.0, 0.5, 1.0, 1.0).expect("point");
    assert_eq!(point.balance().to_bits(), 0.0_f32.to_bits());
    for balance in [-1.0, -0.25, 1.0] {
        let balanced = point.with_balance(balance).expect("valid balance");
        assert_eq!(balanced.balance().to_bits(), balance.to_bits());
        assert_eq!(balanced.with_balance(0.0), Some(point));
    }
    for balance in [-1.001, 1.001, f32::NAN, f32::INFINITY] {
        assert!(point.with_balance(balance).is_none());
    }
}

proptest! {
    #![proptest_config(property_config(6))]

    /// The point powers of white noise sum to its power, whatever the gain of each channel.
    ///
    /// A full-scale sine of power one has a mean square of one half, the zero padding gives two bins per native bin,
    /// and the Hann window has a noise bandwidth of 1.5 bins,
    /// so the powers sum to six times the mean squares over the reported part of the spectrum.
    #[test]
    fn single_tier_powers_sum_to_the_power_of_white_noise(
        gains in prop::array::uniform2(0.001_f32..=1.0),
        seed in any::<u32>(),
    ) {
        const AVERAGED_FRAMES: usize = 50;
        let input = noise(SINGLE_TIER_WINDOW + (AVERAGED_FRAMES - 1) * SINGLE_TIER_HOP, gains, seed);
        let frames = analyze(&input, SAMPLE_RATE, AnalysisLayout::SingleTier, input.len());
        let full: Vec<_> = frames.iter().skip(SINGLE_TIER_WINDOW / SINGLE_TIER_HOP - 1).collect();
        prop_assert_eq!(full.len(), AVERAGED_FRAMES);
        let measured = full
            .iter()
            .flat_map(|frame| &frame.points)
            .map(|point| f64::from(point.power()))
            .sum::<f64>() / AVERAGED_FRAMES as f64;
        let mean_squares = input.iter().flatten().map(|&sample| f64::from(sample).powi(2)).sum::<f64>() / input.len() as f64;
        let expected = 6.0 * mean_squares * 19_980.0 / 24_000.0;
        prop_assert!((measured - expected).abs() <= expected * 0.05, "{measured} vs {expected}");
    }
}
