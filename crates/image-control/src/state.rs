//! Format-independent bounded JSON sound, display, and logical editor-geometry persistence.

use image_control_dsp::{AnalysisTap, DisplayPreferences};
use plugin_shared_framework::{ComparisonState, EditorScale, Instance, LogicalSize, PluginDescription as _};
use serde::{Deserialize, Serialize};

pub use plugin_shared_framework::{MAXIMUM_STATE_BYTES, StateError};

use crate::params::{SOUND_SCHEMA, Snapshot};
use crate::plugin::ImageControl;

#[cfg(test)]
#[path = "state_editor_tests.rs"]
mod state_editor_tests;

/// Detached envelope that never retains a live editor or DSP reference.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct State {
    /// Independent schema generation.
    version: u32,
    /// Normalized sound values with fixed defaults for missing fields.
    parameters: Snapshot,
    /// Selected observational source, unrelated to sound controls.
    #[serde(default)]
    tap: AnalysisTap,
    /// Detached display preferences share their validation and serde representation with the DSP boundary.
    #[serde(default)]
    display: DisplayPreferences,
    /// Logical units do not depend on the state thread's DPI or an attached editor.
    #[serde(default = "default_size")]
    geometry: LogicalSize,
    /// Scale on top of the display scale, in percent.
    #[serde(default)]
    editor_scale: EditorScale,
    /// Absent comparisons initialize both slots from the restored sound without library reads or provenance.
    #[serde(default)]
    comparison: Option<ComparisonState>,
    /// Non-sound layout fields use fixed defaults, not the current instance's choices.
    #[serde(default)]
    layout: crate::editor_preferences::LayoutPreferences,
}

/// Validates the entire detached document before publishing any live values.
///
/// # Errors
///
/// Returns a JSON error for a malformed document.
/// Rejects an empty or oversized payload, an unsupported version,
/// and invalid parameters, display preferences, geometry, layout, or comparison state as invalid.
pub fn restore_bytes(instance: &Instance<ImageControl>, bytes: &[u8]) -> Result<(), StateError> {
    let Instance {
        parameters,
        shared,
        geometry,
        ..
    } = instance;
    if bytes.is_empty() || bytes.len() > MAXIMUM_STATE_BYTES {
        return Err(StateError::Invalid);
    }
    let state: State = serde_json::from_slice(bytes)?;
    let recalled = SOUND_SCHEMA.recalled_sound(state.version, state.parameters.values(), state.comparison)?;
    if !state.display.is_valid() || !state.geometry.is_within(ImageControl::EDITOR_SIZES) || !state.layout.is_valid() {
        return Err(StateError::Invalid);
    }
    if !shared.set_display_preferences(state.display) {
        return Err(StateError::Invalid);
    }
    shared.set_analysis_tap(state.tap);
    parameters.layout.publish_preferences(state.layout);
    parameters.recall(recalled);
    geometry.publish(state.geometry);
    geometry.set_scale(state.editor_scale);
    shared.invalidate_monitoring();
    Ok(())
}

/// Serializes detached authoritative values and coherent geometry without GUI work.
///
/// # Errors
///
/// Returns a JSON error when serialization fails, and rejects a document larger than the state limit as invalid.
pub fn save_bytes(instance: &Instance<ImageControl>) -> Result<Vec<u8>, StateError> {
    let Instance {
        parameters,
        shared,
        geometry,
        ..
    } = instance;
    let (snapshot, comparison) =
        parameters.with_editing(|editing, values| (Snapshot::from(*values), editing.comparison(values)));
    let bytes = serde_json::to_vec(&State {
        version: SOUND_SCHEMA.version(),
        parameters: snapshot,
        tap: shared.analysis_tap(),
        display: shared.display_preferences(),
        geometry: geometry.snapshot(),
        editor_scale: geometry.scale(),
        comparison: Some(comparison),
        layout: parameters.layout.preferences(),
    })?;
    if bytes.len() > MAXIMUM_STATE_BYTES {
        return Err(StateError::Invalid);
    }
    Ok(bytes)
}

