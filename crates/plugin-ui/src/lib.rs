//! Iced editor parts that every Rust audio plugin shares.
//!
//! [`Editor`] embeds a plugin's Iced program in the host's window,
//! and implements the editor half of the framework's [`PluginDescription`](plugin_shared_framework::PluginDescription)
//! for every plugin that also implements [`EditorProgram`].
//! Nothing here runs on the audio thread or knows a particular plugin.

// The retained Iced renderer exceeds the default auto-trait recursion depth on nightly Rust.
#![recursion_limit = "256"]

mod bridge;
pub mod controls;
pub mod drawing;
pub mod executor;
pub mod explanations;
#[doc(hidden)]
pub mod gpu_test_device;
pub mod history;
pub mod interface;
mod keys;
pub mod menu;
pub mod meters;
pub mod particles;
pub mod refresh;
pub mod setting;
#[doc(hidden)]
pub mod snapshot;
pub mod sound_editor;
#[cfg(test)]
mod test_schema;
#[doc(hidden)]
pub mod test_support;
pub mod theme;
pub mod theme_preference;
pub mod user_guide;

pub use bridge::{Editor, EditorError, EditorProgram, ProgramContext};
pub use keys::{SharedShortcutState, ShortcutState};
