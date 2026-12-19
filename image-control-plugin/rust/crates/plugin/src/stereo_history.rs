//! Editor-owned record of recent correlation and measured width for each band and the full-band sum,
//! which the history lanes draw.
//!
//! Readings fall into 50 ms buckets of minimum, maximum, and last values on a clock
//! that advances only by the elapsed seconds the editor supplies,
//! so the refresh rate never changes the history.
//! Each series keeps the longest selectable span, so a shorter span reselects retained buckets without clearing them.
//! Nothing here is serialized.

use std::collections::VecDeque;

use image_control_dsp::StereoReading;

/// Duration of one history bucket, fine enough that the shortest span keeps a smooth trace, in seconds.
pub const HISTORY_BUCKET_SECONDS: f64 = 0.05;
/// Longest selectable span, which bounds every series.
pub const MAX_HISTORY_SECONDS: f64 = 60.0;
/// Number of processed bands, each with its own series.
pub const BAND_COUNT: usize = 4;
/// Index of the full-band series, after the band series.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "The full-band panel of the next change reads it")
)]
pub const FULL_BAND_METER: usize = BAND_COUNT;
/// Number of series: one per band and one for the full-band sum.
pub const METER_COUNT: usize = BAND_COUNT + 1;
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
    /// Highest value, infinite for a width when only Side had power.
    pub maximum: f32,
    /// Most recent value.
    pub last: f32,
}

/// Readings aggregated over one bucket. A reading without an available value in the bucket has no extent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StereoHistoryBucket {
    /// Start of the bucket on the history clock, in seconds.
    pub start_seconds: f64,
    /// Correlation over the bucket, if any was available.
    pub correlation: Option<Extent>,
    /// Measured width over the bucket, if any was available.
    pub width: Option<Extent>,
}

/// One meter's bounded bucket history, oldest first.
/// Unavailable readings add nothing, so they leave gaps rather than zeros.
#[derive(Clone, Debug)]
pub struct StereoHistorySeries {
    buckets: VecDeque<StereoHistoryBucket>,
}

/// The histories of every band meter and the full-band meter on one shared clock.
#[derive(Clone, Debug)]
pub struct StereoHistory {
    /// One series per band, then the full band at [`FULL_BAND_METER`].
    meters: [StereoHistorySeries; METER_COUNT],
    /// Time since the history was last cleared, in seconds.
    clock_seconds: f64,
}

/// Readings of the buckets that share one bin of a lane: a stretch of the history clock at least one pixel wide.
/// Bins are fixed on the history clock rather than counted back from the newest reading,
/// so the same buckets stay together while the lane scrolls and the trace keeps its shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HistoryBin {
    /// Start of the bin on the history clock, in seconds.
    pub start_seconds: f64,
    /// End of the bin on the history clock, in seconds.
    pub end_seconds: f64,
    /// Correlation over the bin's buckets, if any had one.
    pub correlation: Option<Extent>,
    /// Measured width over the bin's buckets, if any had one.
    pub width: Option<Extent>,
    /// Whether the bin follows a time gap, so the traces do not join across it.
    pub after_gap: bool,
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

    /// Widens an optional extent to include a later extent, which supplies the most recent value.
    fn merge(current: Option<Self>, later: Self) -> Self {
        current.map_or(later, |current| Self {
            minimum: current.minimum.min(later.minimum),
            maximum: current.maximum.max(later.maximum),
            last: later.last,
        })
    }
}

impl StereoHistorySeries {
    /// Allocates the bounded storage once, so recording never grows it.
    fn new() -> Self {
        Self {
            buckets: VecDeque::with_capacity(SERIES_CAPACITY),
        }
    }

    /// Returns a bucket by age, from 0 for the oldest to `len() - 1` for the newest.
    #[cfg(test)]
    #[must_use]
    pub fn bucket(&self, index: usize) -> Option<&StereoHistoryBucket> {
        self.buckets.get(index)
    }

    /// Returns the index of the oldest bucket that overlaps the trailing span ending at the given clock time,
    /// or `len()` when none does.
    /// Every span reads the same retained buckets, so changing the span reselects data without clearing it.
    #[must_use]
    pub fn first_index_within(&self, now_seconds: f64, span_seconds: f64) -> usize {
        let oldest_shown = now_seconds - span_seconds;
        self.buckets
            .iter()
            .position(|bucket| bucket.start_seconds + HISTORY_BUCKET_SECONDS > oldest_shown)
            .unwrap_or(self.buckets.len())
    }

