//! Editor preferences and geometry of the saved document, and restores that overlap audio processing.

use image_control_dsp::{AnalysisTap, ColourMode, DisplayPreferences};
use plugin_shared_framework::{EditorScale, Instance as FrameworkInstance, LogicalSize};

use super::{restore_bytes, save_bytes};
use crate::plugin::{EDITOR_SIZES, ImageControl};

/// Version that the documents of these tests are written with.
const STATE_VERSION: u32 = 3;

/// Instance of this plugin.
type Instance = FrameworkInstance<ImageControl>;

#[test]
fn current_state_roundtrips_preferences_and_fractional_logical_geometry() {
    let instance = Instance::new();
    let Instance {
        parameters,
        shared,
        geometry,
        ..
    } = &instance;
    let sound = serde_json::to_vec(&parameters.snapshot()).expect("sound snapshot");
    shared.set_analysis_tap(AnalysisTap::Pre);
    let display = DisplayPreferences {
        persistence_seconds: 1.25,
        contrast: 0.2,
        color_mode: ColourMode::Phase,
        mel_scale: true,
        solid_rendering: true,
        pan_midpoint_db: 20.0,
        pan_edge_db: 50.0,
        smooth_correlation: false,
        show_fps: true,
        history_seconds: 5.0,
        history_traces: image_control_dsp::HistoryTraces::Width,
        profile_range_db: 60.0,
    };
    assert!(shared.set_display_preferences(display));
    let remembered = LogicalSize::from(EDITOR_SIZES.default).acknowledged(1501, 1201, 1.5, &EDITOR_SIZES.limits());
    geometry.publish(remembered);
    let bytes = save_bytes(&instance).expect("save");
    let json: serde_json::Value = serde_json::from_slice(&bytes).expect("current JSON");
    assert_eq!(json.get("version"), Some(&serde_json::Value::from(STATE_VERSION)));
    assert_eq!(json["tap"], "Pre");
    assert_eq!(json["display"]["color_mode"], "Phase");
    assert_eq!(json["display"]["history_seconds"], 5.0);
    assert_eq!(json["display"]["history_traces"], "Width");
    assert_eq!(json["display"]["profile_range_db"], 60.0);
    shared.set_analysis_tap(AnalysisTap::Post);
    geometry.publish(LogicalSize::from(EDITOR_SIZES.default));
    assert!(shared.set_display_preferences(DisplayPreferences::default()));
    restore_bytes(&instance, &bytes).expect("restore current state");
    assert_eq!(shared.analysis_tap(), AnalysisTap::Pre);
    assert_eq!(shared.display_preferences(), display);
    assert_eq!(geometry.snapshot(), remembered);
    assert_eq!(serde_json::to_vec(&parameters.snapshot()).expect("sound"), sound);
    assert_eq!(save_bytes(&instance).expect("recapture"), bytes);
}

