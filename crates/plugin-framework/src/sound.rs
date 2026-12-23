//! Detached sounds, the A/B comparison that projects save, and the errors of loading them.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::schema::SoundSchema;
use crate::values::NormalizedValues;

/// Largest accepted state payload, independently of its host transport.
pub const MAXIMUM_STATE_BYTES: usize = 16_384;
/// Longest accepted preset name in bytes.
const MAXIMUM_NAME_BYTES: usize = 120;

/// The sound of a plugin in stable host-id order, with its audition controls omitted.
///
/// A sound read from a document keeps the length it was saved with
/// until [`SoundSchema::complete_sound`] adds the parameters of later versions.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SoundSnapshot {
    /// Exact normalized values preserve accepted readback and legacy off-grid settings.
    pub values: NormalizedValues,
}

/// Project-owned identity and baseline never retain a library path or an accepted filesystem revision.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PresetOrigin {
    /// Stable preset identity, separate from its library revision.
    pub id: String,
    /// Display name survives removal of the library entry.
    pub name: String,
    /// Source sound remains intact across normalized recall conversion.
    pub baseline: SoundSnapshot,
    /// Actual accepted recall representation avoids false modified status from legal value conversion.
    #[serde(default)]
    pub effective: Option<SoundSnapshot>,
}

/// A and B remain independently editable, including their optional selected-preset baselines.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ComparisonState {
    /// Stored sounds. Capture refreshes the active slot from authoritative live atomics.
    pub slots: [SoundSnapshot; 2],
    /// Active slot, zero for A and one for B.
    pub active: usize,
    /// Optional project provenance, not transient permission to mutate a library file.
    pub origins: [Option<PresetOrigin>; 2],
}

/// A validated sound of a saved state, which [`crate::ParameterStore::recall`] publishes as a whole.
#[derive(Clone, Debug)]
pub struct RecalledSound {
    /// Normalized value of every parameter in id order, including the audition controls.
    pub(crate) parameters: NormalizedValues,
    /// Complete comparison with both slots.
    pub(crate) comparison: ComparisonState,
}

/// Failure to decode or transfer bounded state, always outside the audio callback.
#[derive(Debug, Error)]
pub enum StateError {
    /// A stream is missing, failed, or made no progress.
    #[error("The state stream could not transfer the requested bytes")]
    Stream,
    /// A length, version, or normalized value violates the state contract.
    #[error("The state does not satisfy the format of this plugin")]
    Invalid,
    /// The JSON payload is malformed.
    #[error("The state JSON is invalid")]
    Json(#[from] serde_json::Error),
}

impl ComparisonState {
    /// Initializes older states from their restored live sound, selecting A without inventing provenance.
    #[must_use]
    pub const fn from_sound(sound: SoundSnapshot) -> Self {
        Self {
            slots: [sound; 2],
            active: 0,
            origins: [None, None],
        }
    }

    /// Validates all metadata and completes every sound saved by the given version,
    /// before a host restore publishes any values.
    pub(crate) fn completed(mut self, schema: &SoundSchema, version: u32) -> Result<Self, StateError> {
        if self.active >= self.slots.len() {
            return Err(StateError::Invalid);
        }
        for slot in &mut self.slots {
            *slot = schema.complete_sound(*slot, version)?;
        }
        for origin in self.origins.iter_mut().flatten() {
            if !valid_identity(&origin.id) || !valid_name(&origin.name) {
                return Err(StateError::Invalid);
            }
            origin.baseline = schema.complete_sound(origin.baseline, version)?;
            origin.effective = origin
                .effective
                .map(|sound| schema.complete_sound(sound, version))
                .transpose()?;
        }
        Ok(self)
    }
}

/// Accepts only nonzero lowercase 128-bit identities, never filesystem paths.
pub fn valid_identity(identity: &str) -> bool {
    identity.len() == 32
        && identity
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        && identity.bytes().any(|byte| byte != b'0')
}

/// Portable display names reject control characters and filesystem syntax on both supported platforms.
pub fn valid_name(name: &str) -> bool {
    let basename = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&basename.as_str())
        || basename
            .strip_prefix("COM")
            .or_else(|| basename.strip_prefix("LPT"))
            .is_some_and(|number| number.len() == 1 && matches!(number.as_bytes().first(), Some(b'1'..=b'9')));
    !reserved
        && !name.is_empty()
        && name.len() <= MAXIMUM_NAME_BYTES
        && name.trim() == name
        && !name
            .chars()
            .any(|character| character.is_control() || "<>:\"/\\|?*".contains(character))
        && !name.ends_with('.')
        && ![".", ".."].contains(&name)
}
