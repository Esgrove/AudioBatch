//! The Mid/Side history: its readings, its clock, its gaps, and its bins.

use ms_control_dsp::scope::{HISTORY_BUCKET_SECONDS, HISTORY_SPAN_CHOICES, HistoryBucket, ScopeHistory};

use crate::support::{SAMPLE_RATE, sine};

/// Samples of one bucket at the test sample rate.
const BUCKET_SAMPLES: usize = 2400;

/// Follows a signal.
fn follow(history: &mut ScopeHistory, signal: &[[f32; 2]]) {
    for &frame in signal {
        history.follow(frame);
    }
}

/// Returns the history of a signal from its start.
fn history_of(signal: &[[f32; 2]]) -> ScopeHistory {
    let mut history = ScopeHistory::new(SAMPLE_RATE);
    follow(&mut history, signal);
    history
}

/// Returns a sine of whole cycles in each bucket.
fn tone(amplitudes: [f64; 2], buckets: usize) -> Vec<[f32; 2]> {
    sine(1000.0, amplitudes, SAMPLE_RATE, buckets * BUCKET_SAMPLES)
}

/// Returns the finished buckets.
fn buckets(history: &ScopeHistory) -> Vec<HistoryBucket> {
    history.buckets().copied().collect()
}

/// Asserts that a reading is the level of an amplitude in dBFS.
#[track_caller]
fn assert_level(reading: Option<f32>, amplitude: f32) {
    let level = 20.0 * amplitude.log10();
    assert!(reading.is_some_and(|reading| (reading - level).abs() < 1.0e-3));
}

/// Every bucket reads the peaks of Mid and Side in dBFS and the correlation of its own samples.
#[test]
fn buckets_read_their_samples() {
    let mut history = history_of(&tone([0.5, 0.25], 2));
    follow(&mut history, &tone([0.5, -0.5], 2));
    let read = buckets(&history);
    assert_eq!(read.iter().map(|bucket| bucket.index).collect::<Vec<_>>(), [0, 1, 2, 3]);
    for bucket in &read[..2] {
        assert_level(bucket.readings.mid_peak, 0.375_f32);
        assert_level(bucket.readings.side_peak, 0.125_f32);
        assert!((bucket.readings.correlation.expect("a correlation reading") - 1.0).abs() < 1.0e-6);
    }
    for bucket in &read[2..] {
        assert_eq!(bucket.readings.mid_peak, None);
        assert_level(bucket.readings.side_peak, 0.5_f32);
        assert!((bucket.readings.correlation.expect("a correlation reading") + 1.0).abs() < 1.0e-6);
    }
    let single = buckets(&history_of(&tone([0.5, 0.0], 1)));
    assert_eq!(single[0].readings.correlation, None);
    assert_eq!(single[0].readings.mid_peak, single[0].readings.side_peak);
}

/// The center frequency enters the buckets that finish after it, and an invalid one is unavailable.
#[test]
fn the_center_frequency_is_optional() {
    let mut history = history_of(&tone([0.5; 2], 1));
    for frequency in [Some(440.0), Some(f32::NAN), None] {
        history.set_center_frequency(frequency);
        follow(&mut history, &tone([0.5; 2], 1));
    }
    let frequencies: Vec<_> = history
        .buckets()
        .map(|bucket| bucket.readings.center_frequency)
        .collect();
    assert_eq!(frequencies, [None, Some(440.0), None, None]);
}

/// Silence leaves a gap even with a center frequency, and a bin after it is marked.
#[test]
fn silence_leaves_a_gap() {
    let mut history = history_of(&tone([0.5; 2], 3));
    history.set_center_frequency(Some(1000.0));
    follow(&mut history, &vec![[0.0; 2]; 2 * BUCKET_SAMPLES]);
    follow(&mut history, &tone([0.25; 2], 2));
    let indices: Vec<_> = history.buckets().map(|bucket| bucket.index).collect();
    assert_eq!(indices, [0, 1, 2, 5, 6]);
    let gaps: Vec<_> = history.bins(5.0, 1000).iter().map(|bin| bin.after_gap).collect();
    assert_eq!(gaps, [false, false, false, true, false]);
    // One column spans every bucket, and the gap still separates the two stretches.
    let wide = history.bins(5.0, 1);
    assert_eq!(wide.iter().map(|bin| bin.after_gap).collect::<Vec<_>>(), [false, true]);
}

