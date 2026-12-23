//! The Mid/Side history of the scope and the center frequency of an analyzed frame.

use std::collections::VecDeque;

use plugin_shared_dsp::SpectralPoint;

use super::moments::ChannelMoments;

/// Selectable spans of the history in seconds, from the shortest to the longest.
pub const HISTORY_SPAN_CHOICES: [f64; 4] = [5.0, 10.0, 30.0, 60.0];
/// History span of new settings in seconds.
pub const DEFAULT_HISTORY_SECONDS: f64 = 10.0;
/// Duration of one bucket in seconds, short enough that the shortest span keeps a smooth trace.
pub const HISTORY_BUCKET_SECONDS: f64 = 0.05;

/// Longest selectable span in seconds, which bounds the retained history.
const MAX_HISTORY_SECONDS: f64 = 60.0;
/// Number of buckets that the longest span overlaps at most, with a partial one at its trailing edge.
const RETAINED_BUCKETS: usize = 1201;

/// One value for each quantity that the history follows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HistoryReadings<Value> {
    /// Peak of Mid in dBFS.
    pub mid_peak: Value,
    /// Peak of Side in dBFS.
    pub side_peak: Value,
    /// Correlation of the channels from minus one to one.
    pub correlation: Value,
    /// Center frequency of the spectrum in hertz.
    pub center_frequency: Value,
}

/// Readings of one finished stretch of the history clock. An unavailable reading is nothing instead of zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HistoryBucket {
    /// Number of the bucket since the start of the clock.
    pub index: u64,
    /// Readings of the bucket.
    pub readings: HistoryReadings<Option<f32>>,
}

/// The values of one reading over a stretch of the history.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HistoryRange {
    /// Lowest value.
    pub minimum: f32,
    /// Highest value.
    pub maximum: f32,
    /// Most recent value.
    pub last: f32,
}

/// Readings of the buckets that share one stretch of a graph, which is at least one of its columns wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HistoryBin {
    /// Start of the bin on the history clock in seconds.
    pub start_seconds: f64,
    /// End of the bin on the history clock in seconds.
    pub end_seconds: f64,
    /// Whether the bin follows a gap in time, so traces do not join across it.
    pub after_gap: bool,
    /// Each reading over the bin.
    pub readings: HistoryReadings<Option<HistoryRange>>,
}

/// Measures the samples in buckets on a clock of its own, which counts audio time.
///
/// A bucket enters the history once, when its last sample arrives,
/// so the history does not depend on how the signal is split into blocks.
#[derive(Clone, Debug)]
pub struct ScopeHistory {
    /// Measurements since the last finished bucket.
    unfinished: BucketMeasurement,
    /// Finished buckets from the oldest.
    buckets: VecDeque<HistoryBucket>,
    /// Latest center frequency in hertz.
    center_frequency: Option<f32>,
    /// Number of the unfinished bucket.
    bucket_index: u64,
    /// Samples since the start of the clock.
    elapsed_samples: u64,
    /// Sample rate in hertz.
    sample_rate: f64,
}

/// Measurements of the samples of one unfinished bucket.
#[derive(Clone, Copy, Debug, Default)]
struct BucketMeasurement {
    /// Equally weighted moments of the finite samples.
    moments: ChannelMoments,
    /// Largest magnitude of Mid.
    mid_peak: f64,
    /// Largest magnitude of Side.
    side_peak: f64,
    /// Number of finite samples.
    sample_count: u32,
}

/// Number of a bucket and of the bin that it falls into.
#[derive(Clone, Copy)]
struct PlacedBucket {
    /// Number of the bucket.
    bucket: u64,
    /// Whole number of the bin.
    bin: f64,
}

impl HistoryReadings<Option<HistoryRange>> {
    /// Folds a later bucket into the ranges. An unavailable reading changes nothing.
    fn merge(&mut self, later: &HistoryReadings<Option<f32>>) {
        for (range, value) in [
            (&mut self.mid_peak, later.mid_peak),
            (&mut self.side_peak, later.side_peak),
            (&mut self.correlation, later.correlation),
            (&mut self.center_frequency, later.center_frequency),
        ] {
            let Some(value) = value else {
                continue;
            };
            *range = Some(range.map_or(
                HistoryRange {
                    minimum: value,
                    maximum: value,
                    last: value,
                },
                |range| HistoryRange {
                    minimum: range.minimum.min(value),
                    maximum: range.maximum.max(value),
                    last: value,
                },
            ));
        }
    }
}

impl HistoryBucket {
    /// Returns the start of the bucket on the history clock in seconds.
    #[must_use]
    pub fn start_seconds(&self) -> f64 {
        self.index as f64 * HISTORY_BUCKET_SECONDS
    }

    /// Returns whether the bucket ends after a time on the history clock.
    fn ends_after(&self, seconds: f64) -> bool {
        (self.index + 1) as f64 * HISTORY_BUCKET_SECONDS > seconds
    }
}

