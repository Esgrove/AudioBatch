//! Hosting VST3 audio effect plugins.
//!
//! This crate loads VST3 modules, lists their classes, creates plugin instances,
//! and runs their audio processing on preallocated buffers.
//! It wraps the raw `vst3` bindings in a safe interface, so the crates above it never touch COM pointers.
//!
//! VST3 requires that modules are loaded, and instances created, set up,
//! and destroyed, on the thread that runs the application's event loop.
//! The `UiThread` token proves that a call happens on that thread,
//! and `UiDispatcher` runs work there from other threads.
//! Audio processing itself runs on any thread through a `ProcessorHandle`.
//! The `editor` feature adds native windows for plugin editors,
//! and is a feature so that hosts without a GUI do not link the platform's window libraries.

#![cfg_attr(audiobatch_rtsan, feature(sanitize))]

pub mod discovery;
#[cfg(feature = "editor")]
pub mod editor;
mod enums;
pub mod factory;
#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub mod fuzz_support;
mod host_objects;
pub mod instance;
pub mod module;
pub mod module_info;
pub mod platform_events;
pub mod processor;
pub mod strings;
pub mod thread;
pub mod ui_bound;

#[cfg(test)]
mod test_helpers;

pub use discovery::{default_search_folders, find_bundles, is_bundle_path};
#[cfg(feature = "editor")]
pub use editor::{EditorError, EditorWindow, WindowPosition};
pub use factory::{ClassId, ClassIdError, ClassInfo, FactoryInfo};
pub use host_objects::{ParameterEdit, RestartAction, RestartFlags};
pub use instance::{BusLayout, InstanceError, PluginInstance, PluginState, ProcessMode};
pub use module::{FactoryError, Module, ModuleError};
pub use module_info::read_module_info;
pub use platform_events::pump_platform_events;
pub use processor::{ProcessError, ProcessorHandle};
pub use thread::{CallError, UiDispatcher, UiJob, UiJobs, UiThread, UiThreadError, ui_channel};
pub use ui_bound::UiBound;
