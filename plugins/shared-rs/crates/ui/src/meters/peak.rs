//! Peak meter ballistics and scale values of the Mid and Side meters.
//!
//! The model runs on the UI thread from the peaks the editor takes and the elapsed seconds between frames.
//! It holds no widget state, so every meter of a signal draws the same levels.

use plugin_shared_framework::{METER_STEP_DB, MeterRange};

/// How fast the peak bar falls after a peak, in dB per second.
pub const PEAK_BAR_RELEASE_DB_PER_SECOND: f64 = 24.0;
/// How long the peak-hold marker holds before it starts to fall, in seconds.
pub const PEAK_HOLD_SECONDS: f64 = 1.0;
/// How fast the peak-hold marker falls after the hold, in dB per second.
pub const PEAK_HOLD_RELEASE_DB_PER_SECOND: f64 = 12.0;
/// Bar, peak-hold marker, and held-peak readout of one signal's peak meter.
///
/// The bar rises instantly and falls at [`PEAK_BAR_RELEASE_DB_PER_SECOND`].
/// The marker holds the recent peak for [`PEAK_HOLD_SECONDS`], then falls at [`PEAK_HOLD_RELEASE_DB_PER_SECOND`].
/// The held peak is the highest peak since the last reset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeakBallistics {
    /// Highest peak since the readout was last reset, in dBFS, or none before any signal.
    held_peak: Option<f32>,
    /// Hold time left before the marker starts to fall, in seconds.
    hold_remaining: f64,
    /// Displayed bar level, in dBFS, negative infinity when silent.
    level: f32,
    /// Displayed peak-hold marker level, in dBFS, negative infinity when silent.
    hold_level: f32,
}

/// What one ballistics update changed, so the meter redraws only when it moved
/// and its accessible value changes only with the readout or the silence of the bar.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PeakChange {
    /// The bar, the marker, or the readout moved.
    pub redraw: bool,
    /// The readout changed or the bar became silent or audible.
    pub announce: bool,
}

impl PeakBallistics {
    /// Starts silent with no held peak.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            held_peak: None,
            hold_remaining: 0.0,
            level: f32::NEG_INFINITY,
            hold_level: f32::NEG_INFINITY,
        }
    }

    /// Returns the displayed bar level, in dBFS, negative infinity when silent.
    #[must_use]
    pub const fn level(&self) -> f32 {
        self.level
    }

    /// Returns the peak-hold marker level, in dBFS, negative infinity when silent.
    #[must_use]
    pub const fn hold(&self) -> f32 {
        self.hold_level
    }

    /// Returns the highest peak since the last reset, in dBFS.
    #[must_use]
    pub const fn held_peak(&self) -> Option<f32> {
        self.held_peak
    }

    /// Reports whether the held peak is above 0 dBFS, which the readout highlights.
    #[must_use]
    pub fn over(&self) -> bool {
        self.held_peak.is_some_and(|peak| peak > 0.0)
    }

    /// Returns the held peak with one decimal, signed above 0 dBFS, or "-inf" before any signal.
    #[must_use]
    pub fn readout_text(&self) -> String {
        self.held_peak.map_or_else(
            || "-inf".into(),
            |peak| format!("{}{peak:.1}", if peak > 0.0 { "+" } else { "" }),
        )
    }

    /// Advances the ballistics by real elapsed seconds and folds in the linear peak measured since the previous frame.
    /// The bar rises instantly to a higher peak, and otherwise falls at its release, never below the new peak,
    /// so it moves every frame while the music moves.
    /// The marker rises with the bar and restarts its hold, and otherwise falls only after the hold runs out.
    /// Below the bottom of the range, a level that falls into silence becomes silent at once.
    pub fn push(&mut self, peak: f32, elapsed_seconds: f64, range: MeterRange) -> PeakChange {
        let bottom = f32::from(range.bottom());
        let before = *self;
        let decibels = peak_decibels(peak);
        let seconds = if elapsed_seconds.is_finite() {
            elapsed_seconds.max(0.0)
        } else {
            0.0
        };
        self.level = if decibels >= self.level {
            decibels
        } else {
            release(self.level, PEAK_BAR_RELEASE_DB_PER_SECOND, seconds, decibels, bottom)
        };
        if decibels >= self.hold_level {
            self.hold_level = decibels;
            self.hold_remaining = PEAK_HOLD_SECONDS;
        } else {
            let holding = self.hold_remaining.min(seconds);
            self.hold_remaining -= holding;
            self.hold_level = release(
                self.hold_level,
                PEAK_HOLD_RELEASE_DB_PER_SECOND,
                seconds - holding,
                decibels,
                bottom,
            );
        }
        if self.level.is_finite() {
            self.hold_level = self.hold_level.max(self.level);
        }
        if decibels.is_finite() {
            self.held_peak = Some(self.held_peak.map_or(decibels, |held| held.max(decibels)));
        }
        self.change_from(&before)
    }

    /// Restarts the held-peak readout from the next measured peak.
    pub fn reset_hold(&mut self) -> PeakChange {
        let before = *self;
        self.held_peak = None;
        self.change_from(&before)
    }

    /// Compares the drawn and announced parts with an earlier state.
    fn change_from(&self, before: &Self) -> PeakChange {
        let moved = |previous: f32, current: f32| {
            previous.is_finite() != current.is_finite()
                || (current.is_finite() && previous.to_bits() != current.to_bits())
        };
        let readout = before.readout_text() != self.readout_text();
        PeakChange {
            redraw: moved(before.level, self.level) || moved(before.hold_level, self.hold_level) || readout,
            announce: readout || before.level.is_finite() != self.level.is_finite(),
        }
    }
}

