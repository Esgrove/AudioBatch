//! Schema of an imaginary plugin with two sound versions, shared by the tests of this crate.

use crate::parameter::{NEUTRAL, NEUTRAL_BAND_GAIN, NEUTRAL_GAIN, ParameterKind, ParameterSpec};
use crate::schema::{PresetIdentity, SoundSchema};

/// Id of the output gain.
pub const GAIN: u32 = 0;
/// Id of a source trim.
pub const TRIM: u32 = 1;
/// Id of a pan control.
pub const PAN: u32 = 2;
/// Id of a solo, an audition control between two sound controls.
pub const SOLO: u32 = 3;
/// Id of a switch that belongs to the sound.
pub const MONO: u32 = 4;
/// Id of the bypass, an audition control.
pub const BYPASS: u32 = 5;
/// Id of a trim that the second version added.
pub const ADDED_TRIM: u32 = 6;
/// Id of a width that the second version added.
pub const ADDED_WIDTH: u32 = 7;
/// Number of sound values of the first version.
pub const FIRST_LENGTH: usize = 4;
/// Number of sound values of the current version.
pub const CURRENT_LENGTH: usize = 6;

/// Two versions of six sound controls and two audition controls.
pub static SCHEMA: SoundSchema = SoundSchema {
    bundle_id: "com.example.test-plugin",
    parameters: &[
        specification(GAIN, "Gain", ParameterKind::OutputGain, NEUTRAL_GAIN),
        specification(TRIM, "Trim", ParameterKind::BandGain, NEUTRAL_BAND_GAIN),
        specification(PAN, "Pan", ParameterKind::Pan, NEUTRAL),
        specification(SOLO, "Solo", ParameterKind::Switch, 0.0),
        specification(MONO, "Mono", ParameterKind::Switch, 0.0),
        specification(BYPASS, "Bypass", ParameterKind::Switch, 0.0),
        specification(ADDED_TRIM, "Added Trim", ParameterKind::BandGain, NEUTRAL_BAND_GAIN),
        specification(ADDED_WIDTH, "Added Width", ParameterKind::Width, NEUTRAL),
    ],
    audition: &[SOLO, BYPASS],
    sound_lengths: &[FIRST_LENGTH, CURRENT_LENGTH],
    presets: PresetIdentity {
        folder: "Test Plugin",
        lock_filename: ".test-plugin.lock",
        temporary_prefix: ".test-plugin-preset-",
    },
};

/// Describes one parameter without a unit suffix.
const fn specification(id: u32, title: &'static str, kind: ParameterKind, default_normalized: f64) -> ParameterSpec {
    ParameterSpec {
        id,
        title,
        units: "",
        kind,
        default_normalized,
    }
}