    /// Reports whether the series retains no bucket.
    #[cfg(test)]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.buckets.is_empty()
    }

    /// Returns the number of retained buckets.
    #[cfg(test)]
    #[must_use]
    pub fn len(&self) -> usize {
        self.buckets.len()
    }

    /// Returns the newest bucket, if any.
    #[must_use]
    pub fn latest(&self) -> Option<&StereoHistoryBucket> {
        self.buckets.back()
    }

    /// Adds one reading at a time on the history clock, merging it into the newest bucket when they share a bucket.
    /// A reading with neither value available adds nothing, so the series keeps a gap there.
    fn add(&mut self, reading: StereoReading, now_seconds: f64) {
        let correlation = available_correlation(reading.correlation).then_some(Extent::of(reading.correlation));
        let width = available_width(reading.width).then_some(Extent::of(reading.width));
        if correlation.is_none() && width.is_none() {
            return;
        }
        let start = bucket_start(now_seconds);
        if self.buckets.back().is_none_or(|newest| start > newest.start_seconds) {
            if self.buckets.len() == SERIES_CAPACITY {
                self.buckets.pop_front();
            }
            self.buckets.push_back(StereoHistoryBucket {
                start_seconds: start,
                correlation: None,
                width: None,
            });
        }
        if let Some(current) = self.buckets.back_mut() {
            if let Some(correlation) = correlation {
                current.correlation = Some(Extent::merge(current.correlation, correlation));
            }
            if let Some(width) = width {
                current.width = Some(Extent::merge(current.width, width));
            }
        }
    }

    /// Forgets every bucket, keeping the allocation.
    fn clear(&mut self) {
        self.buckets.clear();
    }

    /// Drops buckets that end before the longest span reaching back from the given time.
    fn expire(&mut self, now_seconds: f64) {
        let oldest_retained = now_seconds - MAX_HISTORY_SECONDS;
        while self
            .buckets
            .front()
            .is_some_and(|oldest| oldest.start_seconds + HISTORY_BUCKET_SECONDS <= oldest_retained)
        {
            self.buckets.pop_front();
        }
    }
}

impl StereoHistory {
    /// Allocates every bounded series with an empty history and the clock at zero.
    #[must_use]
    pub fn new() -> Self {
        Self {
            meters: std::array::from_fn(|_| StereoHistorySeries::new()),
            clock_seconds: 0.0,
        }
    }

    /// Returns one meter's series, a band index or [`FULL_BAND_METER`].
    #[must_use]
    pub fn series(&self, meter: usize) -> Option<&StereoHistorySeries> {
        self.meters.get(meter)
    }

    /// Returns the history clock, the elapsed seconds accumulated since the last clear.
    #[must_use]
    pub const fn now_seconds(&self) -> f64 {
        self.clock_seconds
    }

    /// Reports whether no series retains a bucket.
    #[cfg(test)]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.meters.iter().all(StereoHistorySeries::is_empty)
    }

    /// Forgets every series and restarts the clock.
    /// The editor calls this when the lanes are hidden and when the monitoring generation changes.
    pub fn clear(&mut self) {
        for meter in &mut self.meters {
            meter.clear();
        }
        self.clock_seconds = 0.0;
    }

    /// Advances the clock by real elapsed seconds and adds one reading per meter.
    /// A step that is not finite, is negative, or exceeds the longest span would leave nothing displayable,
    /// so it clears the history and starts again from this reading.
    pub fn push(&mut self, bands: [StereoReading; BAND_COUNT], full_band: StereoReading, elapsed_seconds: f64) {
        if elapsed_seconds.is_finite() && (0.0..=MAX_HISTORY_SECONDS).contains(&elapsed_seconds) {
            self.clock_seconds += elapsed_seconds;
        } else {
            self.clear();
        }
        let clock = self.clock_seconds;
        for (meter, reading) in self.meters.iter_mut().zip(bands.into_iter().chain([full_band])) {
            meter.expire(clock);
            meter.add(reading, clock);
        }
    }
}

