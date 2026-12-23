//! Plugin-independent parameters, saved sounds, local history, presets, and host adapters of the Rust audio plugins.
//!
//! A plugin describes its sound with a static [`SoundSchema`] and itself with a [`PluginDescription`],
//! and everything here reads the plugin from them.
//! Nothing depends on a GUI framework, a processor, or a particular set of parameters.

#[cfg(feature = "au")]
pub mod au_adapter;
mod audio;
mod binding;
#[cfg(feature = "clap")]
pub mod clap_adapter;
#[cfg(feature = "editor")]
pub mod deferred;
mod description;
mod editing;
#[cfg(feature = "fuzzing")]
pub mod fuzzing;
mod geometry;
mod host_menu;
#[cfg(feature = "editor")]
mod listed_menu;
mod meter_range;
mod parameter;
mod presets;
mod runtime;
mod schema;
mod sound;
mod store;
#[cfg(test)]
mod test_plugin;
#[cfg(all(test, windows, feature = "editor"))]
mod test_pump;
#[cfg(test)]
mod test_schema;
mod theme_file;
mod timing;
mod values;
pub mod vst3_adapter;

pub use audio::AudioState;
pub use binding::{EditorBinding, EditorShutdown};
pub use description::{
    BusLayout, ChannelLayout, PluginDescription, PluginIdentity, PluginParts, Preparation, PreparedProcessing,
};
#[cfg(feature = "editor")]
pub use description::{EditorAttachment, InitialSize, NativeDimensions, NativeEditor};
pub use editing::{Command, EditingState, ParameterChange};
pub use geometry::{
    EditorDimensions, EditorGeometry, EditorLimits, EditorScale, EditorSizes, LogicalSize, NativeBounds,
};
pub use host_menu::{HostMenuAction, HostMenuItem};
pub use meter_range::{METER_STEP_DB, MINIMUM_METER_SPAN_DB, MeterRange};
pub use parameter::{
    CROSSOVER_MAXIMUM, CROSSOVER_MINIMUM, NEUTRAL, NEUTRAL_BAND_GAIN, NEUTRAL_GAIN, ParameterKind, ParameterRange,
    ParameterSpec,
};
pub use presets::{PresetLibrary, UserPreset};
pub use runtime::{BlockAudio, BlockOutcome, Instance, contain_panic};
pub use schema::{PresetIdentity, SoundSchema};
pub use sound::{ComparisonState, MAXIMUM_STATE_BYTES, PresetOrigin, RecalledSound, SoundSnapshot, StateError};
pub use store::ParameterStore;
pub use theme_file::{theme_file_name, theme_file_text};
pub use timing::Timing;
pub use values::{MAXIMUM_PARAMETERS, NormalizedValues, ParameterOffsets};