/// Samples that are not finite take their time and enter no measurement.
#[test]
fn invalid_samples_only_take_time() {
    let mut signal = tone([0.5, 0.25], 1);
    let expected = buckets(&history_of(&signal))[0].readings;
    for frame in signal.iter_mut().skip(1).step_by(BUCKET_SAMPLES / 2) {
        *frame = [f32::NAN, f32::INFINITY];
    }
    let history = history_of(&signal);
    let read = buckets(&history)[0].readings;
    assert_eq!(read.mid_peak, expected.mid_peak);
    assert!((read.correlation.expect("a correlation reading") - 1.0).abs() < 1.0e-6);
    assert!((history.now_seconds() - HISTORY_BUCKET_SECONDS).abs() < 1.0e-12);
    let invalid = history_of(&vec![[f32::NAN; 2]; BUCKET_SAMPLES]);
    assert_eq!(invalid.buckets().len(), 0);
    assert!((invalid.now_seconds() - HISTORY_BUCKET_SECONDS).abs() < 1.0e-12);
}

/// Clearing forgets the readings, the partial bucket, and the center frequency, and restarts the clock.
#[test]
fn clearing_starts_again() {
    let mut history = history_of(&tone([1.0; 2], 2));
    history.set_center_frequency(Some(100.0));
    follow(&mut history, &[[1.0; 2]; 100]);
    history.clear();
    assert_eq!(history.buckets().len(), 0);
    assert_eq!(history.now_seconds().to_bits(), 0.0_f64.to_bits());
    let signal = tone([0.1, 0.2], 2);
    follow(&mut history, &signal);
    assert_eq!(buckets(&history), buckets(&history_of(&signal)));
}

/// Buckets keep their length in seconds at a sample rate where it is no whole number of samples,
/// and only those of the longest span remain, also while silence passes.
#[test]
fn old_buckets_expire() {
    let sample_rate = 11_025.0;
    let mut history = ScopeHistory::new(sample_rate);
    for _ in 0..(70.0 * sample_rate) as usize {
        history.follow([0.5; 2]);
    }
    let first = history.buckets().next().expect("a bucket");
    let last = history.buckets().next_back().expect("a bucket");
    assert_eq!(last.index, 1399);
    assert!((first.start_seconds() - 10.0).abs() <= HISTORY_BUCKET_SECONDS);
    assert!(history.buckets().len() <= 1201);
    for _ in 0..(30.0 * sample_rate) as usize {
        history.follow([0.0; 2]);
    }
    assert!(history.buckets().next().expect("a bucket").start_seconds() > 39.9);
    for _ in 0..(31.0 * sample_rate) as usize {
        history.follow([0.0; 2]);
    }
    assert_eq!(history.buckets().len(), 0);
}

/// Bins merge the buckets of whole columns, stay fixed on the clock while time advances, and hold every bucket once.
#[test]
fn bins_are_fixed_on_the_clock() {
    let mut history = ScopeHistory::new(SAMPLE_RATE);
    for bucket in 0..100 {
        let amplitude = f64::from(bucket % 7 + 1) * 0.1;
        follow(&mut history, &tone([amplitude; 2], 1));
    }
    let bins = history.bins(5.0, 20);
    assert_eq!(bins.len(), 20);
    for (index, bin) in bins.iter().enumerate() {
        // A column covers a quarter of a second, which is five buckets.
        assert!((bin.start_seconds / 0.25 - index as f64).abs() < 1.0e-9);
        assert!((bin.end_seconds - bin.start_seconds - 0.25).abs() < 1.0e-9);
        let peaks: Vec<_> = buckets(&history)[index * 5..index * 5 + 5]
            .iter()
            .filter_map(|bucket| bucket.readings.mid_peak)
            .collect();
        let range = bin.readings.mid_peak.expect("a Mid peak");
        assert_eq!(range.minimum, peaks.iter().copied().fold(f32::INFINITY, f32::min));
        assert_eq!(range.maximum, peaks.iter().copied().fold(f32::NEG_INFINITY, f32::max));
        assert_eq!(Some(&range.last), peaks.last());
        assert_eq!(bin.readings.side_peak, None);
    }
    follow(&mut history, &tone([0.5; 2], 2));
    let later = history.bins(5.0, 20);
    assert_eq!(later[1..19], bins[1..19]);
    for span in HISTORY_SPAN_CHOICES {
        assert_eq!(history.bins(span, 0).len(), 0);
    }
    assert_eq!(history.bins(f64::NAN, 10).len(), 0);
}