impl Default for StereoHistory {
    /// Starts an empty history.
    fn default() -> Self {
        Self::new()
    }
}

/// Groups the buckets of the shown span into bins of at least one pixel and at least one bucket.
/// A bin's place is fixed on the history clock by the centre of its buckets,
/// so a bucket stays in the same bin with the same neighbours while time advances,
/// and the envelopes and traces only move instead of changing shape from frame to frame.
/// Buckets separated by a time gap never share a bin. Returns the bins oldest first.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "Bin indices of a 60-second clock are far inside the i64 range"
)]
pub fn history_bins(
    source: &StereoHistorySeries,
    now_seconds: f64,
    span_seconds: f64,
    columns: usize,
) -> Vec<HistoryBin> {
    let mut bins: Vec<HistoryBin> = Vec::new();
    if columns == 0 || span_seconds.is_nan() || span_seconds <= 0.0 {
        return bins;
    }
    let bin_seconds = (span_seconds / columns as f64).max(HISTORY_BUCKET_SECONDS);
    let mut current_index = None;
    let mut previous_start: Option<f64> = None;
    for bucket in source
        .buckets
        .iter()
        .skip(source.first_index_within(now_seconds, span_seconds))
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
                correlation: None,
                width: None,
                after_gap,
            });
            current_index = Some(bin_index);
        }
        if let Some(bin) = bins.last_mut() {
            if let Some(correlation) = bucket.correlation {
                bin.correlation = Some(Extent::merge(bin.correlation, correlation));
            }
            if let Some(width) = bucket.width {
                bin.width = Some(Extent::merge(bin.width, width));
            }
        }
    }
    bins
}

/// Reports whether a correlation reading can be drawn: finite and inside its mathematical range.
fn available_correlation(correlation: f32) -> bool {
    correlation.is_finite() && (-1.0..=1.0).contains(&correlation)
}

/// Reports whether a width reading can be drawn: non-negative, finite or the infinity of Side-only power.
fn available_width(width: f32) -> bool {
    !width.is_nan() && width >= 0.0
}

