//! Project states: the committed document, exact round trips, fixed defaults, and transactional rejection.

use ms_control_dsp::scope::HISTORY_SPAN_CHOICES;
use ms_control_plugin_rs::editor_preferences::{EditorPreferences, PERSISTENCE_CHOICES};
use ms_control_plugin_rs::{MsControl, SOUND_SCHEMA, Snapshot};
use plugin_shared_framework::{EditorScale, MAXIMUM_STATE_BYTES, NormalizedValues, PluginDescription as _, StateError};
use proptest::prelude::*;
use serde_json::{Value, json};

/// Committed state of version 1.
const VERSION_ONE: &[u8] = include_bytes!("../documents/state-v1.json");

/// Instance of this plugin.
type Instance = plugin_shared_framework::Instance<MsControl>;

/// Saves an instance.
fn save(instance: &Instance) -> Vec<u8> {
    MsControl::save_state(instance).expect("save")
}

/// Restores a JSON document into an instance.
fn restore(instance: &Instance, document: &Value) -> Result<(), StateError> {
    MsControl::restore_state(instance, &serde_json::to_vec(document)?)
}

/// The committed document fixes every persisted field and the exact bytes of a save.
#[test]
fn the_literal_document_saves_byte_for_byte() {
    let instance = Instance::new();
    MsControl::restore_state(&instance, VERSION_ONE).expect("version-1 state");
    // The committed file is indented, and none of its strings contain whitespace.
    let compact: Vec<u8> = VERSION_ONE
        .iter()
        .copied()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    assert_eq!(String::from_utf8(save(&instance)), String::from_utf8(compact));
}

/// The committed document differs from a new instance in every field, so no field can go missing unnoticed.
#[test]
fn the_literal_document_has_no_default() {
    let document: Value = serde_json::from_slice(VERSION_ONE).expect("document");
    let defaults: Value = serde_json::from_slice(&save(&Instance::new())).expect("defaults");
    assert_eq!(document["version"], defaults["version"]);
    for section in ["/parameters", "/editor/scope", "/geometry"] {
        let fields = document.pointer(section).and_then(Value::as_object).expect("section");
        for (name, value) in fields {
            assert_ne!(
                Some(value),
                defaults.pointer(&format!("{section}/{name}")),
                "{section}/{name}"
            );
        }
    }
    for field in [
        "/comparison/active",
        "/editor_scale",
        "/editor/controls_width",
        "/editor/meter_range/bottom",
        "/editor/meter_range/top",
    ] {
        assert_ne!(document.pointer(field), defaults.pointer(field), "{field}");
    }
}

/// A document with only a version and parameters has the fixed defaults everywhere else, whatever the instance had.
#[test]
fn missing_fields_restore_fixed_defaults() {
    let instance = Instance::new();
    MsControl::restore_state(&instance, VERSION_ONE).expect("version-1 state");
    restore(&instance, &json!({"version": 1, "parameters": {}})).expect("sparse state");
    assert_eq!(instance.parameters.snapshot(), Snapshot::default());
    assert_eq!(instance.parameters.editor.snapshot(), EditorPreferences::default());
    assert_eq!(instance.geometry.scale(), EditorScale::default());
    assert_eq!(save(&instance), save(&Instance::new()));
}

