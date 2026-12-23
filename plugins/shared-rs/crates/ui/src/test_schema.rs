//! Sound schema of an imaginary plugin, shared by the tests of this crate.

use plugin_shared_framework::{
    NEUTRAL_BAND_GAIN, NEUTRAL_GAIN, ParameterKind, ParameterSpec, PresetIdentity, SoundSchema,
};

/// Id of the output gain.
pub const GAIN: u32 = 0;
/// Id of a Mid trim.
pub const MID: u32 = 1;
/// Id of a Side trim that can follow the Mid trim.
pub const SIDE: u32 = 2;
/// Id of a crossover frequency.
pub const CROSSOVER: u32 = 3;
/// Id of the bypass, an audition control.
pub const BYPASS: u32 = 4;
/// Id of the Delta switch, an audition control.
pub const DELTA: u32 = 5;

/// One version with four sound controls and two audition switches.
pub static SCHEMA: SoundSchema = SoundSchema {
    bundle_id: "com.example.editor-tests",
    parameters: &[
        specification(GAIN, "Gain", ParameterKind::OutputGain, NEUTRAL_GAIN),
        specification(MID, "Mid", ParameterKind::BandGain, NEUTRAL_BAND_GAIN),
        specification(SIDE, "Side", ParameterKind::BandGain, NEUTRAL_BAND_GAIN),
        specification(CROSSOVER, "Crossover", ParameterKind::Crossover, 0.5),
        specification(BYPASS, "Bypass", ParameterKind::Switch, 0.0),
        specification(DELTA, "Delta", ParameterKind::Switch, 0.0),
    ],
    audition: &[BYPASS, DELTA],
    sound_lengths: &[4],
    presets: PresetIdentity {
        folder: "Editor Tests",
        lock_filename: ".editor-tests.lock",
        temporary_prefix: ".editor-tests-preset-",
    },
};

/// Describes one automatable parameter without a unit suffix.
const fn specification(id: u32, title: &'static str, kind: ParameterKind, default_normalized: f64) -> ParameterSpec {
    ParameterSpec {
        id,
        title,
        units: "",
        kind,
        default_normalized,
        automatable: true,
    }
}
