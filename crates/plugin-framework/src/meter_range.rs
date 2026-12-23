//! Range of the peak meters that every editor offers in its settings, saved with the project outside the sound.

use serde::{Deserialize, Serialize};

/// Distance between the ticks of the peak meter scale and between the selectable ends of the meters, in dB.
pub const METER_STEP_DB: i16 = 6;
/// Smallest distance between the ends of the peak meters, in dB.
pub const MINIMUM_METER_SPAN_DB: i16 = 12;
/// Level at the bottom of the peak meters of a new instance, in dBFS.
const DEFAULT_BOTTOM_DB: i16 = -48;
/// Level at the top of the peak meters of a new instance, in dBFS.
const DEFAULT_TOP_DB: i16 = 6;

/// Levels at the two ends of the peak meters and their scale, in dBFS.
///
/// Both ends are always one of their choices and at least [`MINIMUM_METER_SPAN_DB`] apart.
/// Other values in a saved project snap to the nearest choice,
/// so a damaged state never gives the meters an empty or inverted scale.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "SavedMeterRange", into = "SavedMeterRange")]
pub struct MeterRange {
    /// Level at the bottom of the meters.
    bottom: i16,
    /// Level at the top of the meters.
    top: i16,
}

/// Serialized ends of a range, before they snap to the choices.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct SavedMeterRange {
    /// Level at the bottom of the meters.
    bottom: i16,
    /// Level at the top of the meters.
    top: i16,
}

impl MeterRange {
    /// Levels that the bottom of the meters can show, in dBFS, from the lowest.
    pub const BOTTOM_CHOICES: [i16; 7] = [-60, -54, -48, -42, -36, -30, -24];
    /// Levels that the top of the meters can show, in dBFS, from the lowest.
    pub const TOP_CHOICES: [i16; 7] = [-24, -18, -12, -6, 0, 6, 12];

    /// Returns the range with its bottom at the choice nearest to a level.
    /// The top moves up when it would be closer than [`MINIMUM_METER_SPAN_DB`].
    #[must_use]
    pub fn with_bottom(self, decibels: i16) -> Self {
        let bottom = nearest_choice(Self::BOTTOM_CHOICES, decibels);
        Self {
            bottom,
            top: self.top.max(bottom + MINIMUM_METER_SPAN_DB),
        }
    }

    /// Returns the range with its top at the choice nearest to a level.
    /// The bottom moves down when it would be closer than [`MINIMUM_METER_SPAN_DB`].
    #[must_use]
    pub fn with_top(self, decibels: i16) -> Self {
        let top = nearest_choice(Self::TOP_CHOICES, decibels);
        Self {
            bottom: self.bottom.min(top - MINIMUM_METER_SPAN_DB),
            top,
        }
    }

    /// Returns the level at the bottom of the meters.
    #[must_use]
    pub const fn bottom(self) -> i16 {
        self.bottom
    }

    /// Returns the level at the top of the meters.
    #[must_use]
    pub const fn top(self) -> i16 {
        self.top
    }

    /// Returns where a level sits along a meter, from 0 at the bottom of the range to 1 at its top, clamped.
    #[must_use]
    pub fn proportion(self, decibels: f32) -> f32 {
        ((decibels - f32::from(self.bottom)) / f32::from(self.top - self.bottom)).clamp(0.0, 1.0)
    }
}

impl Default for MeterRange {
    fn default() -> Self {
        Self {
            bottom: DEFAULT_BOTTOM_DB,
            top: DEFAULT_TOP_DB,
        }
    }
}

impl From<SavedMeterRange> for MeterRange {
    /// Snaps both ends, and keeps the top when they are too close.
    fn from(saved: SavedMeterRange) -> Self {
        Self::default().with_bottom(saved.bottom).with_top(saved.top)
    }
}

impl Default for SavedMeterRange {
    fn default() -> Self {
        MeterRange::default().into()
    }
}

impl From<MeterRange> for SavedMeterRange {
    fn from(range: MeterRange) -> Self {
        Self {
            bottom: range.bottom,
            top: range.top,
        }
    }
}

/// Returns the choice nearest to a level, the higher one halfway between two.
fn nearest_choice(choices: [i16; 7], decibels: i16) -> i16 {
    let [lowest, .., highest] = choices;
    let steps = (decibels.clamp(lowest, highest) - lowest + METER_STEP_DB / 2) / METER_STEP_DB;
    lowest + steps * METER_STEP_DB
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every pair of selections leaves both ends on their choices and far enough apart.
    #[test]
    fn selecting_an_end_moves_the_other_one_only_when_it_is_too_close() {
        for bottom in MeterRange::BOTTOM_CHOICES {
            for top in MeterRange::TOP_CHOICES {
                let top_last = MeterRange::default().with_bottom(bottom).with_top(top);
                assert_eq!(top_last.top(), top);
                assert_eq!(top_last.bottom(), bottom.min(top - 12));
                let bottom_last = MeterRange::default().with_top(top).with_bottom(bottom);
                assert_eq!(bottom_last.bottom(), bottom);
                assert_eq!(bottom_last.top(), top.max(bottom + 12));
                for range in [top_last, bottom_last] {
                    assert!(MeterRange::BOTTOM_CHOICES.contains(&range.bottom()));
                    assert!(MeterRange::TOP_CHOICES.contains(&range.top()));
                }
            }
        }
    }

    #[test]
    fn proportions_span_the_range_and_clamp_outside_it() {
        let range = MeterRange::default();
        assert_eq!((range.bottom(), range.top()), (-48, 6));
        for (decibels, expected) in [(-100.0, 0.0), (-48.0, 0.0), (-21.0, 0.5), (6.0, 1.0), (12.0, 1.0)] {
            assert_eq!(
                range.proportion(decibels).to_bits(),
                f32::to_bits(expected),
                "{decibels}"
            );
        }
        assert_eq!(range.proportion(f32::NEG_INFINITY).to_bits(), 0.0_f32.to_bits());
    }

    /// Saved ranges load as they are, and missing, unknown, or inverted ends become usable ones.
    #[test]
    fn documents_round_trip_and_damaged_ends_snap() {
        let load = |document: &str| serde_json::from_str::<MeterRange>(document);
        for bottom in MeterRange::BOTTOM_CHOICES {
            let range = MeterRange::default().with_bottom(bottom);
            let document = serde_json::to_string(&range).expect("range");
            assert_eq!(load(&document).expect("range"), range);
        }
        for (document, bottom, top) in [
            ("{}", -48, 6),
            (r#"{"top":0}"#, -48, 0),
            (r#"{"bottom":-1000,"top":1000}"#, -60, 12),
            (r#"{"bottom":-47,"top":-1}"#, -48, 0),
            (r#"{"bottom":-24,"top":-24}"#, -36, -24),
        ] {
            let range = load(document).expect("numbers");
            assert_eq!((range.bottom(), range.top()), (bottom, top), "{document}");
        }
        for document in [r#"{"bottom":"low"}"#, r#"{"floor":-48}"#, "null"] {
            assert!(load(document).is_err(), "{document}");
        }
    }
}
