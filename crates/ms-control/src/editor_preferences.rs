//! Editor choices that a project remembers outside the sound: the peak meters and the stereo scope.

use std::ops::RangeInclusive;
use std::sync::Arc;

use arc_swap::ArcSwap;
use ms_control_dsp::scope::{
    DEFAULT_HISTORY_SECONDS, HISTORY_SPAN_CHOICES, ScopeColors, ScopeDisplay, ScopeGainChoice, ScopeTrace,
};
use plugin_shared_framework::MeterRange;
use serde::{Deserialize, Deserializer, Serialize};

/// Number of displays in the grid layout of the scope: top left, top right, bottom left, and bottom right.
pub const SCOPE_QUADRANT_COUNT: usize = 4;
/// Shortest and longest time constant of the fade of the scope's picture in seconds.
pub const PERSISTENCE_SECONDS: RangeInclusive<f64> = 0.05..=3.0;
/// Time constant of the fade of the scope's picture in a new instance in seconds.
pub const DEFAULT_PERSISTENCE_SECONDS: f64 = 0.3;

/// Every editor choice outside the sound. Missing fields of a document take their fixed defaults.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct EditorPreferences {
    /// Width of the controls without the scope, which older documents save next to the size of the window.
    #[serde(rename = "controls_width", skip_serializing)]
    superseded_width: SupersededNumber,
    /// Levels at the two ends of the peak meters.
    pub meter_range: MeterRange,
    /// Settings of the stereo scope.
    pub scope: ScopePreferences,
}

/// Settings of the stereo scope.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScopePreferences {
    /// Whether the scope is open.
    pub shown: bool,
    /// Whether the scope is stopped.
    pub paused: bool,
    /// Whether the plot shows one display or the grid.
    pub layout: ScopeLayout,
    /// Side of the cards with the controls that the scope stands on.
    pub placement: ScopePlacement,
    /// What the plot shows in the single layout.
    pub display: ScopeDisplay,
    /// What the quadrants of the grid layout show, from the top left to the bottom right.
    pub grid_displays: [ScopeDisplay; SCOPE_QUADRANT_COUNT],
    /// How the picture is drawn.
    pub rendering: ScopeRendering,
    /// What colors the picture.
    pub colors: ScopeColors,
    /// Whether the sample displays connect their samples.
    pub trace: ScopeTrace,
    /// Gain of the sample displays.
    pub gain: ScopeGainChoice,
    /// Time constant of the fade of the picture in seconds, within [`PERSISTENCE_SECONDS`].
    pub persistence_seconds: f64,
    /// Span of the Mid/Side history in seconds, one of [`HISTORY_SPAN_CHOICES`].
    pub history_seconds: f64,
    /// Whether the scope shows its frame rate.
    pub show_fps: bool,
}

/// Remembered choices of an instance, shared by its editor and the state callbacks.
/// Snapshots are coherent and need no live editor.
#[derive(Default)]
pub struct PreferenceStore {
    /// Last validated choices.
    preferences: ArcSwap<EditorPreferences>,
}

/// Number of an older document that is read and dropped, because another field holds what it meant.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct SupersededNumber;

/// Arrangement of the scope's plot.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ScopeLayout {
    /// One display over the whole plot.
    #[default]
    Single,
    /// Four displays in quadrants.
    Grid,
}

/// Side of the cards with the controls that the open scope stands on.
/// Every side but `Auto` stays when the window changes its size.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ScopePlacement {
    /// The side where the scope is larger.
    #[default]
    Auto,
    /// Right of the cards.
    Right,
    /// Left of the cards.
    Left,
    /// Below the cards.
    Below,
    /// Above the cards.
    Above,
}

/// How the scope draws its picture.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ScopeRendering {
    /// Glowing particles that fade out.
    #[default]
    Particles,
    /// Plain dots and lines.
    Solid,
}

impl EditorPreferences {
    /// Returns whether every number is within the range or among the choices that the editor offers.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        PERSISTENCE_SECONDS.contains(&self.scope.persistence_seconds)
            && HISTORY_SPAN_CHOICES.contains(&self.scope.history_seconds)
    }
}

impl ScopePreferences {
    /// Returns the side of the open scope, or none while it is closed.
    #[must_use]
    pub fn open_placement(&self) -> Option<ScopePlacement> {
        self.shown.then_some(self.placement)
    }
}

impl Default for ScopePreferences {
    fn default() -> Self {
        Self {
            shown: false,
            paused: false,
            layout: ScopeLayout::default(),
            placement: ScopePlacement::default(),
            display: ScopeDisplay::Lissajous,
            grid_displays: [
                ScopeDisplay::Lissajous,
                ScopeDisplay::PolarLevel,
                ScopeDisplay::PositionHistogram,
                ScopeDisplay::MidSideHistory,
            ],
            rendering: ScopeRendering::default(),
            colors: ScopeColors::default(),
            trace: ScopeTrace::default(),
            gain: ScopeGainChoice::default(),
            persistence_seconds: DEFAULT_PERSISTENCE_SECONDS,
            history_seconds: DEFAULT_HISTORY_SECONDS,
            show_fps: false,
        }
    }
}

