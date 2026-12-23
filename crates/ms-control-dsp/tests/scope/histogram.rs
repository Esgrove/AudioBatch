//! The position histogram of analyzed sines: their places, levels, and colors, and the average over the persistence.

use ms_control_dsp::scope::{HISTOGRAM_BIN_COUNT, HistogramBin, ScopeHistogram};
use plugin_shared_dsp::{AnalysisLayout, SpatialAnalyzer, SpectralPoint};
use proptest::prelude::*;

use crate::support::{SAMPLE_RATE, property_config, sine};

/// Samples of each analyzed signal, two windows of the single tier, so the last frame holds only the signal.
const SIGNAL_SAMPLES: usize = 16_384;
/// Place of the center.
const CENTER: usize = HISTOGRAM_BIN_COUNT / 2;

/// Returns the points of the last analyzed frame of a sine with an amplitude for each channel.
fn sine_frame(amplitudes: [f64; 2], frequency: f64) -> Vec<SpectralPoint> {
    let mut analyzer =
        SpatialAnalyzer::with_layout(SAMPLE_RATE as f32, AnalysisLayout::SingleTier).expect("a supported sample rate");
    let mut latest = Vec::new();
    analyzer
        .push_frames(
            &sine(frequency, amplitudes, SAMPLE_RATE, SIGNAL_SAMPLES),
            |points, _| latest = points.to_vec(),
        )
        .expect("an analyzed signal");
    latest
}

/// Returns the settled places of one repeated frame.
fn settled(points: &[SpectralPoint]) -> [HistogramBin; HISTOGRAM_BIN_COUNT] {
    let mut histogram = ScopeHistogram::default();
    // One step much longer than the persistence reaches the average.
    histogram.add_frame(points, 100.0);
    histogram.bins()
}

/// Returns the index of the highest place.
fn highest_place(bins: &[HistogramBin]) -> usize {
    let highest = bins
        .iter()
        .enumerate()
        .max_by(|(_, first), (_, second)| first.power.total_cmp(&second.power));
    highest.expect("places").0
}

/// Returns the highest power of a histogram.
fn peak(histogram: &ScopeHistogram) -> f32 {
    histogram.bins().iter().map(|bin| bin.power).fold(0.0, f32::max)
}

/// Full left is the first place, the center the middle one, and full right the last one.
#[test]
fn a_sine_peaks_at_its_place() {
    for (amplitudes, place) in [
        ([0.25, 0.0], 0),
        ([0.25, 0.25], CENTER),
        ([0.25, -0.25], CENTER),
        ([0.0, 0.25], HISTOGRAM_BIN_COUNT - 1),
    ] {
        assert_eq!(highest_place(&settled(&sine_frame(amplitudes, 1500.0))), place);
    }
    let panned = highest_place(&settled(&sine_frame([0.25, 0.125], 1500.0)));
    assert!((1..CENTER).contains(&panned), "{panned}");
}

/// A sine in one channel reads its peak level, wherever its frequency lies between the transform bins.
#[test]
fn a_sine_reads_its_level() {
    for decibels in [0.0, -12.0, -40.0] {
        for frequency in [1500.0, 997.0] {
            let bins = settled(&sine_frame([10.0_f64.powf(decibels * 0.05), 0.0], frequency));
            let level = 10.0 * f64::from(bins[0].power).log10();
            assert!((level - decibels).abs() < 0.05, "{level} is not {decibels}");
            assert!((f64::from(bins[0].frequency) - frequency).abs() < 2.0);
        }
    }
}

/// The coherence tells in-phase from anti-phase content in the center.
#[test]
fn the_center_reads_its_phase() {
    for (right, coherence) in [(0.25, 1.0), (-0.25, -1.0)] {
        let bins = settled(&sine_frame([0.25, right], 1500.0));
        assert!((bins[CENTER].coherence - coherence).abs() < 1.0e-3);
    }
}

/// After one persistence the level has fallen by the factor e, and as much of a new level is reached.
#[test]
fn the_average_follows_the_persistence() {
    let points = sine_frame([0.25; 2], 1500.0);
    let settled = settled(&points).iter().map(|bin| bin.power).fold(0.0, f32::max);
    let fallen = (-1.0_f32).exp();
    for persistence in [0.05, 0.3, 3.0] {
        let mut histogram = ScopeHistogram::default();
        histogram.set_persistence(persistence);
        histogram.add_frame(&points, persistence);
        let reached = peak(&histogram);
        assert!((reached / settled - (1.0 - fallen)).abs() < 1.0e-4);
        histogram.decay(persistence);
        assert!((peak(&histogram) / reached - fallen).abs() < 1.0e-4);
        // A silent frame fades like the time it covers.
        histogram.add_frame(&[], persistence);
        assert!(fallen.mul_add(-fallen, peak(&histogram) / reached).abs() < 1.0e-4);
        histogram.clear();
        assert_eq!(histogram.bins(), [HistogramBin::default(); HISTOGRAM_BIN_COUNT]);
    }
}

prop_compose! {
    /// Returns any audible analyzed bin.
    fn points()(
        frequency in 20.0_f32..20_000.0,
        position in 0.0_f32..=1.0,
        power in 1.0e-3_f32..2.0,
        coherence in -1.0_f32..=1.0,
    ) -> SpectralPoint {
        SpectralPoint::new(frequency, frequency, 1.0, position, power, coherence).expect("a valid bin")
    }
}

proptest! {
    #![proptest_config(property_config(256))]

    /// Any content gives finite readings inside the ranges of its points, on both edges and everywhere between.
    #[test]
    fn readings_stay_within_their_content(points in prop::collection::vec(points(), 1..20)) {
        let frequencies = || points.iter().map(|point| point.frequency());
        let lowest = frequencies().fold(f32::INFINITY, f32::min);
        let highest = frequencies().fold(0.0, f32::max);
        let total: f32 = points.iter().map(|point| point.power()).sum();
        let mut sum = 0.0;
        for bin in settled(&points) {
            prop_assert!(bin.power.is_finite() && bin.power >= 0.0);
            prop_assert!(bin.coherence.abs() <= 1.0 + 1.0e-5);
            if bin.power > 0.0 {
                prop_assert!((lowest * 0.9999..=highest * 1.0001).contains(&bin.frequency));
            }
            sum += bin.power;
        }
        prop_assert!(sum > 0.0 && sum <= total * 2.0);
    }
}