#[test]
fn missing_fields_restore_fixed_defaults_not_previous_instance_choices() {
    let instance = Instance::new();
    let Instance {
        parameters,
        shared,
        geometry,
        ..
    } = &instance;
    geometry.publish(LogicalSize {
        width: 1200.0,
        height: 900.0,
    });
    shared.set_analysis_tap(AnalysisTap::Pre);
    assert!(shared.set_display_preferences(DisplayPreferences {
        persistence_seconds: 2.0,
        contrast: 0.1,
        color_mode: ColourMode::Phase,
        ..DisplayPreferences::default()
    }));
    restore_bytes(&instance, br#"{"version":1,"parameters":{"gain":0.25}}"#).expect("fixed missing defaults");
    assert_eq!(shared.analysis_tap(), AnalysisTap::Post);
    assert_eq!(shared.display_preferences(), DisplayPreferences::default());
    assert_eq!(geometry.snapshot(), LogicalSize::from(EDITOR_SIZES.default));
    assert_eq!(parameters.get(0), Some(0.25));
    restore_bytes(
        &instance,
        br#"{"version":1,"parameters":{},"tap":"Pre","display":{"contrast":0.25,"color_mode":"Phase"}}"#,
    )
    .expect("partial current preferences");
    assert_eq!(shared.analysis_tap(), AnalysisTap::Pre);
    assert_eq!(
        shared.display_preferences(),
        DisplayPreferences {
            contrast: 0.25,
            color_mode: ColourMode::Phase,
            ..DisplayPreferences::default()
        }
    );
    assert_eq!(geometry.snapshot(), LogicalSize::from(EDITOR_SIZES.default));
}

#[test]
fn malformed_editor_state_never_publishes_sound_preferences_or_geometry() {
    let instance = Instance::new();
    let Instance {
        parameters, geometry, ..
    } = &instance;
    geometry.publish(LogicalSize {
        width: 1280.0,
        height: 960.0,
    });
    let before = save_bytes(&instance).expect("capture");
    let generation = parameters.restore_generation();
    for bytes in [
        br#"{"version":1,"parameters":{"gain":0.25},"display":{"persistence_seconds":0}}"#.as_slice(),
        br#"{"version":1,"parameters":{"gain":0.25},"display":{"contrast":1.01}}"#.as_slice(),
        br#"{"version":1,"parameters":{"gain":0.25},"tap":"middle"}"#.as_slice(),
        br#"{"version":1,"parameters":{"gain":0.25},"display":{"color_mode":"random"}}"#.as_slice(),
        br#"{"version":1,"parameters":{"gain":0.25},"display":{"history_seconds":15}}"#.as_slice(),
        br#"{"version":1,"parameters":{"gain":0.25},"display":{"history_traces":"Neither"}}"#.as_slice(),
        br#"{"version":1,"parameters":{"gain":0.25},"display":{"contrast":null}}"#.as_slice(),
        br#"{"version":1,"parameters":{"gain":0.25},"display":{"unknown":true}}"#.as_slice(),
        br#"{"version":1,"parameters":{"gain":0.25},"tap":null}"#.as_slice(),
        br#"{"version":1,"parameters":{"gain":0.25},"display":null}"#.as_slice(),
        br#"{"version":1,"parameters":{"gain":0.25},"editor":{}}"#.as_slice(),
        br#"{"version":1,"parameters":{"gain":2},"tap":"Pre"}"#.as_slice(),
        br#"{"version":99,"parameters":{"gain":0.25}}"#.as_slice(),
    ] {
        assert!(restore_bytes(&instance, bytes).is_err());
        assert_eq!(parameters.restore_generation(), generation);
        assert_eq!(save_bytes(&instance).expect("unchanged"), before);
    }
    for invalid in [
        "null",
        "{}",
        r#"{"width":1200}"#,
        r#"{"width":1200,"height":null}"#,
        r#"{"width":0,"height":900}"#,
        r#"{"width":1200,"height":599}"#,
        r#"{"width":4097,"height":900}"#,
        r#"{"width":1200,"height":4097}"#,
        r#"{"width":1e999,"height":900}"#,
        r#"{"width":1200,"height":900,"unknown":0}"#,
    ] {
        let bytes =
            format!(r#"{{"version":{STATE_VERSION},"parameters":{{"gain":0.25}},"tap":"Pre","geometry":{invalid}}}"#);
        assert!(restore_bytes(&instance, bytes.as_bytes()).is_err());
        assert_eq!(parameters.restore_generation(), generation);
        assert_eq!(save_bytes(&instance).expect("unchanged"), before);
    }
}

#[test]
fn state_restore_completes_without_gui_while_audio_ownership_is_retained() {
    let instance = std::sync::Arc::new(Instance::new());
    let state_instance = std::sync::Arc::clone(&instance);
    let saved = instance
        .audio
        .try_with(|imager| {
            let state_thread = std::thread::spawn(move || {
                restore_bytes(
                    &state_instance,
                    br#"{"version":1,"parameters":{"gain":0.25},"tap":"Pre","geometry":{"width":1200,"height":900}}"#,
                )
                .expect("off-thread state");
                save_bytes(&state_instance).expect("off-thread capture")
            });
            imager.begin_block();
            for _ in 0..64 {
                let _ = imager.process_frame([0.0; 2]);
            }
            state_thread.join().expect("bounded state completion without GUI")
        })
        .expect("audio ownership");
    assert_eq!(instance.parameters.get(0), Some(0.25));
    assert_eq!(
        instance.geometry.snapshot(),
        LogicalSize {
            width: 1200.0,
            height: 900.0
        }
    );
    let other = Instance::new();
    restore_bytes(&other, &saved).expect("new component");
    assert_eq!(other.geometry.snapshot(), instance.geometry.snapshot());
}

/// The editor scale is saved with the project, and a document without a known scale opens unscaled.
#[test]
fn the_editor_scale_round_trips_and_unknown_scales_open_unscaled() {
    let instance = Instance::new();
    for scale in EditorScale::ALL {
        instance.geometry.set_scale(scale);
        let saved = save_bytes(&instance).expect("save");
        let restored = Instance::new();
        restore_bytes(&restored, &saved).expect("recall");
        assert_eq!(restored.geometry.scale(), scale);
        assert_eq!(restored.geometry.snapshot(), instance.geometry.snapshot());
    }
    for document in [
        r#"{"version":3,"parameters":{}}"#,
        r#"{"version":3,"parameters":{},"editor_scale":110}"#,
    ] {
        restore_bytes(&instance, document.as_bytes()).expect("recall");
        assert_eq!(instance.geometry.scale(), EditorScale::Percent100, "{document}");
    }
}