/// Returns the start of the bucket that contains a time on the history clock.
fn bucket_start(seconds: f64) -> f64 {
    (seconds / HISTORY_BUCKET_SECONDS).floor() * HISTORY_BUCKET_SECONDS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Refresh step of a 144 Hz display, in seconds.
    const FRAME_SECONDS: f64 = 1.0 / 144.0;

    /// Pushes the same reading to every meter.
    fn push_all(history: &mut StereoHistory, correlation: f32, width: f32, elapsed_seconds: f64) {
        let reading = StereoReading { correlation, width };
        history.push([reading; BAND_COUNT], reading, elapsed_seconds);
    }

    /// Returns one meter's series, which every index below [`METER_COUNT`] has.
    fn series(history: &StereoHistory, meter: usize) -> &StereoHistorySeries {
        history.series(meter).expect("meter series")
    }

    /// Returns one bucket by age, which the test has just recorded.
    fn bucket(series: &StereoHistorySeries, index: usize) -> StereoHistoryBucket {
        *series.bucket(index).expect("recorded bucket")
    }

    #[test]
    fn readings_in_one_bucket_keep_their_extrema_and_last_value() {
        let mut history = StereoHistory::new();
        push_all(&mut history, 0.5, 1.0, 0.0);
        push_all(&mut history, -0.25, 1.5, 0.01);
        push_all(&mut history, 0.1, 0.75, 0.01);
        for meter in 0..METER_COUNT {
            let series = series(&history, meter);
            assert_eq!(series.len(), 1);
            let bucket = bucket(series, 0);
            assert_eq!(series.latest(), Some(&bucket));
            assert_eq!(
                bucket.correlation,
                Some(Extent {
                    minimum: -0.25,
                    maximum: 0.5,
                    last: 0.1
                })
            );
            assert_eq!(
                bucket.width,
                Some(Extent {
                    minimum: 0.75,
                    maximum: 1.5,
                    last: 0.75
                })
            );
        }
        push_all(&mut history, 0.0, 1.0, HISTORY_BUCKET_SECONDS);
        assert_eq!(series(&history, 0).len(), 2);
        assert!(history.series(METER_COUNT).is_none());
    }

    #[test]
    fn buckets_expire_only_once_they_end_before_the_longest_span() {
        let mut history = StereoHistory::new();
        push_all(&mut history, 1.0, 0.0, 0.0);
        push_all(&mut history, 0.0, 1.0, MAX_HISTORY_SECONDS);
        // The first bucket ends one bucket after the clock started, so it is still inside the span.
        let full_band = series(&history, FULL_BAND_METER);
        assert_eq!(full_band.len(), 2);
        assert_eq!(bucket(full_band, 0).correlation.map(|extent| extent.last), Some(1.0));
        // Two bucket steps clear the boundary whatever the rounding of the accumulated clock.
        push_all(&mut history, 0.0, 1.0, 2.0 * HISTORY_BUCKET_SECONDS);
        let full_band = series(&history, FULL_BAND_METER);
        assert_eq!(full_band.len(), 2);
        assert_eq!(bucket(full_band, 0).correlation.map(|extent| extent.last), Some(0.0));
    }

    #[test]
    fn unavailable_readings_leave_gaps_and_partial_readings_keep_their_value() {
        let mut history = StereoHistory::new();
        let mut bands = [StereoReading::UNAVAILABLE; BAND_COUNT];
        // A one-sided band has a width but no correlation, and only Side power is an infinite width.
        bands[2].width = 1.0;
        bands[3].width = f32::INFINITY;
        // Correlation outside its mathematical range is not drawable either.
        bands[1].correlation = 1.5;
        history.push(bands, StereoReading::UNAVAILABLE, 0.0);
        assert!(series(&history, 0).is_empty());
        assert!(series(&history, 1).is_empty());
        assert!(series(&history, FULL_BAND_METER).is_empty());
        let one_sided = bucket(series(&history, 2), 0);
        assert!(one_sided.correlation.is_none());
        assert!(one_sided.width.is_some());
        assert_eq!(
            bucket(series(&history, 3), 0).width.map(|extent| extent.maximum),
            Some(f32::INFINITY)
        );

        // Readings either side of a silent stretch stay in separate buckets with nothing between them.
        push_all(&mut history, 0.5, 1.0, 1.0);
        push_all(&mut history, f32::NAN, f32::NAN, 1.0);
        push_all(&mut history, 0.5, 1.0, 1.0);
        let low = series(&history, 0);
        assert_eq!(low.len(), 2);
        let gap = bucket(low, 1).start_seconds - bucket(low, 0).start_seconds;
        assert!((gap - 2.0).abs() < HISTORY_BUCKET_SECONDS, "{gap}");
    }

    #[test]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "Small whole frame and bucket counts"
    )]
    fn span_changes_reselect_retained_buckets_without_clearing() {
        let mut history = StereoHistory::new();
        for _ in 0..(MAX_HISTORY_SECONDS / FRAME_SECONDS) as usize {
            push_all(&mut history, 0.0, 1.0, FRAME_SECONDS);
        }
        let series = series(&history, 1);
        let retained = series.len();
        for span in image_control_dsp::HISTORY_SPAN_CHOICES.map(f64::from) {
            let shown = retained - series.first_index_within(history.now_seconds(), span);
            assert!(
                (shown as f64).mul_add(HISTORY_BUCKET_SECONDS, -span).abs() < 2.0 * HISTORY_BUCKET_SECONDS,
                "{span}"
            );
            assert_eq!(series.len(), retained);
        }
        // The newest bucket still contains the current time, and a time after every bucket selects none.
        assert_eq!(series.first_index_within(history.now_seconds(), 0.0), retained - 1);
        assert_eq!(series.first_index_within(history.now_seconds() + 1.0, 0.0), retained);
    }

    #[test]
    fn invalid_steps_and_explicit_clears_forget_everything() {
        for step in [-0.1, MAX_HISTORY_SECONDS + 0.1, f64::INFINITY, f64::NAN] {
            let mut history = StereoHistory::new();
            push_all(&mut history, 0.5, 1.0, 0.0);
            push_all(&mut history, 0.5, 1.0, 1.0);
            assert_eq!(series(&history, 0).len(), 2);
            push_all(&mut history, -0.5, 0.5, step);
            assert_eq!(series(&history, 0).len(), 1, "{step}");
            assert_eq!(
                bucket(series(&history, 0), 0).correlation.map(|extent| extent.last),
                Some(-0.5)
            );
            assert_eq!(history.now_seconds().to_bits(), 0.0_f64.to_bits());
        }
        let mut history = StereoHistory::new();
        push_all(&mut history, 0.5, 1.0, 0.0);
        push_all(&mut history, 0.5, 1.0, 2.0);
        assert!(!history.is_empty());
        history.clear();
        assert!(history.is_empty());
        assert_eq!(history.now_seconds().to_bits(), 0.0_f64.to_bits());
    }

    #[test]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Small whole frame counts"
    )]
    fn long_runs_at_high_refresh_rates_stay_within_their_capacity() {
        let mut history = StereoHistory::new();
        let capacity = series(&history, 0).buckets.capacity();
        for frame in 0..(10.0 * MAX_HISTORY_SECONDS / FRAME_SECONDS) as usize {
            push_all(
                &mut history,
                if frame % 2 == 0 { 0.5 } else { -0.5 },
                1.0,
                FRAME_SECONDS,
            );
            assert!(series(&history, 0).len() <= SERIES_CAPACITY);
        }
        assert!(series(&history, 0).len() >= SERIES_CAPACITY - 2);
        assert_eq!(
            series(&history, 0).buckets.capacity(),
            capacity,
            "recording never grows the storage"
        );
    }

    #[test]
    #[expect(clippy::cast_precision_loss, reason = "Small whole frame counts")]
    fn bins_stay_fixed_on_the_history_clock_while_time_advances() {
        // A 30 second span over 200 columns puts three buckets in each bin.
        let span = 30.0;
        let columns = 200;
        let mut history = StereoHistory::new();
        for frame in 0..40 * 144 {
            let phase = frame as f32 * 0.05;
            push_all(
                &mut history,
                phase.sin(),
                0.5f32.mul_add((phase * 0.7).cos(), 1.0),
                FRAME_SECONDS,
            );
        }
        let mut previous = history_bins(series(&history, 0), history.now_seconds(), span, columns);
        assert!(previous.len() >= 150);
        for _ in 0..144 {
            push_all(&mut history, 0.0, 1.0, FRAME_SECONDS);
            let now = history.now_seconds();
            let current = history_bins(series(&history, 0), now, span, columns);
            assert_ne!(current, Vec::new());
            // Every bin fully inside both frames keeps its place and its readings, so the trace only moves.
            for bin in &current {
                if bin.start_seconds < now - span + 1.0 || bin.end_seconds > now - 1.0 {
                    continue;
                }
                let matched = previous
                    .iter()
                    .find(|other| other.start_seconds.to_bits() == bin.start_seconds.to_bits())
                    .expect("the bin existed in the previous frame");
                assert_eq!(matched, bin);
            }
            for pair in current.windows(2) {
                if let [earlier, later] = pair {
                    assert!(later.start_seconds >= earlier.end_seconds - 1.0e-9);
                }
            }
            previous = current;
        }
        // Spans that fit every bucket in its own pixel keep one bucket per bin.
        let fine = history_bins(series(&history, 0), history.now_seconds(), 5.0, columns);
        let first = fine.first().expect("bins");
        assert!((first.end_seconds - first.start_seconds - HISTORY_BUCKET_SECONDS).abs() < 1.0e-12);
        assert_eq!(
            history_bins(series(&history, 0), history.now_seconds(), span, 0),
            Vec::new()
        );
        assert_eq!(
            history_bins(series(&history, 0), history.now_seconds(), f64::NAN, columns),
            Vec::new()
        );
    }

    #[test]
    fn bins_never_join_buckets_across_a_gap() {
        let mut history = StereoHistory::new();
        push_all(&mut history, 0.5, 1.0, 0.0);
        push_all(&mut history, f32::NAN, f32::NAN, 0.2);
        push_all(&mut history, -0.5, 1.0, 0.0);
        // One bin of the whole span would hold both buckets if the gap were ignored.
        let bins = history_bins(series(&history, 0), history.now_seconds(), 1.0, 1);
        assert_eq!(bins.len(), 2);
        assert!(!bins.first().expect("first").after_gap);
        assert!(bins.get(1).expect("second").after_gap);
    }
}
