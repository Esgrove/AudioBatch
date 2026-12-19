//! Peak meter ballistics and scale layout of the full-band panel's Mid and Side meters.
//!
//! The model runs on the UI thread from the peaks the editor takes and the elapsed seconds between frames.
//! It holds no widget state, so the panel and its rail draw the same levels.

/// Lowest level on the peak meter scale, in dBFS.
pub const PEAK_METER_MIN_DB: f32 = -48.0;
/// Highest level on the peak meter scale, in dBFS.
pub const PEAK_METER_MAX_DB: f32 = 6.0;
/// Distance between the ticks of the peak meter scale, in dB.
pub const PEAK_SCALE_TICK_DB: f32 = 6.0;
/// How fast the peak bar falls after a peak, in dB per second.
pub const PEAK_BAR_RELEASE_DB_PER_SECOND: f64 = 24.0;
/// How long the peak-hold marker holds before it starts to fall, in seconds.
pub const PEAK_HOLD_SECONDS: f64 = 1.0;
/// How fast the peak-hold marker falls after the hold, in dB per second.
pub const PEAK_HOLD_RELEASE_DB_PER_SECOND: f64 = 12.0;
/// Scale values that get a number, in the order they claim space, so the ends and 0 dBFS always show.
pub const PEAK_SCALE_LABEL_PRIORITY: [f32; 10] = [0.0, -48.0, 6.0, -24.0, -12.0, -36.0, -6.0, -18.0, -30.0, -42.0];
/// Space kept between two scale numbers.
const SCALE_LABEL_SPACING: f32 = 3.0;

/// Bar, peak-hold marker, and held-peak readout of one signal's peak meter.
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

/// Space that one scale number takes along the scale.
#[derive(Clone, Copy, Debug)]
struct ScaleLabelExtent {
    start: f32,
    end: f32,
}

impl PeakBallistics {
    /// Starts silent with no held peak.
    pub const fn new() -> Self {
        Self {
            held_peak: None,
            hold_remaining: 0.0,
            level: f32::NEG_INFINITY,
            hold_level: f32::NEG_INFINITY,
        }
    }

    /// Returns the displayed bar level, in dBFS, negative infinity when silent.
    pub const fn level(&self) -> f32 {
        self.level
    }

    /// Returns the peak-hold marker level, in dBFS, negative infinity when silent.
    pub const fn hold(&self) -> f32 {
        self.hold_level
    }

    /// Returns the highest peak since the last reset, in dBFS.
    pub const fn held_peak(&self) -> Option<f32> {
        self.held_peak
    }

    /// Reports whether the held peak is above 0 dBFS, which the readout highlights.
    pub fn over(&self) -> bool {
        self.held_peak.is_some_and(|peak| peak > 0.0)
    }

    /// Returns the held peak with one decimal, signed above 0 dBFS, or "-inf" before any signal.
    pub fn readout_text(&self) -> String {
        self.held_peak.map_or_else(
            || "-inf".into(),
            |peak| format!("{}{peak:.1}", if peak > 0.0 { "+" } else { "" }),
        )
    }

    /// Returns the accessible summary of the current level and the held peak.
    pub fn value_text(&self) -> String {
        if self.held_peak.is_none() {
            return "No signal".into();
        }
        let current = if self.level.is_finite() {
            format!("{:.1} dBFS", self.level)
        } else {
            "silent".into()
        };
        format!("Peak {current}, held {} dBFS", self.readout_text())
    }

    /// Forgets the level, the hold, and the held peak, as when metering stops.
    pub fn clear(&mut self) -> PeakChange {
        let before = *self;
        *self = Self::new();
        self.change_from(&before)
    }

