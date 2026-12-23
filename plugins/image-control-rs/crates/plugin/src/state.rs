//! Format-independent bounded JSON sound, display, and logical editor-geometry persistence.

use image_control_dsp::{AnalysisTap, DisplayPreferences, SharedState};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::editing::{ComparisonState, SoundSnapshot};
use crate::editor_geometry::{EditorGeometry, LogicalSize};
use crate::params::{FullBandSnapshot, Parameters, Snapshot};

/// Largest accepted state payload, independently of its host transport.
pub const MAXIMUM_STATE_BYTES: usize = 16_384;
/// Current parameter and project-state schema, which adds the full-band controls.
/// Unsupported generations are not reinterpreted.
pub const STATE_VERSION: u32 = 2;
/// First project-state schema, from before the full-band controls, loaded with them at their neutral defaults.
const LEGACY_STATE_VERSION: u32 = 1;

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
    #[serde(default)]
    geometry: LogicalSize,
    /// Absent comparisons initialize both slots from the restored sound without library reads or provenance.
    #[serde(default)]
    comparison: Option<ComparisonState>,
    /// Non-sound layout fields use fixed defaults, not the current instance's choices.
    #[serde(default)]
    layout: crate::editor_preferences::LayoutPreferences,
}

/// Failure to decode or transfer bounded state, always outside the audio callback.
#[derive(Debug, Error)]
pub enum StateError {
    /// A stream is missing, failed, or made no progress.
    #[error("The state stream could not transfer the requested bytes")]
    Stream,
    /// A length, version, or normalized value violates the state contract.
    #[error("The state does not satisfy the ImageControl RS format")]
    Invalid,
    /// The JSON payload is malformed.
    #[error("The state JSON is invalid")]
    Json(#[from] serde_json::Error),
}

/// Validates the entire detached document before publishing any live values.
///
/// # Errors
///
/// Returns a JSON error for a malformed document.
/// Rejects an empty or oversized payload, an unsupported version,
/// and invalid parameters, display preferences, geometry, layout, or comparison state as invalid.
pub fn restore_bytes(
    bytes: &[u8],
    parameters: &Parameters,
    shared: &SharedState,
    geometry: &EditorGeometry,
) -> Result<(), StateError> {
    if bytes.is_empty() || bytes.len() > MAXIMUM_STATE_BYTES {
        return Err(StateError::Invalid);
    }
    let state: State = serde_json::from_slice(bytes)?;
    let legacy = state.version == LEGACY_STATE_VERSION;
    if (state.version != STATE_VERSION && !legacy)
        // A version-1 document predates the full-band controls, so it can only describe them as neutral.
        || (legacy
            && (state.parameters.full_band != FullBandSnapshot::default()
                || state
                    .comparison
                    .as_ref()
                    .is_some_and(|comparison| !comparison.has_neutral_full_band())))
        || !state.parameters.is_valid()
        || !state.display.is_valid()
        || !state.geometry.is_valid()
        || !state.layout.is_valid()
    {
        return Err(StateError::Invalid);
    }
    let sound = state.parameters;
    let comparison = state
        .comparison
        .unwrap_or_else(|| ComparisonState::from_sound(SoundSnapshot::capture(&sound)));
    if !comparison.is_valid() {
        return Err(StateError::Invalid);
    }
    if !shared.set_display_preferences(state.display) {
        return Err(StateError::Invalid);
    }
    shared.set_analysis_tap(state.tap);
    parameters.layout.publish_preferences(state.layout);
    let mut editing = parameters
        .editing
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    parameters.restore_values(&sound);
    editing.synchronize(parameters.restore_generation(), &sound);
    editing.restore_comparison(comparison);
    drop(editing);
    geometry.publish(state.geometry);
    shared.invalidate_monitoring();
    Ok(())
}

/// Serializes detached authoritative values and coherent geometry without GUI work.
///
/// # Errors
///
/// Returns a JSON error when serialization fails, and rejects a document larger than the state limit as invalid.
pub fn save_bytes(
    parameters: &Parameters,
    shared: &SharedState,
    geometry: &EditorGeometry,
) -> Result<Vec<u8>, StateError> {
    let (snapshot, comparison) = parameters.with_editing(|editing, snapshot| (*snapshot, editing.comparison(snapshot)));
    let bytes = serde_json::to_vec(&State {
        version: STATE_VERSION,
        parameters: snapshot,
        tap: shared.analysis_tap(),
        display: shared.display_preferences(),
        geometry: geometry.snapshot(),
        comparison: Some(comparison),
        layout: parameters.layout.preferences(),
    })?;
    if bytes.len() > MAXIMUM_STATE_BYTES {
        return Err(StateError::Invalid);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{MAXIMUM_STATE_BYTES, STATE_VERSION, restore_bytes, save_bytes};
    use proptest::strategy::Strategy as _;

    use crate::params::FullBandSnapshot;
    use crate::runtime::Instance;

    /// Detached recall preserves every accepted normalized bit without snapping or plain-unit conversion.
    #[test]
    fn current_sound_precision_survives_repeated_saves_and_recalls() {
        assert_eq!(
            STATE_VERSION, 2,
            "current parameter and project-state format with the full-band controls"
        );
        let instance = Instance::new();
        let document = serde_json::json!({
            "version": STATE_VERSION,
            "parameters": {
                "gain": 0.123_456_789_012_345_6,
                "crossovers": [0.000_001_234_567_89, 0.234_567_891_234_567_8, 0.999_999_999_999_999_9],
                "bands": [{"mid":0.123_456_789,"side":0.765_432_1,"width":0.432_123,
                           "recover":0.123_123,"pan":0.789_123,"solo":0.123}, {}, {}, {}],
                "bypass": 0.123_456_789,
                "delta": 0.987_654_321,
                "mono": 0.567_890_123
            },
            "geometry": {"width": 1200.5, "height": 900.25}
        });
        let bytes = serde_json::to_vec(&document).expect("current document");
        restore_bytes(&bytes, &instance.parameters, &instance.shared, &instance.geometry).expect("recall");
        let original_sound = serde_json::to_vec(&instance.parameters.snapshot()).expect("sound");
        instance.parameters.publish(&instance.shared);
        let crossovers = instance.shared.crossovers().map(f32::to_bits);
        let saved = save_bytes(&instance.parameters, &instance.shared, &instance.geometry).expect("save");
        let value: serde_json::Value = serde_json::from_slice(&saved).expect("current JSON");
        assert_eq!(value["version"], STATE_VERSION);
        assert_eq!(value["parameters"]["gain"], document["parameters"]["gain"]);
        assert_eq!(value["parameters"]["bands"][0], document["parameters"]["bands"][0]);
        assert_eq!(value["parameters"]["crossovers"], document["parameters"]["crossovers"]);
        for _ in 0..8 {
            let generation = instance.parameters.restore_generation();
            restore_bytes(&saved, &instance.parameters, &instance.shared, &instance.geometry).expect("recall");
            assert_eq!(instance.parameters.restore_generation(), generation + 1);
            instance.parameters.publish(&instance.shared);
            assert_eq!(instance.shared.crossovers().map(f32::to_bits), crossovers);
            assert_eq!(
                serde_json::to_vec(&instance.parameters.snapshot()).expect("sound"),
                original_sound
            );
            assert_eq!(
                save_bytes(&instance.parameters, &instance.shared, &instance.geometry).expect("stable"),
                saved
            );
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
            restore_bytes(
                bytes.as_bytes(),
                &instance.parameters,
                &instance.shared,
                &instance.geometry,
            )
            .expect("current crossover recall");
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
        restore_bytes(
            defaults.as_bytes(),
            &instance.parameters,
            &instance.shared,
            &instance.geometry,
        )
        .expect("defaults");
        assert_eq!(
            instance.parameters.snapshot().crossovers,
            crate::params::Snapshot::default().crossovers
        );
        let before = save_bytes(&instance.parameters, &instance.shared, &instance.geometry).expect("before");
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
            assert!(
                restore_bytes(
                    bytes.as_bytes(),
                    &instance.parameters,
                    &instance.shared,
                    &instance.geometry
                )
                .is_err()
            );
            assert_eq!(instance.parameters.restore_generation(), generation);
            assert_eq!(
                save_bytes(&instance.parameters, &instance.shared, &instance.geometry).expect("unchanged"),
                before
            );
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
            compact_bands: true,
            band_height: 350.5,
            spectrogram_hidden: true,
            analysis_stopped: true,
            maximize_spectrogram: true,
        };
        assert!(source.parameters.layout.publish_preferences(preferences));
        let bytes = save_bytes(&source.parameters, &source.shared, &source.geometry).expect("project capture");
        let destination = Instance::new();
        restore_bytes(
            &bytes,
            &destination.parameters,
            &destination.shared,
            &destination.geometry,
        )
        .expect("restore project");
        assert_eq!(destination.parameters.layout.preferences(), preferences);
        let comparison = destination.parameters.with_editing(|editing, snapshot| {
            assert!(!editing.can_undo());
            assert!(!editing.can_redo());
            editing.comparison(snapshot)
        });
        assert_eq!(comparison.slots[0], comparison.slots[1]);
        assert_eq!(
            save_bytes(&destination.parameters, &destination.shared, &destination.geometry).expect("stable"),
            bytes
        );
        let sparse = format!(r#"{{"version":{STATE_VERSION},"parameters":{{"gain":0.125}}}}"#);
        restore_bytes(
            sparse.as_bytes(),
            &destination.parameters,
            &destination.shared,
            &destination.geometry,
        )
        .expect("fixed defaults");
        assert_eq!(
            destination.parameters.layout.preferences(),
            crate::editor_preferences::LayoutPreferences::default()
        );
        destination.parameters.with_editing(|editing, snapshot| {
            let expected = crate::editing::SoundSnapshot::capture(snapshot);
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
        let before = save_bytes(&instance.parameters, &instance.shared, &instance.geometry).expect("before");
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
            assert!(
                restore_bytes(
                    &serde_json::to_vec(&invalid).expect("JSON"),
                    &instance.parameters,
                    &instance.shared,
                    &instance.geometry
                )
                .is_err()
            );
        }
        for version in [0, STATE_VERSION + 1, u32::MAX] {
            let bytes = format!(r#"{{"version":{version},"parameters":{{"gain":0.25}}}}"#);
            assert!(
                restore_bytes(
                    bytes.as_bytes(),
                    &instance.parameters,
                    &instance.shared,
                    &instance.geometry
                )
                .is_err()
            );
        }
        assert_eq!(instance.parameters.restore_generation(), generation);
        assert_eq!(
            save_bytes(&instance.parameters, &instance.shared, &instance.geometry).expect("unchanged"),
            before
        );
    }

    /// Every host transport rejects oversized documents before parsing or publishing values.
    #[test]
    fn oversized_and_empty_payloads_leave_the_instance_unchanged() {
        let instance = Instance::new();
        let before = save_bytes(&instance.parameters, &instance.shared, &instance.geometry).expect("initial state");
        for bytes in [Vec::new(), vec![b' '; MAXIMUM_STATE_BYTES + 1]] {
            assert!(restore_bytes(&bytes, &instance.parameters, &instance.shared, &instance.geometry).is_err());
            assert_eq!(
                save_bytes(&instance.parameters, &instance.shared, &instance.geometry).expect("unchanged state"),
                before
            );
        }
    }

    /// Restores one document into a fresh instance, returning it when the document is accepted.
    fn restored(document: &serde_json::Value) -> Option<Instance> {
        let instance = Instance::new();
        let bytes = serde_json::to_vec(document).expect("document");
        restore_bytes(&bytes, &instance.parameters, &instance.shared, &instance.geometry)
            .ok()
            .map(|()| instance)
    }

    /// Version-1 documents predate the full-band controls, so they load with them neutral,
    /// including the 25-value sounds of their comparison slots and preset baselines.
    #[test]
    fn version_one_documents_load_with_neutral_full_band_controls() {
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
        assert_eq!(snapshot.gain.to_bits(), 0.25_f64.to_bits());
        let comparison = instance
            .parameters
            .with_editing(|editing, snapshot| editing.comparison(snapshot));
        assert!(comparison.has_neutral_full_band());
        let [inactive, _] = &comparison.slots;
        assert_eq!(inactive.values[..25], legacy_sound[..]);

        for invalid in [
            serde_json::json!({"version": 1, "parameters": {"full_band": {"mid": 0.5}}}),
            serde_json::json!({"version": 1, "parameters": {},
                "comparison": {"slots": [{"values": vec![0.5; 28]}, {"values": legacy_sound}], "active": 0,
                               "origins": [null, null]}}),
            serde_json::json!({"version": 3, "parameters": {}}),
            serde_json::json!({"version": 0, "parameters": {}}),
            serde_json::json!({"version": 2, "parameters": {},
                "comparison": {"slots": [{"values": vec![0.5; 26]}, {"values": vec![0.5; 28]}], "active": 0,
                               "origins": [null, null]}}),
        ] {
            assert!(restored(&invalid).is_none(), "{invalid}");
        }
    }

    /// Version-2 documents round-trip non-neutral full-band controls through the parameters and A/B slots.
    #[test]
    fn version_two_full_band_controls_round_trip() {
        let document = serde_json::json!({
            "version": STATE_VERSION,
            "parameters": {"full_band": {"mid": 0.25, "side": 0.75, "width": 0.875}}
        });
        let instance = restored(&document).expect("version-2 state");
        let saved = save_bytes(&instance.parameters, &instance.shared, &instance.geometry).expect("save");
        let value: serde_json::Value = serde_json::from_slice(&saved).expect("JSON");
        assert_eq!(value["version"], 2);
        assert_eq!(value["parameters"]["full_band"], document["parameters"]["full_band"]);
        assert_eq!(
            value["comparison"]["slots"][0]["values"].as_array().map(Vec::len),
            Some(28)
        );
        let reloaded = restored(&value).expect("saved state");
        assert_eq!(
            reloaded.parameters.snapshot().full_band,
            FullBandSnapshot {
                mid: 0.25,
                side: 0.75,
                width: 0.875
            }
        );
    }

    /// The committed version-2 document fixes every persisted field and the exact bytes of a save.
    #[test]
    fn the_literal_version_two_document_saves_byte_for_byte() {
        let document = include_bytes!("../tests/documents/state-v2.json");
        let instance = Instance::new();
        restore_bytes(document, &instance.parameters, &instance.shared, &instance.geometry).expect("version-2 state");
        // The committed file is indented, and none of its strings contain whitespace.
        let compact: Vec<u8> = document
            .iter()
            .copied()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect();
        let saved = save_bytes(&instance.parameters, &instance.shared, &instance.geometry).expect("save");
        assert_eq!(String::from_utf8(saved), String::from_utf8(compact));
    }

    /// The committed version-1 document loads with every value it holds and defaults for the later fields.
    #[test]
    fn the_literal_version_one_document_gains_only_later_defaults() {
        let instance = Instance::new();
        restore_bytes(
            include_bytes!("../tests/documents/state-v1.json"),
            &instance.parameters,
            &instance.shared,
            &instance.geometry,
        )
        .expect("version-1 state");
        let saved = save_bytes(&instance.parameters, &instance.shared, &instance.geometry).expect("save");
        let saved: serde_json::Value = serde_json::from_slice(&saved).expect("saved JSON");
        let mut expected: serde_json::Value =
            serde_json::from_slice(include_bytes!("../tests/documents/state-v1.json")).expect("document JSON");
        let neutral = 5.0 / 6.0;
        expected["version"] = serde_json::json!(2);
        expected["parameters"]["full_band"] = serde_json::json!({"mid": neutral, "side": neutral, "width": 0.5});
        expected["display"]["history_seconds"] = serde_json::json!(10.0);
        expected["display"]["history_traces"] = serde_json::json!("Both");
        for pointer in [
            "/comparison/slots/0/values",
            "/comparison/slots/1/values",
            "/comparison/origins/0/baseline/values",
            "/comparison/origins/0/effective/values",
        ] {
            let values = expected.pointer_mut(pointer).and_then(serde_json::Value::as_array_mut);
            values
                .expect("sound values")
                .extend([neutral, neutral, 0.5].map(serde_json::Value::from));
        }
        assert_eq!(saved, expected);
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

        /// Any valid full-band and band sound survives save and restore bit for bit.
        #[test]
        #[cfg_attr(miri, ignore = "property sweeps run natively")]
        fn arbitrary_sounds_round_trip_exactly(
            full_band in proptest::array::uniform3(normalized()),
            band in proptest::array::uniform6(normalized()),
            gain in normalized(),
        ) {
            let [mid, side, width] = full_band;
            let document = serde_json::json!({
                "version": STATE_VERSION,
                "parameters": {
                    "gain": gain,
                    "bands": [{"mid": band[0], "side": band[1], "width": band[2],
                               "recover": band[3], "pan": band[4], "solo": band[5]}, {}, {}, {}],
                    "full_band": {"mid": mid, "side": side, "width": width}
                }
            });
            let instance = restored(&document).expect("valid state");
            let saved = save_bytes(&instance.parameters, &instance.shared, &instance.geometry).expect("save");
            let reloaded = restored(&serde_json::from_slice(&saved).expect("JSON")).expect("saved state");
            let snapshot = reloaded.parameters.snapshot();
            proptest::prop_assert_eq!(
                [snapshot.full_band.mid, snapshot.full_band.side, snapshot.full_band.width].map(f64::to_bits),
                full_band.map(f64::to_bits)
            );
            proptest::prop_assert_eq!(snapshot.gain.to_bits(), gain.to_bits());
            proptest::prop_assert_eq!(
                save_bytes(&reloaded.parameters, &reloaded.shared, &reloaded.geometry).expect("stable"),
                saved
            );
        }

        /// A full-band value outside the normalized range, or a sound of another length, rejects the whole state.
        #[test]
        #[cfg_attr(miri, ignore = "property sweeps run natively")]
        fn malformed_full_band_documents_are_rejected(
            field in proptest::sample::select(vec!["mid", "side", "width"]),
            value in proptest::prop_oneof![-1.0e6..-1.0e-9_f64, 1.000_000_001..1.0e6_f64],
            length in (0_usize..40).prop_filter("not a sound length", |length| *length != 25 && *length != 28),
        ) {
            let out_of_range = serde_json::json!({
                "version": STATE_VERSION,
                "parameters": {"full_band": {field: value}}
            });
            proptest::prop_assert!(restored(&out_of_range).is_none());
            let wrong_length = serde_json::json!({
                "version": STATE_VERSION,
                "parameters": {},
                "comparison": {"slots": [{"values": vec![0.5; length]}, {"values": vec![0.5; 28]}],
                               "active": 0, "origins": [null, null]}
            });
            proptest::prop_assert!(restored(&wrong_length).is_none());
        }
    }
}