/// Returns the editor size of a document that does not carry one.
fn default_size() -> LogicalSize {
    ImageControl::EDITOR_SIZES.default.into()
}

#[cfg(test)]
mod tests {
    use super::{MAXIMUM_STATE_BYTES, restore_bytes, save_bytes};
    use image_control_dsp::{CrossoverSlope, PhaseMode, PhaseSelection};
    use proptest::strategy::Strategy as _;

    use crate::params::FullBandSnapshot;
    use crate::params::SOUND_SCHEMA;
    use crate::plugin::ImageControl;

    /// Instance of this plugin.
    type Instance = plugin_shared_framework::Instance<ImageControl>;

    /// Version that the documents of these tests are written with.
    const STATE_VERSION: u32 = 4;

    /// Detached recall preserves every accepted normalized bit without snapping or plain-unit conversion.
    #[test]
    fn current_sound_precision_survives_repeated_saves_and_recalls() {
        assert_eq!(
            SOUND_SCHEMA.version(),
            STATE_VERSION,
            "current parameter and project-state format with Phase and Slope"
        );
        let instance = Instance::new();
        let document = serde_json::json!({
            "version": STATE_VERSION,
            "parameters": {
                "gain": 0.123_456_789_012_345_6,
                "crossovers": [0.000_001_234_567_89, 0.234_567_891_234_567_8, 0.999_999_999_999_999_9],
                "bands": [{"mid":0.123_456_789,"side":0.765_432_1,"width":0.432_123,
                           "recover":0.123_123,"pan":0.789_123,"solo":0.123,"swap":0.1,"invert_left":0.2,"invert_right":0.3}, {}, {}, {}],
                "bypass": 0.123_456_789,
                "delta": 0.987_654_321,
                "mono": 0.567_890_123
            },
            "geometry": {"width": 1200.5, "height": 900.25}
        });
        let bytes = serde_json::to_vec(&document).expect("current document");
        restore_bytes(&instance, &bytes).expect("recall");
        let original_sound = serde_json::to_vec(&instance.parameters.snapshot()).expect("sound");
        instance.parameters.publish(&instance.shared);
        let crossovers = instance.shared.crossovers().map(f32::to_bits);
        let saved = save_bytes(&instance).expect("save");
        let value: serde_json::Value = serde_json::from_slice(&saved).expect("current JSON");
        assert_eq!(value["version"], STATE_VERSION);
        assert_eq!(value["parameters"]["gain"], document["parameters"]["gain"]);
        assert_eq!(value["parameters"]["bands"][0], document["parameters"]["bands"][0]);
        assert_eq!(value["parameters"]["crossovers"], document["parameters"]["crossovers"]);
        for _ in 0..8 {
            let generation = instance.parameters.restore_generation();
            restore_bytes(&instance, &saved).expect("recall");
            assert_eq!(instance.parameters.restore_generation(), generation + 1);
            instance.parameters.publish(&instance.shared);
            assert_eq!(instance.shared.crossovers().map(f32::to_bits), crossovers);
            assert_eq!(
                serde_json::to_vec(&instance.parameters.snapshot()).expect("sound"),
                original_sound
            );
            assert_eq!(save_bytes(&instance).expect("stable"), saved);
        }
    }

    /// Current crossovers survive a dense normalized grid without a state-specific mapping or quantization.
    #[test]
    fn current_crossovers_preserve_the_full_normalized_domain() {
        let instance = Instance::new();
        for step in 0..=4096 {
            let normalized = f64::from(step) / 4096.0;
            let bytes = format!(
                r#"{{"version":{STATE_VERSION},"parameters":{{"crossovers":[{normalized},{normalized},{normalized}]}}}}"#
            );
            restore_bytes(&instance, bytes.as_bytes()).expect("current crossover recall");
            assert_eq!(
                instance.parameters.snapshot().crossovers.map(f64::to_bits),
                [normalized.to_bits(); 3]
            );
        }
    }

