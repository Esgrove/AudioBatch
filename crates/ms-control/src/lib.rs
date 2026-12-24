//! MS Control RS as VST3, CLAP, and Audio Unit: its identity, parameters, saved state, and editor.
//!
//! The processing lives in `ms-control-dsp`, and the host adapters in `plugin-shared-framework`.
//! This crate describes the plugin to them.
//! Nothing here depends on the C++ plugin, whose state and identity are separate.

// The retained Iced renderer exceeds the default auto-trait recursion depth on nightly Rust.
#![recursion_limit = "256"]

#[cfg(feature = "editor")]
mod editor;
pub mod editor_preferences;
mod exports;
#[cfg(feature = "fuzzing")]
pub mod fuzzing;
pub mod params;
mod plugin;
mod state;

use plugin_shared_framework::vst3_adapter::factory::Factory;
#[cfg(feature = "editor")]
use plugin_shared_ui::user_guide::UserGuide;
use vst3::Steinberg::{IPluginFactory, TUID};
use vst3::{ComPtr, uid};

pub use params::{PARAMETER_COUNT, Parameters, SOUND_SCHEMA, Snapshot};
pub use plugin::{EDITOR_SIZES, MsControl};

/// Class identifier of the VST3 component.
pub const COMPONENT_ID: TUID = {
    let [first, second, third, fourth] = plugin::COMPONENT_GROUPS;
    uid(first, second, third, fourth)
};
/// Product name shared by every format.
pub const PLUGIN_NAME: &str = "MS Control RS";
/// Bundle identifier, which is also the CLAP plugin id.
pub const BUNDLE_ID: &str = "com.esgrove.mscontrol-rs";
/// Manufacturer that every format reports.
pub const PLUGIN_VENDOR: &str = "Esgrove";
/// Version of the plugin, from the package metadata.
pub const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");
/// User guide that the editor opens, shared with the C++ plugin and built by `cargo xtask guides`.
#[cfg(feature = "editor")]
pub const USER_GUIDE: UserGuide = UserGuide {
    name: PLUGIN_NAME,
    version: PLUGIN_VERSION,
    page: include_str!("../../../docs/user-guide/html/MS-Control-User-Guide.html"),
};

/// Creates the VST3 factory in this process, without loading a native module.
#[must_use]
pub fn factory() -> ComPtr<IPluginFactory> {
    Factory::<MsControl>::create()
}