impl ScopeHistory {
    /// Starts empty at time zero, at a positive sample rate in hertz.
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        Self {
            unfinished: BucketMeasurement::default(),
            buckets: VecDeque::with_capacity(RETAINED_BUCKETS + 1),
            center_frequency: None,
            bucket_index: 0,
            elapsed_samples: 0,
            sample_rate,
        }
    }

    /// Returns the finished buckets from the oldest. A bucket of silence is absent, so it leaves a gap.
    pub fn buckets(&self) -> impl DoubleEndedIterator<Item = &HistoryBucket> + ExactSizeIterator {
        self.buckets.iter()
    }

    /// Returns the history clock in seconds, the audio time since the start or the last clear.
    #[must_use]
    pub fn now_seconds(&self) -> f64 {
        self.elapsed_samples as f64 / self.sample_rate
    }

    /// Groups the buckets that overlap the trailing span into bins of at least one of `columns` equal parts of the span
    /// and at least one bucket, from the oldest.
    ///
    /// Bins are fixed on the history clock instead of counted back from the newest bucket,
    /// so the same buckets stay together while the graph scrolls and a trace keeps its shape.
    /// Buckets on both sides of a gap never share a bin.
    #[must_use]
    pub fn bins(&self, span_seconds: f64, columns: usize) -> Vec<HistoryBin> {
        let mut bins: Vec<HistoryBin> = Vec::new();
        if columns == 0 || span_seconds.is_nan() || span_seconds <= 0.0 {
            return bins;
        }
        let oldest_shown = self.now_seconds() - span_seconds;
        let bin_seconds = (span_seconds / columns as f64).max(HISTORY_BUCKET_SECONDS);
        let mut previous: Option<PlacedBucket> = None;
        for bucket in self.buckets.iter().filter(|bucket| bucket.ends_after(oldest_shown)) {
            // The center of a bucket keeps rounding from moving it to a neighboring bin.
            let placed = PlacedBucket {
                bucket: bucket.index,
                bin: ((bucket.index as f64 + 0.5) * HISTORY_BUCKET_SECONDS / bin_seconds).floor(),
            };
            let after_gap = previous.is_some_and(|previous| placed.bucket - previous.bucket > 1);
            let same_bin = previous.is_some_and(|previous| previous.bin.to_bits() == placed.bin.to_bits());
            previous = Some(placed);
            if !same_bin || after_gap {
                bins.push(HistoryBin {
                    start_seconds: placed.bin * bin_seconds,
                    end_seconds: (placed.bin + 1.0) * bin_seconds,
                    after_gap,
                    readings: HistoryReadings::default(),
                });
            }
            if let Some(bin) = bins.last_mut() {
                bin.readings.merge(&bucket.readings);
            }
        }
        bins
    }

    /// Forgets every reading and restarts the clock.
    pub fn clear(&mut self) {
        self.unfinished = BucketMeasurement::default();
        self.buckets.clear();
        self.center_frequency = None;
        self.bucket_index = 0;
        self.elapsed_samples = 0;
    }

    /// Measures one stereo sample and advances the clock by it.
    /// A sample that is not finite takes its time but enters no measurement.
    pub fn follow(&mut self, sample: [f32; 2]) {
        if sample.iter().all(|value| value.is_finite()) {
            let [left, right] = sample.map(f64::from);
            let bucket = &mut self.unfinished;
            bucket.mid_peak = bucket.mid_peak.max(left.midpoint(right).abs());
            bucket.side_peak = bucket.side_peak.max(left.midpoint(-right).abs());
            bucket.sample_count += 1;
            // The reciprocal of the count weights every sample of the bucket equally.
            bucket.moments.accumulate(sample, 1.0 / f64::from(bucket.sample_count));
        }
        self.elapsed_samples += 1;
        // A bucket is not a whole number of samples at every sample rate, so its end follows from its number.
        let end = (self.bucket_index + 1) as f64 * (self.sample_rate * HISTORY_BUCKET_SECONDS);
        if self.elapsed_samples as f64 >= end {
            self.finish_bucket();
        }
    }

    /// Sets the center frequency in hertz of the buckets that finish from here on, or none while it is unavailable.
    pub fn set_center_frequency(&mut self, frequency: Option<f32>) {
        self.center_frequency = frequency.filter(|frequency| frequency.is_finite());
    }

    /// Adds the measured bucket to the history, drops the buckets beyond the longest span, and starts the next one.
    /// A bucket of digital silence adds nothing, whatever the center frequency.
    fn finish_bucket(&mut self) {
        let measured = std::mem::take(&mut self.unfinished);
        if measured.mid_peak > 0.0 || measured.side_peak > 0.0 {
            self.buckets.push_back(HistoryBucket {
                index: self.bucket_index,
                readings: HistoryReadings {
                    mid_peak: peak_decibels(measured.mid_peak),
                    side_peak: peak_decibels(measured.side_peak),
                    correlation: measured.moments.correlation(),
                    center_frequency: self.center_frequency,
                },
            });
        }
        self.bucket_index += 1;
        let oldest_retained = self.now_seconds() - MAX_HISTORY_SECONDS;
        while self
            .buckets
            .front()
            .is_some_and(|bucket| !bucket.ends_after(oldest_retained))
        {
            let _ = self.buckets.pop_front();
        }
    }
}

/// Returns the center of an analyzed frame's spectrum in hertz:
/// the mean logarithm of the bin frequencies weighted by power, so each octave counts alike.
/// A frame without bins, as in silence, has none.
#[must_use]
pub fn spectral_center_frequency(points: &[SpectralPoint]) -> Option<f32> {
    let mut power = 0.0;
    let mut weighted_logarithm = 0.0;
    for point in points {
        let level = f64::from(point.power());
        power += level;
        weighted_logarithm = level.mul_add(f64::from(point.frequency()).ln(), weighted_logarithm);
    }
    (power > 0.0).then(|| (weighted_logarithm / power).exp() as f32)
}

/// Returns a peak in dBFS, or nothing for digital silence, which has no level to draw.
fn peak_decibels(peak: f64) -> Option<f32> {
    (peak > 0.0).then(|| (20.0 * peak.log10()) as f32)
}
