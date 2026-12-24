//! Bounded ring of recent readings for a history graph, and the bins that a graph draws it with.
//!
//! Readings fall into 50 ms buckets of minimum, maximum, and last values on a clock
//! that advances only by the elapsed seconds the editor supplies,
//! so the refresh rate never changes the history.
//! A series keeps the longest selectable span, so a shorter span reselects retained buckets without clearing them.
//! It works for any fixed number of readings, and each reading is available or absent on its own.

use std::collections::VecDeque;

/// Duration of one history bucket, fine enough that the shortest span keeps a smooth trace, in seconds.
pub const HISTORY_BUCKET_SECONDS: f64 = 0.05;
/// Longest selectable span, which bounds every series.
pub const MAX_HISTORY_SECONDS: f64 = 60.0;
/// Buckets further apart than this many bucket durations are separated by a gap the traces do not join across.
const GAP_BUCKETS: f64 = 1.5;
/// One bucket beyond the longest span retains the partial bucket at the trailing edge.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The ratio of two positive constants is a small whole number"
)]
pub const SERIES_CAPACITY: usize = (MAX_HISTORY_SECONDS / HISTORY_BUCKET_SECONDS) as usize + 2;

/// Lowest, highest, and most recent value of one reading over a stretch of the history clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    /// Lowest value.
    pub minimum: f32,
    /// Highest value, which may be infinite.
    pub maximum: f32,
    /// Most recent value.
    pub last: f32,
}

/// Readings aggregated over one bucket. A reading without an available value in the bucket has no extent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HistoryBucket<const READINGS: usize> {
    /// Start of the bucket on the history clock, in seconds.
    pub start_seconds: f64,
    /// Each reading over the bucket, if any value was available.
    pub readings: [Option<Extent>; READINGS],
}

/// Readings of the buckets that share one bin of a graph: a stretch of the history clock at least one pixel wide.
///
/// Bins are fixed on the history clock rather than counted back from the newest reading,
/// so the same buckets stay together while the graph scrolls and the trace keeps its shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HistoryBin<const READINGS: usize> {
    /// Start of the bin on the history clock, in seconds.
    pub start_seconds: f64,
    /// End of the bin on the history clock, in seconds.
    pub end_seconds: f64,
    /// Each reading over the bin's buckets, if any had one.
    pub readings: [Option<Extent>; READINGS],
    /// Whether the bin follows a time gap, so the traces do not join across it.
    pub after_gap: bool,
}

/// One graph's bounded bucket history, oldest first.
/// A moment without any reading adds no bucket, so it leaves a gap rather than zeros.
#[derive(Clone, Debug)]
pub struct HistorySeries<const READINGS: usize> {
    /// Retained buckets, oldest first.
    buckets: VecDeque<HistoryBucket<READINGS>>,
}

impl Extent {
    /// Starts an extent at one value.
    const fn of(value: f32) -> Self {
        Self {
            minimum: value,
            maximum: value,
            last: value,
        }
    }

    /// Joins an earlier extent with a later one, which supplies the most recent value.
    fn merge(earlier: Option<Self>, later: Option<Self>) -> Option<Self> {
        match (earlier, later) {
            (Some(earlier), Some(later)) => Some(Self {
                minimum: earlier.minimum.min(later.minimum),
                maximum: earlier.maximum.max(later.maximum),
                last: later.last,
            }),
            (earlier, later) => later.or(earlier),
        }
    }
}

impl<const READINGS: usize> HistoryBucket<READINGS> {
    /// Reports whether the bucket still contains recent time, so readouts go blank after the readings stop.
    #[must_use]
    pub fn is_current(&self, now_seconds: f64) -> bool {
        HISTORY_BUCKET_SECONDS.mul_add(2.0, self.start_seconds) > now_seconds
    }
}