/// A document that is wrong in any place changes nothing.
#[test]
fn invalid_documents_change_nothing() {
    let instance = Instance::new();
    let before = save(&instance);
    let generation = instance.parameters.restore_generation();
    let base: Value = serde_json::from_slice(VERSION_ONE).expect("document");
    for (pointer, value) in [
        ("/version", json!(0)),
        ("/version", json!(2)),
        ("/parameters/mid", json!(1.5)),
        ("/parameters/mid", json!(null)),
        ("/parameters/bands", json!([])),
        ("/parameters/crossovers/2", json!(-0.1)),
        ("/comparison/active", json!(2)),
        ("/comparison/slots/1/values/0", json!(-0.1)),
        ("/comparison/slots/0/values", json!(vec![0.5; 27])),
        ("/comparison/slots/0/values", json!(vec![0.5; 36])),
        ("/geometry/width", json!(1e6)),
        ("/geometry/height", json!(100.0)),
        ("/editor_scale", json!(null)),
        ("/editor/controls_width", json!(739)),
        ("/editor/scope/persistence_seconds", json!(0.31)),
        ("/editor/scope/history_seconds", json!(11)),
        ("/editor/scope/display", json!("Unknown")),
        ("/editor/scope/shown", json!(1)),
    ] {
        let mut invalid = base.clone();
        *invalid.pointer_mut(pointer).expect("field") = value.clone();
        assert!(restore(&instance, &invalid).is_err(), "{pointer}: {value}");
        assert_eq!(save(&instance), before, "{pointer}: {value}");
    }
    let mut unknown = base;
    unknown["unknown"] = json!(1);
    assert!(restore(&instance, &unknown).is_err());
    for bytes in [Vec::new(), b"{".to_vec(), vec![b' '; MAXIMUM_STATE_BYTES + 1]] {
        assert!(MsControl::restore_state(&instance, &bytes).is_err());
    }
    assert_eq!(save(&instance), before);
    assert_eq!(instance.parameters.restore_generation(), generation);
}

/// Presets and comparisons never move the audition controls.
#[test]
fn recalled_sounds_leave_the_audition_controls() {
    let mut values = SOUND_SCHEMA.defaults();
    values.fill(0.25);
    let sound = SOUND_SCHEMA.sound(&values);
    let recalled: Vec<u32> = SOUND_SCHEMA.sound_parameters(&sound).map(|(id, _)| id).collect();
    assert_eq!(recalled.len(), 28);
    for audition in [22, 23, 26, 27, 28, 29, 30, 35] {
        assert!(!recalled.contains(&audition), "{audition}");
    }
}

/// Editor choices that the editor can make.
fn preferences() -> impl Strategy<Value = EditorPreferences> {
    (
        740.0..=1600.0_f64,
        any::<[bool; 3]>(),
        prop::sample::select(PERSISTENCE_CHOICES.to_vec()),
        prop::sample::select(HISTORY_SPAN_CHOICES.to_vec()),
    )
        .prop_map(|(width, [shown, paused, show_fps], persistence, history)| {
            let mut preferences = EditorPreferences {
                controls_width: width,
                ..EditorPreferences::default()
            };
            preferences.scope.shown = shown;
            preferences.scope.paused = paused;
            preferences.scope.show_fps = show_fps;
            preferences.scope.persistence_seconds = persistence;
            preferences.scope.history_seconds = history;
            preferences
        })
}

proptest! {
    /// Every accepted value survives save and restore bit for bit, and a second save writes the same bytes.
    #[test]
    fn states_round_trip(
        values in prop::collection::vec(0.0..=1.0_f64, 36),
        preferences in preferences(),
        width in 740.0..=2022.0_f64,
        height in 456.0..=512.0_f64,
    ) {
        let values: NormalizedValues = values.into_iter().collect();
        let document = json!({
            "version": 1,
            "parameters": Snapshot::from(values),
            "geometry": {"width": width, "height": height},
            "editor": preferences,
        });
        let source = Instance::new();
        restore(&source, &document).expect("generated state");
        prop_assert!(source.parameters.values().has_same_bits(&values));
        prop_assert_eq!(source.parameters.editor.snapshot(), preferences);
        let saved = save(&source);
        let destination = Instance::new();
        MsControl::restore_state(&destination, &saved).expect("saved state");
        prop_assert!(destination.parameters.values().has_same_bits(&values));
        prop_assert_eq!(destination.geometry.snapshot(), source.geometry.snapshot());
        prop_assert_eq!(save(&destination), saved);
    }

    /// Arbitrary bytes never panic, and rejected ones change nothing.
    #[test]
    fn arbitrary_bytes_are_harmless(bytes in prop::collection::vec(any::<u8>(), 0..256)) {
        let instance = Instance::new();
        let before = save(&instance);
        if MsControl::restore_state(&instance, &bytes).is_err() {
            prop_assert_eq!(save(&instance), before);
        }
    }
}