impl Default for PeakBallistics {
    /// Starts silent with no held peak.
    fn default() -> Self {
        Self::new()
    }
}

/// Returns the number of a scale tick, signed above 0 dBFS, such as "+6", "0", or "-24".
pub fn peak_scale_text(decibels: i16) -> String {
    format!("{}{decibels}", if decibels > 0 { "+" } else { "" })
}

/// Returns the scale values of a range that get a number, in the order they claim space:
/// 0 dBFS when the range holds it, both ends, then every 24, 12, and 6 dB from the top,
/// so the numbers that survive on a short scale are the ones a reader looks for first.
pub fn peak_scale_label_priority(range: MeterRange) -> Vec<i16> {
    let mut labels = Vec::new();
    let mut add = |decibels: i16| {
        if (range.bottom()..=range.top()).contains(&decibels) && !labels.contains(&decibels) {
            labels.push(decibels);
        }
    };
    add(0);
    add(range.bottom());
    add(range.top());
    for step in [METER_STEP_DB * 4, METER_STEP_DB * 2, METER_STEP_DB] {
        let mut decibels = range.top() - range.top().rem_euclid(step);
        while decibels >= range.bottom() {
            add(decibels);
            decibels -= step;
        }
    }
    labels
}

/// Converts a linear peak to dBFS, negative infinity for silence or invalid input.
fn peak_decibels(peak: f32) -> f32 {
    if peak.is_finite() && peak > 0.0 {
        20.0 * peak.log10()
    } else {
        f32::NEG_INFINITY
    }
}

