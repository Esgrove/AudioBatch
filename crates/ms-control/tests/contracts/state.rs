//! Project states: the committed document, exact round trips, fixed defaults, and transactional rejection.

use ms_control_dsp::scope::HISTORY_SPAN_CHOICES;
use ms_control_plugin_rs::editor_preferences::{EditorPreferences, PERSISTENCE_SECONDS};
use ms_control_plugin_rs::{MsControl, SOUND_SCHEMA, Snapshot};
use plugin_shared_framework::{
    EditorScale, LogicalSize, MAXIMUM_STATE_BYTES, NormalizedValues, PluginDescription as _, StateError,
};
use proptest::prelude::*;
use serde_json::{Value, json};

/// Committed state of version 2 with every field.
const CURRENT: &[u8] = include_bytes!("../documents/state-v2.json");
/// Committed state of version 1 from before the scope had a placement.
const VERSION_ONE: &[u8] = include_bytes!("../documents/state-v1.json");
/// Committed state of version 1 that also saves the width of the controls,
/// which the size of the window supersedes.
const CONTROLS_WIDTH: &[u8] = include_bytes!("../documents/state-v1-controls-width.json");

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
    MsControl::restore_state(&instance, CURRENT).expect("version-2 state");
    // The committed file is indented, and none of its strings contain whitespace.
    let compact: Vec<u8> = CURRENT
        .iter()
        .copied()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    assert_eq!(String::from_utf8(save(&instance)), String::from_utf8(compact));
}

/// An older document keeps the whole width of its window, grows to the smallest height,
/// and loses only the width that it saved for the controls.
#[test]
fn documents_with_the_width_of_the_controls_stay_loadable() {
    let mut expected: Value = serde_json::from_slice(CONTROLS_WIDTH).expect("document");
    let instance = Instance::new();
    for (saved, opened) in [(456.0, 512.0), (484.0, 512.0), (512.0, 512.0)] {
        let mut document = expected.clone();
        document["geometry"]["height"] = json!(saved);
        restore(&instance, &document).expect("older state");
        assert_eq!(instance.geometry.snapshot().height, opened);
    }
    expected["editor"]
        .as_object_mut()
        .expect("editor")
        .remove("controls_width");
    expected["editor"]["scope"]["placement"] = json!("Auto");
    assert_eq!(expected["geometry"], json!({"width": 1222.5, "height": 512.0}));
    let saved: Value = serde_json::from_slice(&save(&instance)).expect("saved state");
    add_channel_defaults(&mut expected);
    assert_eq!(saved, expected);
}

/// A document from before the scope had a placement keeps everything else and opens the scope where Auto puts it.
#[test]
fn documents_without_a_placement_stay_loadable() {
    let instance = Instance::new();
    MsControl::restore_state(&instance, VERSION_ONE).expect("older state");
    let mut expected: Value = serde_json::from_slice(VERSION_ONE).expect("document");
    expected["editor"]["scope"]["placement"] = json!("Auto");
    let saved: Value = serde_json::from_slice(&save(&instance)).expect("saved state");
    add_channel_defaults(&mut expected);
    assert_eq!(saved, expected);
}

/// The committed document differs from a new instance in every field, so no field can go missing unnoticed.
#[test]
fn the_literal_document_has_no_default() {
    let document: Value = serde_json::from_slice(CURRENT).expect("document");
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
        ("/version", json!(3)),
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
        ("/geometry/height", json!(1200.5)),
        ("/editor_scale", json!(null)),
        ("/editor/scope/persistence_seconds", json!(3.01)),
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
    assert_eq!(recalled.len(), 40);
    for audition in [22, 23, 26, 27, 28, 29, 30, 35] {
        assert!(!recalled.contains(&audition), "{audition}");
    }
}

/// Editor choices that the editor can make.
fn preferences() -> impl Strategy<Value = EditorPreferences> {
    (
        any::<[bool; 3]>(),
        PERSISTENCE_SECONDS,
        prop::sample::select(HISTORY_SPAN_CHOICES.to_vec()),
    )
        .prop_map(|([shown, paused, show_fps], persistence, history)| {
            let mut preferences = EditorPreferences::default();
            preferences.scope.shown = shown;
            preferences.scope.paused = paused;
            preferences.scope.show_fps = show_fps;
            preferences.scope.persistence_seconds = persistence;
            preferences.scope.history_seconds = history;
            preferences
        })
}

/// Extends each legacy band and every stored sound, including the two preset origin snapshots.
fn add_channel_defaults(document: &mut Value) {
    document["version"] = json!(2);
    for band in document
        .pointer_mut("/parameters/bands")
        .and_then(serde_json::Value::as_array_mut)
        .expect("bands")
    {
        for field in ["swap", "invert_left", "invert_right"] {
            band[field] = json!(0.0);
        }
    }
    for pointer in [
        "/comparison/slots/0/values",
        "/comparison/slots/1/values",
        "/comparison/origins/0/baseline/values",
        "/comparison/origins/0/effective/values",
    ] {
        document
            .pointer_mut(pointer)
            .and_then(Value::as_array_mut)
            .expect("sound")
            .extend([0.0; 12].map(Value::from));
    }
}

/// Earlier states replace all twelve switches, including in the inactive slot and preset origins.
#[test]
fn legacy_channels_are_neutral() {
    let instance = Instance::new();
    MsControl::restore_state(&instance, CURRENT).expect("current state");
    let mut old: Value =
        serde_json::from_slice(include_bytes!("../documents/state-v1-scope-placement.json")).expect("state");
    restore(&instance, &old).expect("older state");
    add_channel_defaults(&mut old);
    assert_eq!(
        serde_json::from_slice::<Value>(&save(&instance)).expect("saved state"),
        old
    );
}

proptest! {
    /// Every accepted value survives save and restore bit for bit, and a second save writes the same bytes.
    #[test]
    fn states_round_trip(
        values in prop::collection::vec(0.0..=1.0_f64, 48),
        preferences in preferences(),
        width in 740.0..=2040.0_f64,
        height in 456.0..=1200.0_f64,
    ) {
        let values: NormalizedValues = values.into_iter().collect();
        let document = json!({
            "version": 2,
            "parameters": Snapshot::from(values),
            "geometry": {"width": width, "height": height},
            "editor": preferences,
        });
        let source = Instance::new();
        restore(&source, &document).expect("generated state");
        prop_assert!(source.parameters.values().has_same_bits(&values));
        prop_assert_eq!(source.parameters.editor.snapshot(), preferences);
        let size = source.geometry.snapshot();
        prop_assert_eq!(size, LogicalSize { width, height: height.max(512.0) });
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