impl<const READINGS: usize> HistorySeries<READINGS> {
    /// Allocates the bounded storage once, so recording never grows it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            buckets: VecDeque::with_capacity(SERIES_CAPACITY),
        }
    }

    /// Returns a bucket by age, from 0 for the oldest to `len() - 1` for the newest.
    #[must_use]
    pub fn bucket(&self, index: usize) -> Option<&HistoryBucket<READINGS>> {
        self.buckets.get(index)
    }

    /// Returns the index of the oldest bucket that overlaps the trailing span ending at the given clock time,
    /// or `len()` when none does.
    #[must_use]
    pub fn first_index_within(&self, now_seconds: f64, span_seconds: f64) -> usize {
        let oldest_shown = now_seconds - span_seconds;
        self.buckets
            .iter()
            .position(|bucket| bucket.start_seconds + HISTORY_BUCKET_SECONDS > oldest_shown)
            .unwrap_or(self.buckets.len())
    }

    /// Reports whether the series retains no bucket.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.buckets.is_empty()
    }

    /// Returns the number of retained buckets.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.buckets.len()
    }

    /// Returns the newest bucket, if any.
    #[must_use]
    pub fn latest(&self) -> Option<&HistoryBucket<READINGS>> {
        self.buckets.back()
    }

    /// Adds the values of one moment on the history clock,
    /// merging them into the newest bucket when they share a bucket.
    /// The caller passes no value for a reading that cannot be drawn.
    pub fn add(&mut self, values: [Option<f32>; READINGS], now_seconds: f64) {
        if values.iter().all(Option::is_none) {
            return;
        }
        let start = (now_seconds / HISTORY_BUCKET_SECONDS).floor() * HISTORY_BUCKET_SECONDS;
        if self.buckets.back().is_none_or(|newest| start > newest.start_seconds) {
            if self.buckets.len() == SERIES_CAPACITY {
                self.buckets.pop_front();
            }
            self.buckets.push_back(HistoryBucket {
                start_seconds: start,
                readings: [None; READINGS],
            });
        }
        if let Some(current) = self.buckets.back_mut() {
            for (reading, value) in current.readings.iter_mut().zip(values) {
                *reading = Extent::merge(*reading, value.map(Extent::of));
            }
        }
    }

    /// Forgets every bucket, keeping the allocation.
    pub fn clear(&mut self) {
        self.buckets.clear();
    }

    /// Drops buckets that end before the longest span reaching back from the given time.
    pub fn expire(&mut self, now_seconds: f64) {
        let oldest_retained = now_seconds - MAX_HISTORY_SECONDS;
        while self
            .buckets
            .front()
            .is_some_and(|oldest| oldest.start_seconds + HISTORY_BUCKET_SECONDS <= oldest_retained)
        {
            self.buckets.pop_front();
        }
    }

    /// Groups the buckets of the shown span into bins of at least one pixel and at least one bucket, oldest first.
    ///
    /// The centre of a bucket fixes its bin on the history clock,
    /// so it stays in the same bin with the same neighbours while time advances,
    /// and the envelopes and traces only move instead of changing shape from frame to frame.
    /// Buckets separated by a time gap never share a bin.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "Bin indices of a 60-second clock and pixel columns are far inside the exact ranges"
    )]
    pub fn bins(&self, now_seconds: f64, span_seconds: f64, columns: usize) -> Vec<HistoryBin<READINGS>> {
        let mut bins: Vec<HistoryBin<READINGS>> = Vec::new();
        if columns == 0 || span_seconds.is_nan() || span_seconds <= 0.0 {
            return bins;
        }
        let bin_seconds = (span_seconds / columns as f64).max(HISTORY_BUCKET_SECONDS);
        let mut current_index = None;
        let mut previous_start: Option<f64> = None;
        for bucket in self
            .buckets
            .iter()
            .skip(self.first_index_within(now_seconds, span_seconds))
        {
            let bin_index = HISTORY_BUCKET_SECONDS
                .mul_add(0.5, bucket.start_seconds)
                .div_euclid(bin_seconds) as i64;
            let after_gap = previous_start
                .is_some_and(|previous| bucket.start_seconds - previous > GAP_BUCKETS * HISTORY_BUCKET_SECONDS);
            previous_start = Some(bucket.start_seconds);
            if current_index != Some(bin_index) || after_gap {
                let start = bin_index as f64 * bin_seconds;
                bins.push(HistoryBin {
                    start_seconds: start,
                    end_seconds: start + bin_seconds,
                    readings: [None; READINGS],
                    after_gap,
                });
                current_index = Some(bin_index);
            }
            if let Some(bin) = bins.last_mut() {
                for (joined, reading) in bin.readings.iter_mut().zip(bucket.readings) {
                    *joined = Extent::merge(*joined, reading);
                }
            }
        }
        bins
    }
}

impl<const READINGS: usize> Default for HistorySeries<READINGS> {
    /// Starts an empty series.
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Refresh step of a 144 Hz display, in seconds.
    const FRAME_SECONDS: f64 = 1.0 / 144.0;

    #[test]
    fn three_readings_keep_their_own_extrema_and_gaps() {
        let mut series = HistorySeries::<3>::new();
        series.add([Some(0.5), None, Some(1.0)], 0.0);
        series.add([Some(-0.25), None, None], 0.01);
        series.add([None, None, None], 0.02);
        assert_eq!(series.len(), 1);
        let [first, second, third] = series.latest().expect("bucket").readings;
        assert_eq!(
            first,
            Some(Extent {
                minimum: -0.25,
                maximum: 0.5,
                last: -0.25
            })
        );
        assert_eq!(second, None);
        assert_eq!(third, Some(Extent::of(1.0)));
        series.add([None, Some(2.0), None], 1.0);
        let bins = series.bins(1.0, 5.0, 1);
        assert_eq!(bins.len(), 2, "a gap never shares a bin");
        assert_eq!(bins.iter().map(|bin| bin.after_gap).collect::<Vec<_>>(), [false, true]);
    }

    #[test]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "Small whole frame counts"
    )]
    fn long_runs_at_high_refresh_rates_never_grow_the_storage() {
        let mut series = HistorySeries::<1>::new();
        let capacity = series.buckets.capacity();
        for frame in 0..(10.0 * MAX_HISTORY_SECONDS / FRAME_SECONDS) as usize {
            let now = frame as f64 * FRAME_SECONDS;
            series.expire(now);
            series.add([Some(0.5)], now);
            assert!(series.len() <= SERIES_CAPACITY);
        }
        assert!(series.len() >= SERIES_CAPACITY - 2);
        assert_eq!(series.buckets.capacity(), capacity);
    }
}
