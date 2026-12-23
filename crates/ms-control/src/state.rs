//! The saved document of an instance: its sound with the comparison, and its editor choices, as bounded JSON.

use plugin_shared_framework::{
    ComparisonState, EditorScale, Instance, LogicalSize, MAXIMUM_STATE_BYTES, PluginDescription as _, StateError,
};
use serde::{Deserialize, Serialize};

use crate::editor_preferences::EditorPreferences;
use crate::params::{SOUND_SCHEMA, Snapshot};
use crate::plugin::MsControl;

/// Smallest editor height of older documents, whose height followed the band count.
const SUPERSEDED_MINIMUM_HEIGHT: f64 = 456.0;

/// Everything that a project stores, detached from live editors and processing.
/// Missing fields other than the version and the parameters take their fixed defaults.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct State {
    /// Version of the sound.
    version: u32,
    /// Every parameter value, the audition controls included.
    parameters: Snapshot,
    /// Both comparison slots. Without them, both start from the parameters.
    #[serde(default)]
    comparison: Option<ComparisonState>,
    /// Size of the editor content in logical units.
    #[serde(default = "default_size")]
    geometry: LogicalSize,
    /// Scale of the editor on top of the display scale.
    #[serde(default)]
    editor_scale: EditorScale,
    /// Further editor choices.
    #[serde(default)]
    editor: EditorPreferences,
}

/// Validates a complete document, and then publishes its sound and its editor choices.
///
/// # Errors
///
/// Returns a JSON error for a malformed document, and [`StateError::Invalid`] for an empty or oversized one,
/// an unsupported version, or a value outside its range. Every error leaves the instance unchanged.
pub fn restore_bytes(instance: &Instance<MsControl>, bytes: &[u8]) -> Result<(), StateError> {
    if bytes.is_empty() || bytes.len() > MAXIMUM_STATE_BYTES {
        return Err(StateError::Invalid);
    }
    let state: State = serde_json::from_slice(bytes)?;
    let recalled = SOUND_SCHEMA.recalled_sound(state.version, state.parameters.values(), state.comparison)?;
    let geometry = opened_size(state.geometry);
    if !geometry.is_within(MsControl::EDITOR_SIZES) || !instance.parameters.editor.publish(state.editor) {
        return Err(StateError::Invalid);
    }
    instance.parameters.recall(recalled);
    instance.geometry.publish(geometry);
    instance.geometry.set_scale(state.editor_scale);
    instance.shared.invalidate_monitoring();
    Ok(())
}

/// Serializes the current sound and editor choices without waiting for an editor.
///
/// # Errors
///
/// Returns a JSON error when the serialization fails, and [`StateError::Invalid`] for a document over the size limit.
pub fn save_bytes(instance: &Instance<MsControl>) -> Result<Vec<u8>, StateError> {
    let (parameters, comparison) = instance
        .parameters
        .with_editing(|editing, values| (Snapshot::from(*values), editing.comparison(values)));
    let bytes = serde_json::to_vec(&State {
        version: SOUND_SCHEMA.version(),
        parameters,
        comparison: Some(comparison),
        geometry: instance.geometry.snapshot(),
        editor_scale: instance.geometry.scale(),
        editor: instance.parameters.editor.snapshot(),
    })?;
    if bytes.len() > MAXIMUM_STATE_BYTES {
        return Err(StateError::Invalid);
    }
    Ok(bytes)
}

/// Returns the size that the editor opens at for a saved one.
/// The heights of older documents with fewer bands are below the smallest one, and grow to it.
fn opened_size(saved: LogicalSize) -> LogicalSize {
    let smallest = f64::from(MsControl::EDITOR_SIZES.minimum.height);
    if (SUPERSEDED_MINIMUM_HEIGHT..smallest).contains(&saved.height) {
        LogicalSize {
            height: smallest,
            ..saved
        }
    } else {
        saved
    }
}

/// Returns the editor size of a document without one.
fn default_size() -> LogicalSize {
    MsControl::EDITOR_SIZES.default.into()
}
