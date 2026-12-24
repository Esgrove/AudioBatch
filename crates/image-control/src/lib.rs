//! Narrow VST3 and CLAP `ImageControl` adapters with shared atomic parameters and exclusive prepared DSP.
//!
//! The class identity and versioned state are independent of the C++ and experimental adapters.
//! Audio processing never enters the editor, calls host UI handlers, or initializes thread-local ownership.

// wgpu's retained Iced renderer exceeds nightly Rust's default auto-trait recursion depth.
// Raising the depth retains the full Send/lifetime analysis instead of disabling its diagnostic.
#![recursion_limit = "256"]

pub mod benchmark_build;
#[cfg(feature = "editor")]
mod editor;
mod editor_preferences;
mod exports;
#[cfg(feature = "fuzzing")]
pub mod fuzzing;
#[cfg(all(test, feature = "editor"))]
mod host_tests;
#[cfg(test)]
mod mono_tests;
pub mod params;
mod plugin;
#[cfg(feature = "render-benchmark")]
pub mod render_benchmark;
#[cfg(feature = "editor")]
mod spectrogram;
mod state;
#[cfg(feature = "editor")]
mod stereo_history;

use plugin_shared_framework::vst3_adapter::factory::Factory;
#[cfg(feature = "editor")]
use plugin_shared_ui::user_guide::UserGuide;
use vst3::Steinberg::{IPluginFactory, TUID};
use vst3::{ComPtr, uid};

pub use params::{
    BAND_CONTROL_COUNT, BAND_PARAMETER_START, BYPASS_PARAMETER, BandSnapshot, CROSSOVER_PARAMETER_START,
    DELTA_PARAMETER, FULL_BAND_MID_PARAMETER, FULL_BAND_SIDE_PARAMETER, FULL_BAND_WIDTH_PARAMETER, FullBandSnapshot,
    GAIN_PARAMETER, MONO_PARAMETER, NEUTRAL_BAND_GAIN, PARAMETER_COUNT, PHASE_CHOICES, PHASE_PARAMETER, ParameterKind,
    ParameterSpec, Parameters, SLOPE_CHOICES, SLOPE_PARAMETER, Snapshot, band_parameter_id, parameter_spec,
};

/// Independent component identifier, unrelated to either experimental adapter's persisted state.
pub const COMPONENT_ID: TUID = {
    let [first, second, third, fourth] = plugin::COMPONENT_GROUPS;
    uid(first, second, third, fourth)
};
/// Product name shared by the factory and bundle.
pub const PLUGIN_NAME: &str = "ImageControl RS";
/// Bundle identity independent of every other `ImageControl` implementation.
pub const BUNDLE_ID: &str = "com.esgrove.imagecontrol-rs-own";
/// Manufacturer reported by the VST3 factory.
pub const PLUGIN_VENDOR: &str = "Esgrove";
/// Plugin version from the authoritative package metadata.
pub const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");
/// User guide that the editor opens, shared with the C++ plugin and built by `cargo xtask guides`.
#[cfg(feature = "editor")]
pub const USER_GUIDE: UserGuide = UserGuide {
    name: PLUGIN_NAME,
    version: PLUGIN_VERSION,
    page: include_str!("../../../docs/user-guide/html/ImageControl-User-Guide.html"),
};

/// Creates an owned in-process factory without loading a native module.
#[must_use]
pub fn factory() -> ComPtr<IPluginFactory> {
    Factory::<plugin::ImageControl>::create()
}
