//! Contracts of the saved formats of this plugin that hold for any input, for the fuzz targets.

use plugin_shared_framework::fuzzing;

use crate::params::SOUND_SCHEMA;
use crate::plugin::ImageControl;

/// Checks a host state, and returns whether the plugin accepts it.
#[must_use]
pub fn check_state(bytes: &[u8]) -> bool {
    fuzzing::check_state::<ImageControl>(bytes)
}

/// Checks a preset file, and returns whether the plugin accepts it.
#[must_use]
pub fn check_preset(bytes: &[u8]) -> bool {
    fuzzing::check_preset(&SOUND_SCHEMA, bytes)
}