impl PreferenceStore {
    /// Copies the current choices.
    #[must_use]
    pub fn snapshot(&self) -> EditorPreferences {
        **self.preferences.load()
    }

    /// Replaces the choices when they are valid, and returns whether they were.
    pub fn publish(&self, preferences: EditorPreferences) -> bool {
        let valid = preferences.is_valid();
        if valid {
            self.preferences.store(Arc::new(preferences));
        }
        valid
    }
}

impl<'de> Deserialize<'de> for SupersededNumber {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        f64::deserialize(deserializer).map(|_| Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Choices that differ from the defaults in every field.
    fn changed() -> EditorPreferences {
        EditorPreferences {
            superseded_width: SupersededNumber,
            meter_range: MeterRange::default().with_top(0).with_bottom(-60),
            scope: ScopePreferences {
                shown: true,
                paused: true,
                layout: ScopeLayout::Grid,
                placement: ScopePlacement::Above,
                display: ScopeDisplay::PolarSample,
                grid_displays: [ScopeDisplay::MidSideHistory; SCOPE_QUADRANT_COUNT],
                rendering: ScopeRendering::Solid,
                colors: ScopeColors::Phase,
                trace: ScopeTrace::Dots,
                gain: ScopeGainChoice::Decibels18,
                persistence_seconds: 1.37,
                history_seconds: 60.0,
                show_fps: true,
            },
        }
    }

    /// A document without fields has the defaults, and one with some fields changes only those.
    #[test]
    fn missing_fields_use_fixed_defaults() {
        let read = |document: &str| serde_json::from_str::<EditorPreferences>(document).expect("preferences");
        let defaults = EditorPreferences::default();
        assert!(defaults.is_valid());
        assert_eq!(read("{}"), defaults);
        assert_eq!(read(r#"{"scope":{}}"#), defaults);
        let mut expected = defaults;
        expected.scope.shown = true;
        expected.scope.gain = ScopeGainChoice::Decibels6;
        assert_eq!(read(r#"{"scope":{"shown":true,"gain":"Decibels6"}}"#), expected);
    }

    /// Every field survives its document, and only the owning instance sees a publication.
    #[test]
    fn choices_round_trip_and_stay_in_their_instance() {
        let document = serde_json::to_string(&changed()).expect("document");
        let read: EditorPreferences = serde_json::from_str(&document).expect("preferences");
        assert_eq!(read, changed());
        let store = PreferenceStore::default();
        assert!(store.publish(read));
        assert_eq!(store.snapshot(), changed());
        assert_eq!(PreferenceStore::default().snapshot(), EditorPreferences::default());
    }

    /// The width of older documents is read without an effect, and not written again.
    #[test]
    fn the_superseded_width_is_dropped() {
        for width in ["900.5", "739", "0"] {
            let document = format!(r#"{{"controls_width":{width}}}"#);
            let read: EditorPreferences = serde_json::from_str(&document).expect("older preferences");
            assert_eq!(read, EditorPreferences::default());
        }
        let document = serde_json::to_string(&changed()).expect("document");
        assert!(!document.contains("width"));
    }

    /// Unknown fields and names are refused with their document.
    #[test]
    fn malformed_documents_are_refused() {
        for document in [
            r#"{"unknown":1}"#,
            r#"{"controls_width":"800"}"#,
            r#"{"meter_range":{"top":"high"}}"#,
            r#"{"scope":null}"#,
            r#"{"scope":{"unknown":1}}"#,
            r#"{"scope":{"display":"lissajous"}}"#,
            r#"{"scope":{"placement":"Center"}}"#,
            r#"{"scope":{"grid_displays":["Lissajous"]}}"#,
            r#"{"scope":{"shown":1}}"#,
        ] {
            assert!(
                serde_json::from_str::<EditorPreferences>(document).is_err(),
                "{document}"
            );
        }
    }

    /// Numbers that the editor does not offer leave the published choices as they were.
    #[test]
    fn invalid_numbers_leave_the_choices_unchanged() {
        let store = PreferenceStore::default();
        assert!(store.publish(changed()));
        for invalid in [f64::NAN, f64::INFINITY, 0.0, -1.0, 3.01] {
            let mut persistence = changed();
            persistence.scope.persistence_seconds = invalid;
            let mut history = changed();
            history.scope.history_seconds = invalid;
            for preferences in [persistence, history] {
                assert!(!store.publish(preferences), "{invalid}");
                assert_eq!(store.snapshot(), changed());
            }
        }
    }
}