/// Lowers a level by a release over a time, never below a floor,
/// and drops it to silence once it falls below the bottom of the range while the floor is silent.
#[expect(
    clippy::cast_possible_truncation,
    reason = "Released levels stay within the f32 decibel range"
)]
fn release(level: f32, rate_per_second: f64, seconds: f64, floor: f32, bottom: f32) -> f32 {
    let released = rate_per_second.mul_add(-seconds, f64::from(level)) as f32;
    let result = released.max(floor);
    if result < bottom && !floor.is_finite() {
        f32::NEG_INFINITY
    } else {
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Linear amplitude of a level in dBFS.
    fn gain(decibels: f32) -> f32 {
        10.0_f32.powf(decibels / 20.0)
    }

    /// Asserts two levels agree within a small tolerance for the float conversions.
    fn assert_level(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1.0e-3, "{actual} != {expected}");
    }

    #[test]
    fn the_bar_rises_instantly_and_falls_at_its_release() {
        let mut meter = PeakBallistics::new();
        assert!(meter.level().is_infinite());
        let _ = meter.push(gain(-6.0), 0.0, MeterRange::default());
        assert_level(meter.level(), -6.0);
        let _ = meter.push(0.0, 0.5, MeterRange::default());
        assert_level(meter.level(), -18.0);
        // A smaller new peak stops the fall at its own level.
        let _ = meter.push(gain(-20.0), 0.5, MeterRange::default());
        assert_level(meter.level(), -20.0);
        let _ = meter.push(gain(-3.0), 0.01, MeterRange::default());
        assert_level(meter.level(), -3.0);
        // Falling below the scale with silence drops the bar to silence.
        let _ = meter.push(0.0, 10.0, MeterRange::default());
        assert!(meter.level().is_infinite());
    }

    #[test]
    fn the_marker_holds_for_a_second_and_then_falls_at_half_the_bar_rate() {
        let mut meter = PeakBallistics::new();
        let _ = meter.push(gain(-6.0), 0.0, MeterRange::default());
        let _ = meter.push(0.0, 0.75, MeterRange::default());
        assert_level(meter.hold(), -6.0);
        assert_level(meter.level(), -24.0);
        let _ = meter.push(0.0, 0.25, MeterRange::default());
        assert_level(meter.hold(), -6.0);
        let _ = meter.push(0.0, 0.5, MeterRange::default());
        assert_level(meter.hold(), -12.0);
        // A frame that crosses the end of the hold falls only for the part after it.
        let mut crossing = PeakBallistics::new();
        let _ = crossing.push(gain(-6.0), 0.0, MeterRange::default());
        let _ = crossing.push(0.0, 1.5, MeterRange::default());
        assert_level(crossing.hold(), -12.0);
        // A new peak restarts the hold, and the marker never sits below the bar.
        let _ = crossing.push(gain(-1.0), 0.0, MeterRange::default());
        assert_level(crossing.hold(), -1.0);
        let _ = crossing.push(gain(-1.0), 0.5, MeterRange::default());
        assert!(crossing.hold() >= crossing.level());
    }

    #[test]
    fn the_held_peak_keeps_the_highest_peak_until_reset_and_highlights_above_zero() {
        let mut meter = PeakBallistics::new();
        assert_eq!(meter.readout_text(), "-inf");
        let _ = meter.push(gain(-12.0), 0.0, MeterRange::default());
        let _ = meter.push(gain(-20.0), 0.1, MeterRange::default());
        assert_eq!(meter.readout_text(), "-12.0");
        assert!(!meter.over());
        let _ = meter.push(gain(1.5), 0.1, MeterRange::default());
        assert_eq!(meter.readout_text(), "+1.5");
        assert!(meter.over());
        let change = meter.reset_hold();
        assert!(change.announce);
        assert_eq!(meter.held_peak(), None);
        assert_level(meter.level(), 1.5);
        let _ = meter.push(gain(-30.0), 0.1, MeterRange::default());
        assert_eq!(meter.readout_text(), "-30.0");
        let _ = meter.push(0.0, 20.0, MeterRange::default());
        assert_eq!(meter.readout_text(), "-30.0");
    }

    #[test]
    fn invalid_peaks_and_steps_count_as_silence_and_no_time() {
        let mut meter = PeakBallistics::new();
        let _ = meter.push(gain(-6.0), 0.0, MeterRange::default());
        for peak in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
            let _ = meter.push(peak, 0.0, MeterRange::default());
            assert_level(meter.level(), -6.0);
        }
        for step in [f64::NAN, f64::INFINITY, -1.0] {
            let _ = meter.push(0.0, step, MeterRange::default());
            assert_level(meter.level(), -6.0);
        }
        assert_eq!(meter.readout_text(), "-6.0");
    }

    #[test]
    fn a_falling_bar_redraws_every_frame_but_announces_only_readout_and_silence_changes() {
        let mut meter = PeakBallistics::new();
        let first = meter.push(gain(-6.0), 0.0, MeterRange::default());
        assert_eq!(
            first,
            PeakChange {
                redraw: true,
                announce: true
            }
        );
        for _ in 0..10 {
            let change = meter.push(0.0, 1.0 / 144.0, MeterRange::default());
            assert!(change.redraw);
            assert!(!change.announce);
        }
        let silent = meter.push(0.0, 10.0, MeterRange::default());
        assert!(silent.announce);
        // The marker may still fall while the bar is silent, which redraws without announcing.
        let mut quiet = meter;
        let settled = quiet.push(0.0, 10.0, MeterRange::default());
        assert!(!settled.announce);
        assert_eq!(quiet.push(0.0, 0.0, MeterRange::default()), PeakChange::default());
    }

    /// The bottom of the range decides when a falling bar becomes silent.
    #[test]
    fn a_falling_bar_becomes_silent_below_the_selected_range() {
        let range = MeterRange::default().with_bottom(-24);
        let mut meter = PeakBallistics::new();
        let _ = meter.push(gain(-12.0), 0.0, range);
        let _ = meter.push(0.0, 0.4, range);
        assert_level(meter.level(), -21.6);
        let _ = meter.push(0.0, 0.2, range);
        assert!(meter.level().is_infinite());
    }

    #[test]
    fn scale_numbers_claim_space_in_the_order_a_reader_looks_for_them() {
        assert_eq!(
            peak_scale_label_priority(MeterRange::default()),
            [0, -48, 6, -24, -12, -36, -6, -18, -30, -42]
        );
        assert_eq!(
            peak_scale_label_priority(MeterRange::default().with_top(-6).with_bottom(-30)),
            [-30, -6, -24, -12, -18]
        );
        assert_eq!([6, 0, -24].map(peak_scale_text), ["+6", "0", "-24"]);
    }
}