    /// Missing fields use fixed defaults, while invalid explicit arrays reject before any publication.
    #[test]
    fn current_crossovers_validate_transactionally() {
        let instance = Instance::new();
        let defaults = format!(r#"{{"version":{STATE_VERSION},"parameters":{{}}}}"#);
        restore_bytes(&instance, defaults.as_bytes()).expect("defaults");
        assert_eq!(
            instance.parameters.snapshot().crossovers,
            crate::params::Snapshot::default().crossovers
        );
        let before = save_bytes(&instance).expect("before");
        let generation = instance.parameters.restore_generation();
        for invalid in [
            "null",
            "[]",
            "[0,0]",
            "[0,0,0,0]",
            "[-0.1,0.5,1]",
            "[0,0.5,1.1]",
            "[0,1e999,1]",
        ] {
            let bytes = format!(
                r#"{{"version":{STATE_VERSION},"parameters":{{"gain":0.25,"crossovers":{invalid}}},"tap":"Pre"}}"#
            );
            assert!(restore_bytes(&instance, bytes.as_bytes()).is_err());
            assert_eq!(instance.parameters.restore_generation(), generation);
            assert_eq!(save_bytes(&instance).expect("unchanged"), before);
        }
    }

    /// Project comparisons and layout round trip without filesystem work, and recalls clear transient history.
    #[test]
    fn comparisons_and_layout_roundtrip_with_fixed_missing_defaults() {
        let source = Instance::new();
        source.parameters.set(0, 0.25);
        source.parameters.with_editing(|editing, snapshot| {
            editing.begin();
            editing.copy(snapshot);
            editing.end(snapshot);
        });
        let preferences = crate::editor_preferences::LayoutPreferences {
            linked: [false, true, false, true],
            toolbar_shown: false,
            correlation_shown: false,
            history_shown: true,
            full_band_panel_shown: true,
            full_band_history_shown: false,
            compact_bands: true,
            band_height: 350.5,
            spectrogram_hidden: true,
            analysis_stopped: true,
            maximize_spectrogram: true,
            position_profile_shown: true,
            meter_range: plugin_shared_framework::MeterRange::default().with_top(12),
        };
        assert!(source.parameters.layout.publish_preferences(preferences));
        let bytes = save_bytes(&source).expect("project capture");
        let destination = Instance::new();
        restore_bytes(&destination, &bytes).expect("restore project");
        assert_eq!(destination.parameters.layout.preferences(), preferences);
        let comparison = destination.parameters.with_editing(|editing, snapshot| {
            assert!(!editing.can_undo());
            assert!(!editing.can_redo());
            editing.comparison(snapshot)
        });
        assert_eq!(comparison.slots[0], comparison.slots[1]);
        assert_eq!(save_bytes(&destination).expect("stable"), bytes);
        let sparse = format!(r#"{{"version":{STATE_VERSION},"parameters":{{"gain":0.125}}}}"#);
        restore_bytes(&destination, sparse.as_bytes()).expect("fixed defaults");
        assert_eq!(
            destination.parameters.layout.preferences(),
            crate::editor_preferences::LayoutPreferences::default()
        );
        destination.parameters.with_editing(|editing, snapshot| {
            let expected = crate::params::SOUND_SCHEMA.sound(snapshot);
            let comparison = editing.comparison(snapshot);
            assert_eq!(comparison.slots, [expected; 2]);
            assert_eq!(comparison.active, 0);
            assert_eq!(comparison.origins, [None, None]);
        });
    }

    /// Rejected metadata and schema generations leave values, preferences, geometry, and recall identity untouched.
    #[test]
    fn unsupported_versions_and_invalid_metadata_are_transactional() {
        let instance = Instance::new();
        let before = save_bytes(&instance).expect("before");
        let generation = instance.parameters.restore_generation();
        let base: serde_json::Value = serde_json::from_slice(&before).expect("document");
        let invalid_fields = [
            ("/comparison/active", serde_json::json!(2)),
            ("/comparison/slots/1/values/0", serde_json::json!(-0.1)),
            (
                "/comparison/origins/0",
                serde_json::json!({"id":"", "name":"Invalid", "baseline":base["comparison"]["slots"][0]}),
            ),
            ("/layout/band_height", serde_json::json!(0)),
            ("/layout/maximize_spectrogram", serde_json::json!(1)),
            ("/display/pan_edge_db", serde_json::json!(12)),
        ];
        for (pointer, value) in invalid_fields {
            let mut invalid = base.clone();
            *invalid.pointer_mut(pointer).expect("field") = value;
            invalid["parameters"]["gain"] = serde_json::json!(0.25);
            assert!(restore_bytes(&instance, &serde_json::to_vec(&invalid).expect("JSON")).is_err());
        }
        for version in [0, STATE_VERSION + 1, u32::MAX] {
            let bytes = format!(r#"{{"version":{version},"parameters":{{"gain":0.25}}}}"#);
            assert!(restore_bytes(&instance, bytes.as_bytes()).is_err());
        }
        assert_eq!(instance.parameters.restore_generation(), generation);
        assert_eq!(save_bytes(&instance).expect("unchanged"), before);
    }

    /// Every host transport rejects oversized documents before parsing or publishing values.
    #[test]
    fn oversized_and_empty_payloads_leave_the_instance_unchanged() {
        let instance = Instance::new();
        let before = save_bytes(&instance).expect("initial state");
        for bytes in [Vec::new(), vec![b' '; MAXIMUM_STATE_BYTES + 1]] {
            assert!(restore_bytes(&instance, &bytes).is_err());
            assert_eq!(save_bytes(&instance).expect("unchanged state"), before);
        }
    }

    /// Restores one document into a fresh instance, returning it when the document is accepted.
    fn restored(document: &serde_json::Value) -> Option<Instance> {
        let instance = Instance::new();
        let bytes = serde_json::to_vec(document).expect("document");
        restore_bytes(&instance, &bytes).ok().map(|()| instance)
    }

    /// Version-1 documents predate the full-band controls, so they load with them neutral,
    /// including the 25-value sounds of their comparison slots and preset baselines.
    /// Phase and Slope load as linear phase and 24 dB per octave.
    #[test]
    fn version_one_documents_load_with_neutral_later_controls() {
        let legacy_sound: Vec<f64> = (0..25).map(|index| f64::from(index) / 32.0).collect();
        let document = serde_json::json!({
            "version": 1,
            "parameters": {"gain": 0.25, "mono": 1.0},
            "comparison": {
                "slots": [{"values": legacy_sound}, {"values": legacy_sound}],
                "active": 1,
                "origins": [null, {"id": "0123456789abcdef0123456789abcdef", "name": "Legacy", "baseline": {"values": legacy_sound}}]
            }
        });
        let instance = restored(&document).expect("version-1 state");
        let snapshot = instance.parameters.snapshot();
        assert_eq!(snapshot.full_band, FullBandSnapshot::default());
        assert_eq!([snapshot.phase, snapshot.slope], [0.0; 2]);
        assert_eq!(snapshot.gain.to_bits(), 0.25_f64.to_bits());
        let comparison = instance
            .parameters
            .with_editing(|editing, snapshot| editing.comparison(snapshot));
        let mut neutral = [0.0; 17];
        neutral[..3].copy_from_slice(&[5.0 / 6.0, 5.0 / 6.0, 0.5]);
        let [inactive, active] = &comparison.slots;
        assert_eq!(inactive.values[25..], neutral);
        assert_eq!(active.values[25..], neutral);
        let origin = comparison.origins[1].as_ref().expect("origin");
        assert_eq!(origin.baseline.values[25..], neutral);
        assert_eq!(inactive.values[..25], legacy_sound[..]);

        for invalid in [
            serde_json::json!({"version": 1, "parameters": {"full_band": {"mid": 0.5}}}),
            serde_json::json!({"version": 1, "parameters": {},
                "comparison": {"slots": [{"values": vec![0.5; 28]}, {"values": legacy_sound}], "active": 0,
                               "origins": [null, null]}}),
            serde_json::json!({"version": 1, "parameters": {"phase": 1.0}}),
            serde_json::json!({"version": 2, "parameters": {"phase": 1.0}}),
            serde_json::json!({"version": 2, "parameters": {"slope": 1.0}}),
            serde_json::json!({"version": 5, "parameters": {}}),
            serde_json::json!({"version": 3, "parameters": {"bands":[{"swap":1.0},{},{},{}]}}),
            serde_json::json!({"version": 0, "parameters": {}}),
            serde_json::json!({"version": 2, "parameters": {},
                "comparison": {"slots": [{"values": vec![0.5; 26]}, {"values": vec![0.5; 28]}], "active": 0,
                               "origins": [null, null]}}),
        ] {
            assert!(restored(&invalid).is_none(), "{invalid}");
        }
    }

    /// Current documents round-trip the full-band controls, Phase, and Slope through the parameters and A/B slots.
    #[test]
    fn later_controls_round_trip_in_the_current_version() {
        let document = serde_json::json!({
            "version": STATE_VERSION,
            "parameters": {"full_band": {"mid": 0.25, "side": 0.75, "width": 0.875}, "phase": 1.0, "slope": 1.0}
        });
        let instance = restored(&document).expect("current state");
        let saved = save_bytes(&instance).expect("save");
        let value: serde_json::Value = serde_json::from_slice(&saved).expect("JSON");
        assert_eq!(value["version"], STATE_VERSION);
        for field in ["full_band", "phase", "slope"] {
            assert_eq!(value["parameters"][field], document["parameters"][field]);
        }
        assert_eq!(
            value["comparison"]["slots"][0]["values"].as_array().map(Vec::len),
            Some(42)
        );
        let reloaded = restored(&value).expect("saved state");
        let snapshot = reloaded.parameters.snapshot();
        assert_eq!(
            snapshot.full_band,
            FullBandSnapshot {
                mid: 0.25,
                side: 0.75,
                width: 0.875
            }
        );
        assert_eq!([snapshot.phase, snapshot.slope], [1.0; 2]);
    }

    /// Both choices reach the processor with the next publication, each with its own entry.
    #[test]
    fn restored_choices_reach_the_processor() {
        for (phase, slope, expected) in [
            (0.0, 0.0, PhaseSelection::default()),
            (
                1.0,
                0.0,
                PhaseSelection {
                    mode: PhaseMode::Minimum,
                    slope: CrossoverSlope::Decibels24,
                },
            ),
            (
                0.0,
                1.0,
                PhaseSelection {
                    mode: PhaseMode::Linear,
                    slope: CrossoverSlope::Decibels48,
                },
            ),
        ] {
            let document = serde_json::json!({
                "version": STATE_VERSION,
                "parameters": {"phase": phase, "slope": slope}
            });
            let instance = restored(&document).expect("current state");
            instance.parameters.publish(&instance.shared);
            assert_eq!(instance.shared.phase(), expected);
            assert_eq!(instance.parameters.phase_mode(), expected.mode);
        }
    }

    /// The committed document with the profile range fixes every persisted field and the exact bytes of a save.
    #[test]
    fn the_literal_version_four_document_saves_byte_for_byte() {
        let document = include_bytes!("../tests/documents/state-v4.json");
        let instance = Instance::new();
        restore_bytes(&instance, document).expect("version-4 state");
        // The committed file is indented, and none of its strings contain whitespace.
        let compact: Vec<u8> = document
            .iter()
            .copied()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect();
        let saved = save_bytes(&instance).expect("save");
        assert_eq!(String::from_utf8(saved), String::from_utf8(compact));
    }

    /// Legacy switches are off in the current sound, both slots and both preset origin snapshots.
    fn add_channel_defaults(expected: &mut serde_json::Value) {
        expected["version"] = serde_json::json!(STATE_VERSION);
        for band in expected
            .pointer_mut("/parameters/bands")
            .and_then(serde_json::Value::as_array_mut)
            .expect("bands")
        {
            for field in ["swap", "invert_left", "invert_right"] {
                band[field] = serde_json::json!(0.0);
            }
        }
        for pointer in [
            "/comparison/slots/0/values",
            "/comparison/slots/1/values",
            "/comparison/origins/0/baseline/values",
            "/comparison/origins/0/effective/values",
        ] {
            expected
                .pointer_mut(pointer)
                .and_then(serde_json::Value::as_array_mut)
                .expect("sound")
                .extend([0.0; 12].map(serde_json::Value::from));
        }
    }

    /// Both version-3 documents gain only the missing defaults.
    #[test]
    fn version_three_gains_neutral_channel_switches() {
        for document in [
            include_bytes!("../tests/documents/state-v3.json").as_slice(),
            include_bytes!("../tests/documents/state-v3-profile-range.json"),
        ] {
            let instance = Instance::new();
            restore_bytes(&instance, document).expect("older version-3 state");
            let saved: serde_json::Value =
                serde_json::from_slice(&save_bytes(&instance).expect("save")).expect("saved JSON");
            let mut expected: serde_json::Value = serde_json::from_slice(document).expect("document JSON");
            if expected["display"].get("profile_range_db").is_none() {
                expected["display"]["profile_range_db"] = serde_json::json!(36.0);
            }
            add_channel_defaults(&mut expected);
            assert_eq!(saved, expected);
        }
    }

    /// Restores a committed older document and compares its save with the document itself,
    /// brought to the current version with Linear, 24 dB per octave, an unscaled editor,
    /// and the values that its sounds lack.
    fn assert_only_later_defaults(document: &[u8], mut expected: serde_json::Value, added_values: &[f64]) {
        let instance = Instance::new();
        restore_bytes(&instance, document).expect("older state");
        let saved = save_bytes(&instance).expect("save");
        let saved: serde_json::Value = serde_json::from_slice(&saved).expect("saved JSON");
        expected["parameters"]["phase"] = serde_json::json!(0.0);
        expected["parameters"]["slope"] = serde_json::json!(0.0);
        expected["editor_scale"] = serde_json::json!(100);
        expected["layout"]["full_band_history_shown"] = serde_json::json!(true);
        expected["layout"]["position_profile_shown"] = serde_json::json!(false);
        expected["display"]["profile_range_db"] = serde_json::json!(36.0);
        expected["layout"]["meter_range"] = serde_json::json!({"bottom": -48, "top": 6});
        for pointer in [
            "/comparison/slots/0/values",
            "/comparison/slots/1/values",
            "/comparison/origins/0/baseline/values",
            "/comparison/origins/0/effective/values",
        ] {
            let values = expected.pointer_mut(pointer).and_then(serde_json::Value::as_array_mut);
            values
                .expect("sound values")
                .extend(added_values.iter().copied().map(serde_json::Value::from));
        }
        add_channel_defaults(&mut expected);
        assert_eq!(saved, expected);
    }

    /// The committed version-1 document loads with every value it holds and defaults for the later fields.
    #[test]
    fn the_literal_version_one_document_gains_only_later_defaults() {
        let document = include_bytes!("../tests/documents/state-v1.json");
        let mut expected: serde_json::Value = serde_json::from_slice(document).expect("document JSON");
        let neutral = 5.0 / 6.0;
        expected["parameters"]["full_band"] = serde_json::json!({"mid": neutral, "side": neutral, "width": 0.5});
        expected["display"]["history_seconds"] = serde_json::json!(10.0);
        expected["display"]["history_traces"] = serde_json::json!("Both");
        assert_only_later_defaults(document, expected, &[neutral, neutral, 0.5, 0.0, 0.0]);
    }

    /// The committed version-2 document loads with every value it holds, linear phase, and 24 dB per octave.
    #[test]
    fn the_literal_version_two_document_gains_only_the_choices() {
        let document = include_bytes!("../tests/documents/state-v2.json");
        let expected = serde_json::from_slice(document).expect("document JSON");
        assert_only_later_defaults(document, expected, &[0.0, 0.0]);
    }

    /// Normalized sound values, including both endpoints.
    fn normalized() -> impl proptest::strategy::Strategy<Value = f64> {
        proptest::prop_oneof![
            proptest::strategy::Just(0.0),
            proptest::strategy::Just(1.0),
            0.0..=1.0_f64
        ]
    }

    proptest::proptest! {
        #![proptest_config(proptest::test_runner::Config::with_cases(64))]

        /// Any valid full-band, band, Phase, and Slope sound survives save and restore bit for bit.
        #[test]
        #[cfg_attr(miri, ignore = "property sweeps run natively")]
        fn arbitrary_sounds_round_trip_exactly(
            full_band in proptest::array::uniform3(normalized()),
            band in proptest::array::uniform6(normalized()),
            choices in proptest::array::uniform2(normalized()),
            gain in normalized(),
        ) {
            let [mid, side, width] = full_band;
            let document = serde_json::json!({
                "version": STATE_VERSION,
                "parameters": {
                    "gain": gain,
                    "bands": [{"mid": band[0], "side": band[1], "width": band[2],
                               "recover": band[3], "pan": band[4], "solo": band[5]}, {}, {}, {}],
                    "full_band": {"mid": mid, "side": side, "width": width},
                    "phase": choices[0],
                    "slope": choices[1]
                }
            });
            let instance = restored(&document).expect("valid state");
            let saved = save_bytes(&instance).expect("save");
            let reloaded = restored(&serde_json::from_slice(&saved).expect("JSON")).expect("saved state");
            let snapshot = reloaded.parameters.snapshot();
            proptest::prop_assert_eq!(
                [snapshot.full_band.mid, snapshot.full_band.side, snapshot.full_band.width].map(f64::to_bits),
                full_band.map(f64::to_bits)
            );
            proptest::prop_assert_eq!([snapshot.phase, snapshot.slope].map(f64::to_bits), choices.map(f64::to_bits));
            proptest::prop_assert_eq!(snapshot.gain.to_bits(), gain.to_bits());
            proptest::prop_assert_eq!(
                save_bytes(&reloaded).expect("stable"),
                saved
            );
        }

        /// A full-band value outside the normalized range, or a sound of another length, rejects the whole state.
        #[test]
        #[cfg_attr(miri, ignore = "property sweeps run natively")]
        fn malformed_full_band_documents_are_rejected(
            field in proptest::sample::select(vec!["mid", "side", "width"]),
            value in proptest::prop_oneof![-1.0e6..-1.0e-9_f64, 1.000_000_001..1.0e6_f64],
            length in (0_usize..50).prop_filter("not a sound length", |length| ![25, 28, 30, 42].contains(length)),
        ) {
            let out_of_range = serde_json::json!({
                "version": STATE_VERSION,
                "parameters": {"full_band": {field: value}}
            });
            proptest::prop_assert!(restored(&out_of_range).is_none());
            let wrong_length = serde_json::json!({
                "version": STATE_VERSION,
                "parameters": {},
                "comparison": {"slots": [{"values": vec![0.5; length]}, {"values": vec![0.5; 30]}],
                               "active": 0, "origins": [null, null]}
            });
            proptest::prop_assert!(restored(&wrong_length).is_none());
        }
    }
}
