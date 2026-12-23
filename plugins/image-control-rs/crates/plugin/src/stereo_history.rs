//! Editor-owned record of recent correlation and measured width for each band and the full-band sum,
//! which the history lanes draw.
//!
//! Every series shares one clock, which advances only by the elapsed seconds the editor supplies.
//! Nothing here is serialized.

use image_control_dsp::StereoReading;
use plugin_shared_ui::history::{HistorySeries, MAX_HISTORY_SECONDS};

/// Number of processed bands, each with its own series.
pub const BAND_COUNT: usize = 4;
/// Index of the full-band series, after the band series.
pub const FULL_BAND_METER: usize = BAND_COUNT;
/// Number of series: one per band and one for the full-band sum.
pub const METER_COUNT: usize = BAND_COUNT + 1;
/// One meter's history: its correlation, then its measured width.
pub type StereoHistorySeries = HistorySeries<2>;

/// The histories of every band meter and the full-band meter on one shared clock.
#[derive(Clone, Debug)]
pub struct StereoHistory {
    /// One series per band, then the full band at [`FULL_BAND_METER`].
    meters: [StereoHistorySeries; METER_COUNT],
    /// Time since the history was last cleared, in seconds.
    clock_seconds: f64,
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
            meter.add(
                [
                    available_correlation(reading.correlation),
                    available_width(reading.width),
                ],
                clock,
            );
        }
    }
}

impl Default for StereoHistory {
    /// Starts an empty history.
    fn default() -> Self {
        Self::new()
    }
}

/// Returns a correlation reading that can be drawn: finite and inside its mathematical range.
fn available_correlation(correlation: f32) -> Option<f32> {
    (-1.0..=1.0).contains(&correlation).then_some(correlation)
}

/// Returns a width reading that can be drawn: non-negative, finite or the infinity of Side-only power.
fn available_width(width: f32) -> Option<f32> {
    (width >= 0.0).then_some(width)
}

#[cfg(test)]
mod tests {
    use plugin_shared_ui::history::{Extent, HISTORY_BUCKET_SECONDS, HistoryBucket};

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
    fn bucket(series: &StereoHistorySeries, index: usize) -> HistoryBucket<2> {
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
                bucket.readings[0],
                Some(Extent {
                    minimum: -0.25,
                    maximum: 0.5,
                    last: 0.1
                })
            );
            assert_eq!(
                bucket.readings[1],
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
        assert_eq!(bucket(full_band, 0).readings[0].map(|extent| extent.last), Some(1.0));
        // Two bucket steps clear the boundary whatever the rounding of the accumulated clock.
        push_all(&mut history, 0.0, 1.0, 2.0 * HISTORY_BUCKET_SECONDS);
        let full_band = series(&history, FULL_BAND_METER);
        assert_eq!(full_band.len(), 2);
        assert_eq!(bucket(full_band, 0).readings[0].map(|extent| extent.last), Some(0.0));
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
        assert!(one_sided.readings[0].is_none());
        assert!(one_sided.readings[1].is_some());
        assert_eq!(
            bucket(series(&history, 3), 0).readings[1].map(|extent| extent.maximum),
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
                bucket(series(&history, 0), 0).readings[0].map(|extent| extent.last),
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
        let mut previous = series(&history, 0).bins(history.now_seconds(), span, columns);
        assert!(previous.len() >= 150);
        for _ in 0..144 {
            push_all(&mut history, 0.0, 1.0, FRAME_SECONDS);
            let now = history.now_seconds();
            let current = series(&history, 0).bins(now, span, columns);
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
        let fine = series(&history, 0).bins(history.now_seconds(), 5.0, columns);
        let first = fine.first().expect("bins");
        assert!((first.end_seconds - first.start_seconds - HISTORY_BUCKET_SECONDS).abs() < 1.0e-12);
        assert_eq!(series(&history, 0).bins(history.now_seconds(), span, 0), Vec::new());
        assert_eq!(
            series(&history, 0).bins(history.now_seconds(), f64::NAN, columns),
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
        let bins = series(&history, 0).bins(history.now_seconds(), 1.0, 1);
        assert_eq!(bins.len(), 2);
        assert!(!bins.first().expect("first").after_gap);
        assert!(bins.get(1).expect("second").after_gap);
    }
}