    /// Advances the ballistics by real elapsed seconds and folds in the linear peak measured since the previous frame.
    /// The bar rises instantly to a higher peak, and otherwise falls at its release, never below the new peak,
    /// so it moves every frame while the music moves.
    /// The marker rises with the bar and restarts its hold, and otherwise falls only after the hold runs out.
    pub fn push(&mut self, peak: f32, elapsed_seconds: f64) -> PeakChange {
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
            release(self.level, PEAK_BAR_RELEASE_DB_PER_SECOND, seconds, decibels)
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

/// Returns the level of every scale tick from the bottom of the scale to its top, both ends included.
pub fn scale_ticks() -> impl Iterator<Item = f32> {
    std::iter::successors(Some(PEAK_METER_MIN_DB), |decibels| {
        Some(decibels + PEAK_SCALE_TICK_DB).filter(|next| *next <= PEAK_METER_MAX_DB)
    })
}

/// Returns where a level sits along a meter, from 0 at the bottom of the scale to 1 at its top, clamped.
pub fn peak_meter_proportion(decibels: f32) -> f32 {
    ((decibels - PEAK_METER_MIN_DB) / (PEAK_METER_MAX_DB - PEAK_METER_MIN_DB)).clamp(0.0, 1.0)
}

/// Returns the number of a scale tick, signed above 0 dBFS, such as "+6", "0", or "-24".
#[expect(clippy::cast_possible_truncation, reason = "Scale values are small whole decibels")]
pub fn peak_scale_text(decibels: f32) -> String {
    let rounded = decibels.round() as i32;
    format!("{}{rounded}", if rounded > 0 { "+" } else { "" })
}

/// Returns the scale values that get a number along a scale of the given length,
/// in [`PEAK_SCALE_LABEL_PRIORITY`] order.
/// A number is left out when it would overlap one already placed or run past the scale's ends.
/// `size` measures a number's extent along the scale: its width on a horizontal scale, its height on a vertical one.
pub fn scale_labels(length: f32, vertical: bool, size: impl Fn(&str) -> f32) -> Vec<f32> {
    let mut placed: Vec<ScaleLabelExtent> = Vec::new();
    let mut labels = Vec::new();
    for decibels in PEAK_SCALE_LABEL_PRIORITY {
        let extent_size = size(&peak_scale_text(decibels));
        let proportion = peak_meter_proportion(decibels);
        let position = if vertical {
            length * (1.0 - proportion)
        } else {
            length * proportion
        };
        let start = extent_size
            .mul_add(-0.5, position)
            .clamp(0.0, (length - extent_size).max(0.0));
        let extent = ScaleLabelExtent {
            start,
            end: start + extent_size,
        };
        let overlaps = placed.iter().any(|other| {
            extent.start < other.end + SCALE_LABEL_SPACING && other.start < extent.end + SCALE_LABEL_SPACING
        });
        if !overlaps && extent_size <= length {
            placed.push(extent);
            labels.push(decibels);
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
/// and drops it to silence once it falls below the scale while the floor is silent.
#[expect(
    clippy::cast_possible_truncation,
    reason = "Released levels stay within the f32 decibel range"
)]
fn release(level: f32, rate_per_second: f64, seconds: f64, floor: f32) -> f32 {
    let released = rate_per_second.mul_add(-seconds, f64::from(level)) as f32;
    let result = released.max(floor);
    if result < PEAK_METER_MIN_DB && !floor.is_finite() {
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
        let _ = meter.push(gain(-6.0), 0.0);
        assert_level(meter.level(), -6.0);
        let _ = meter.push(0.0, 0.5);
        assert_level(meter.level(), -18.0);
        // A smaller new peak stops the fall at its own level.
        let _ = meter.push(gain(-20.0), 0.5);
        assert_level(meter.level(), -20.0);
        let _ = meter.push(gain(-3.0), 0.01);
        assert_level(meter.level(), -3.0);
        // Falling below the scale with silence drops the bar to silence.
        let _ = meter.push(0.0, 10.0);
        assert!(meter.level().is_infinite());
    }

    #[test]
    fn the_marker_holds_for_a_second_and_then_falls_at_half_the_bar_rate() {
        let mut meter = PeakBallistics::new();
        let _ = meter.push(gain(-6.0), 0.0);
        let _ = meter.push(0.0, 0.75);
        assert_level(meter.hold(), -6.0);
        assert_level(meter.level(), -24.0);
        let _ = meter.push(0.0, 0.25);
        assert_level(meter.hold(), -6.0);
        let _ = meter.push(0.0, 0.5);
        assert_level(meter.hold(), -12.0);
        // A frame that crosses the end of the hold falls only for the part after it.
        let mut crossing = PeakBallistics::new();
        let _ = crossing.push(gain(-6.0), 0.0);
        let _ = crossing.push(0.0, 1.5);
        assert_level(crossing.hold(), -12.0);
        // A new peak restarts the hold, and the marker never sits below the bar.
        let _ = crossing.push(gain(-1.0), 0.0);
        assert_level(crossing.hold(), -1.0);
        let _ = crossing.push(gain(-1.0), 0.5);
        assert!(crossing.hold() >= crossing.level());
    }

    #[test]
    fn the_held_peak_keeps_the_highest_peak_until_reset_and_highlights_above_zero() {
        let mut meter = PeakBallistics::new();
        assert_eq!(meter.readout_text(), "-inf");
        assert_eq!(meter.value_text(), "No signal");
        let _ = meter.push(gain(-12.0), 0.0);
        let _ = meter.push(gain(-20.0), 0.1);
        assert_eq!(meter.readout_text(), "-12.0");
        assert!(!meter.over());
        let _ = meter.push(gain(1.5), 0.1);
        assert_eq!(meter.readout_text(), "+1.5");
        assert!(meter.over());
        assert_eq!(meter.value_text(), "Peak 1.5 dBFS, held +1.5 dBFS");
        let change = meter.reset_hold();
        assert!(change.announce);
        assert_eq!(meter.held_peak(), None);
        assert_level(meter.level(), 1.5);
        let _ = meter.push(gain(-30.0), 0.1);
        assert_eq!(meter.readout_text(), "-30.0");
        let _ = meter.push(0.0, 20.0);
        assert_eq!(meter.value_text(), "Peak silent, held -30.0 dBFS");
        let change = meter.clear();
        assert!(change.announce);
        assert_eq!(meter, PeakBallistics::new());
    }

    #[test]
    fn invalid_peaks_and_steps_count_as_silence_and_no_time() {
        let mut meter = PeakBallistics::new();
        let _ = meter.push(gain(-6.0), 0.0);
        for peak in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
            let _ = meter.push(peak, 0.0);
            assert_level(meter.level(), -6.0);
        }
        for step in [f64::NAN, f64::INFINITY, -1.0] {
            let _ = meter.push(0.0, step);
            assert_level(meter.level(), -6.0);
        }
        assert_eq!(meter.readout_text(), "-6.0");
    }

    #[test]
    fn a_falling_bar_redraws_every_frame_but_announces_only_readout_and_silence_changes() {
        let mut meter = PeakBallistics::new();
        let first = meter.push(gain(-6.0), 0.0);
        assert_eq!(
            first,
            PeakChange {
                redraw: true,
                announce: true
            }
        );
        for _ in 0..10 {
            let change = meter.push(0.0, 1.0 / 144.0);
            assert!(change.redraw);
            assert!(!change.announce);
        }
        let silent = meter.push(0.0, 10.0);
        assert!(silent.announce);
        // The marker may still fall while the bar is silent, which redraws without announcing.
        let mut quiet = meter;
        let settled = quiet.push(0.0, 10.0);
        assert!(!settled.announce);
        assert_eq!(quiet.push(0.0, 0.0), PeakChange::default());
    }

    #[test]
    fn proportions_and_scale_numbers_cover_the_scale() {
        assert_eq!(peak_meter_proportion(PEAK_METER_MIN_DB).to_bits(), 0.0_f32.to_bits());
        assert_eq!(peak_meter_proportion(PEAK_METER_MAX_DB).to_bits(), 1.0_f32.to_bits());
        assert_eq!(peak_meter_proportion(-100.0).to_bits(), 0.0_f32.to_bits());
        assert_eq!(peak_meter_proportion(12.0).to_bits(), 1.0_f32.to_bits());
        assert!((peak_meter_proportion(0.0) - 48.0 / 54.0).abs() < 1.0e-6);
        assert_eq!(peak_scale_text(6.0), "+6");
        assert_eq!(peak_scale_text(0.0), "0");
        assert_eq!(peak_scale_text(-0.0), "0");
        assert_eq!(peak_scale_text(-24.0), "-24");
        let ticks: Vec<f32> = scale_ticks().collect();
        assert_eq!(ticks.len(), 10);
        assert_eq!(ticks.first().copied(), Some(PEAK_METER_MIN_DB));
        assert_eq!(ticks.last().copied(), Some(PEAK_METER_MAX_DB));
    }

    #[test]
    fn scale_numbers_claim_space_in_priority_order_without_overlapping() {
        // Every number is about 6 pixels per character wide.
        #[expect(clippy::cast_precision_loss, reason = "Short strings")]
        let width = |text: &str| text.len() as f32 * 6.0;
        let wide = scale_labels(540.0, false, width);
        assert_eq!(wide.len(), PEAK_SCALE_LABEL_PRIORITY.len());
        let narrow = scale_labels(300.0, false, width);
        assert_eq!(narrow.get(..3), Some([0.0, -48.0, 6.0].as_slice()));
        // Too close to 0 at this length, +6 gives way to the next number in priority.
        let short = scale_labels(150.0, false, width);
        assert_eq!(short.get(..3), Some([0.0, -48.0, -24.0].as_slice()));
        assert!(short.len() < narrow.len());
        for (length, labels) in [(540.0, &wide), (300.0, &narrow), (150.0, &short)] {
            let mut extents: Vec<(f32, f32)> = labels
                .iter()
                .map(|decibels| {
                    let size = width(&peak_scale_text(*decibels));
                    let start = size
                        .mul_add(-0.5, length * peak_meter_proportion(*decibels))
                        .clamp(0.0, length - size);
                    (start, start + size)
                })
                .collect();
            extents.sort_by(|left, right| left.0.total_cmp(&right.0));
            for pair in extents.windows(2) {
                if let [left, right] = pair {
                    assert!(left.1 + SCALE_LABEL_SPACING <= right.0);
                }
            }
        }
        // A vertical scale places numbers from the bottom, and a scale shorter than a number shows none.
        let vertical = scale_labels(160.0, true, |_| 9.0);
        assert_eq!(vertical.first().copied(), Some(0.0));
        assert_eq!(scale_labels(4.0, true, |_| 9.0), Vec::<f32>::new());
    }
}
