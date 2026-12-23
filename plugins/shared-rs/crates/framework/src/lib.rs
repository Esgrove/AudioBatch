//! Plugin-independent parameters, saved sounds, local history, and presets of the Rust audio plugins.
//!
//! A plugin describes itself with a static [`SoundSchema`], and everything here reads the plugin from it.
//! Nothing depends on a plugin format, a GUI framework, or a particular set of parameters.

mod binding;
mod editing;
mod parameter;
mod presets;
mod schema;
mod sound;
mod store;
#[cfg(test)]
mod test_schema;
mod values;

pub use binding::{EditorBinding, EditorShutdown};
pub use editing::{Command, EditingState, ParameterChange};
pub use parameter::{
    CROSSOVER_MAXIMUM, CROSSOVER_MINIMUM, NEUTRAL, NEUTRAL_BAND_GAIN, NEUTRAL_GAIN, ParameterKind, ParameterRange,
    ParameterSpec,
};
pub use presets::{PresetLibrary, UserPreset};
pub use schema::{PresetIdentity, SoundSchema};
pub use sound::{ComparisonState, MAXIMUM_STATE_BYTES, PresetOrigin, RecalledSound, SoundSnapshot, StateError};
pub use store::ParameterStore;
pub use values::{MAXIMUM_PARAMETERS, NormalizedValues, ParameterOffsets};
