//! Contracts of the plugin with its hosts and saved documents: parameters, layouts, processing, state, and presets.

#[cfg(feature = "au")]
mod audio_unit;
#[cfg(feature = "clap")]
mod clap;
mod parameters;
mod presets;
mod processing;
mod signal;
mod state;
mod table;
mod vst3;
