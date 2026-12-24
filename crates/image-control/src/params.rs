//! Stable 48-parameter registry of `ImageControl` RS, its sound schema, and the publication of its values to DSP.
//!
//! Only the exclusive audio owner publishes values to DSP. State callbacks never touch mutable DSP or editor state.

use std::ops::Deref;

use image_control_dsp::{ControlOffsets, CrossoverSlope, Parameters as DspParameters, PhaseMode, SharedState};
use plugin_shared_framework::{NormalizedValues, ParameterStore, PresetIdentity, SoundSchema};
use serde::{Deserialize, Serialize};

pub use plugin_shared_framework::{
    EditorBinding, EditorShutdown, NEUTRAL, NEUTRAL_BAND_GAIN, NEUTRAL_GAIN, ParameterKind, ParameterOffsets,
    ParameterSpec,
};

/// Stable output gain id, expressed in -24 through +12 dB.
pub const GAIN_PARAMETER: u32 = 0;
/// First of three logarithmic crossover ids.
pub const CROSSOVER_PARAMETER_START: u32 = 1;
/// First of four six-control band groups.
pub const BAND_PARAMETER_START: u32 = 4;
/// Latency-preserving bypass id.
pub const BYPASS_PARAMETER: u32 = 28;
/// Processed-minus-dry audition id.
pub const DELTA_PARAMETER: u32 = 29;
/// Final mono fold id.
pub const MONO_PARAMETER: u32 = 30;
/// Full-band Mid gain id, applied to the band sum before output gain and Delta.
pub const FULL_BAND_MID_PARAMETER: u32 = 31;
/// Full-band Side gain id, applied to the band sum before output gain and Delta.
pub const FULL_BAND_SIDE_PARAMETER: u32 = 32;
/// Full-band Width id, an independent Side multiplier of the band sum.
pub const FULL_BAND_WIDTH_PARAMETER: u32 = 33;
/// Phase id, the choice between linear-phase and minimum-phase crossovers, which changes the latency.
pub const PHASE_PARAMETER: u32 = 34;
/// Slope id, the choice of the minimum-phase crossover order.
pub const SLOPE_PARAMETER: u32 = 35;
/// Number of parameters. The full-band Width is the only Width outside the bands.
pub const PARAMETER_COUNT: usize = 48;
/// First per-band channel switch, followed by two polarity switches and the next band.
pub const BAND_CHANNEL_START: u32 = 36;
/// Entries of the Phase choice in normalized order.
pub const PHASE_CHOICES: &[&str] = &["Linear", "Minimum"];
/// Entries of the Slope choice in normalized order.
pub const SLOPE_CHOICES: &[&str] = &["24 dB/oct", "48 dB/oct"];
/// Fields per band, ordered Mid, Side, Width, Recover, Pan, Solo.
pub const BAND_CONTROL_COUNT: usize = 6;
/// Number of crossover parameters.
pub const CROSSOVER_COUNT: usize = 3;
/// Individual crossover ids for callers that do not use index arithmetic.
pub const CROSSOVER_PARAMETERS: [u32; CROSSOVER_COUNT] = [1, 2, 3];
/// Number of bands.
const BAND_COUNT: usize = 4;
/// Position of Solo within a band's fields.
pub const SOLO_FIELD: usize = 5;
/// Specification of every parameter, where each one's position is its id.
const PARAMETERS: [ParameterSpec; PARAMETER_COUNT] = parameter_specs();
/// Bypass, Delta, and the band solos, which stay out of sounds.
const AUDITION_PARAMETERS: [u32; 6] = [
    solo_id(0),
    solo_id(1),
    solo_id(2),
    solo_id(3),
    BYPASS_PARAMETER,
    DELTA_PARAMETER,
];

/// Parameters, saved sound versions, and preset library of this plugin.
/// The first version ends before the three full-band controls, and the second one before Phase and Slope.
pub static SOUND_SCHEMA: SoundSchema = SoundSchema {
    bundle_id: crate::BUNDLE_ID,
    parameters: &PARAMETERS,
    audition: &AUDITION_PARAMETERS,
    sound_lengths: &[25, 28, 30, 42],
    presets: PresetIdentity {
        folder: "ImageControl RS",
        lock_filename: ".imagecontrol-rs.lock",
        temporary_prefix: ".imagecontrol-rs-preset-",
    },
};

/// Stable titles in band-major, field-minor order.
const BAND_TITLES: [&str; 24] = [
    "Band 1 Mid",
    "Band 1 Side",
    "Band 1 Width",
    "Band 1 Recover",
    "Band 1 Pan",
    "Band 1 Solo",
    "Band 2 Mid",
    "Band 2 Side",
    "Band 2 Width",
    "Band 2 Recover",
    "Band 2 Pan",
    "Band 2 Solo",
    "Band 3 Mid",
    "Band 3 Side",
    "Band 3 Width",
    "Band 3 Recover",
    "Band 3 Pan",
    "Band 3 Solo",
    "Band 4 Mid",
    "Band 4 Side",
    "Band 4 Width",
    "Band 4 Recover",
    "Band 4 Pan",
    "Band 4 Solo",
];

/// Detached normalized controls for one band, independent of every live instance.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BandSnapshot {
    /// Normalized Mid source trim.
    pub mid: f64,
    /// Normalized Side source trim.
    pub side: f64,
    /// Normalized independent Width.
    pub width: f64,
    /// Normalized recovery percentage.
    pub recover: f64,
    /// Normalized pan, centered at one half.
    pub pan: f64,
    /// Normalized Solo switch.
    pub solo: f64,
    /// Normalized Swap L/R.
    pub swap: f64,
    /// Normalized left polarity switch.
    pub invert_left: f64,
    /// Normalized right polarity switch.
    pub invert_right: f64,
}

/// Complete detached normalized sound snapshot. Missing fields use fixed defaults, not live values.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Snapshot {
    /// Normalized output gain in dB, not a linear multiplier.
    pub gain: f64,
    /// Logarithmically normalized crossover frequencies.
    pub crossovers: [f64; CROSSOVER_COUNT],
    /// Four independent band control groups.
    pub bands: [BandSnapshot; 4],
    /// Normalized latency-preserving bypass switch.
    pub bypass: f64,
    /// Normalized processed-minus-dry audition switch.
    pub delta: f64,
    /// Normalized final mono fold switch.
    pub mono: f64,
    /// Full-band Mid, Side, and Width of the band sum, neutral in states saved before they existed.
    pub full_band: FullBandSnapshot,
    /// Normalized Phase choice, linear phase in states saved before it existed.
    pub phase: f64,
    /// Normalized Slope choice, 24 dB per octave in states saved before it existed.
    pub slope: f64,
}

/// Detached normalized full-band controls, independent of every live instance.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FullBandSnapshot {
    /// Normalized full-band Mid gain on the band gain range.
    pub mid: f64,
    /// Normalized full-band Side gain on the band gain range.
    pub side: f64,
    /// Normalized full-band Width.
    pub width: f64,
}

/// The shared parameter values together with the remembered editor choices of this plugin.
/// It dereferences to the store, and adds the named snapshot and the publication to DSP.
pub struct Parameters {
    /// Authoritative values, local history, and comparison.
    store: ParameterStore,
    /// Remembered non-sound choices shared by editor views and state callbacks, never sampled by audio.
    pub(crate) layout: crate::editor_preferences::EditorLayout,
}

impl BandSnapshot {
    /// Returns the appended switches in their host order.
    const fn channels(self) -> [f64; 3] {
        [self.swap, self.invert_left, self.invert_right]
    }

    /// Returns values in the stable band field order without allocation.
    const fn values(self) -> [f64; BAND_CONTROL_COUNT] {
        [self.mid, self.side, self.width, self.recover, self.pan, self.solo]
    }
}

impl Default for BandSnapshot {
    fn default() -> Self {
        Self {
            mid: NEUTRAL_BAND_GAIN,
            side: NEUTRAL_BAND_GAIN,
            width: NEUTRAL,
            recover: 0.0,
            pan: NEUTRAL,
            solo: 0.0,
            swap: 0.0,
            invert_left: 0.0,
            invert_right: 0.0,
        }
    }
}

impl Snapshot {
    /// Validates the entire state before any authoritative atomic is modified.
    #[must_use]
    pub fn is_valid(self) -> bool {
        self.values().is_valid()
    }

    /// Returns all normalized values in stable numeric id order.
    #[must_use]
    pub fn values(self) -> NormalizedValues {
        std::iter::once(self.gain)
            .chain(self.crossovers)
            .chain(self.bands.into_iter().flat_map(BandSnapshot::values))
            .chain([self.bypass, self.delta, self.mono])
            .chain(self.full_band.values())
            .chain([self.phase, self.slope])
            .chain(self.bands.into_iter().flat_map(BandSnapshot::channels))
            .collect()
    }
}

impl From<NormalizedValues> for Snapshot {
    /// Names the values of a store by their stable ids.
    fn from(values: NormalizedValues) -> Self {
        let read = |id: u32| values.get(id as usize).copied().unwrap_or_default();
        Self {
            gain: read(GAIN_PARAMETER),
            crossovers: std::array::from_fn(|index| read(CROSSOVER_PARAMETER_START + index as u32)),
            bands: std::array::from_fn(|band| {
                let base = BAND_PARAMETER_START + (band * BAND_CONTROL_COUNT) as u32;
                let channels = BAND_CHANNEL_START + 3 * band as u32;
                BandSnapshot {
                    mid: read(base),
                    side: read(base + 1),
                    width: read(base + 2),
                    recover: read(base + 3),
                    pan: read(base + 4),
                    solo: read(base + 5),
                    swap: read(channels),
                    invert_left: read(channels + 1),
                    invert_right: read(channels + 2),
                }
            }),
            bypass: read(BYPASS_PARAMETER),
            delta: read(DELTA_PARAMETER),
            mono: read(MONO_PARAMETER),
            full_band: FullBandSnapshot {
                mid: read(FULL_BAND_MID_PARAMETER),
                side: read(FULL_BAND_SIDE_PARAMETER),
                width: read(FULL_BAND_WIDTH_PARAMETER),
            },
            phase: read(PHASE_PARAMETER),
            slope: read(SLOPE_PARAMETER),
        }
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            gain: NEUTRAL_GAIN,
            crossovers: default_crossovers(),
            bands: [BandSnapshot::default(); 4],
            bypass: 0.0,
            delta: 0.0,
            mono: 0.0,
            full_band: FullBandSnapshot::default(),
            phase: 0.0,
            slope: 0.0,
        }
    }
}

impl FullBandSnapshot {
    /// Returns values in the stable Mid, Side, Width order without allocation.
    const fn values(self) -> [f64; 3] {
        [self.mid, self.side, self.width]
    }
}

impl Default for FullBandSnapshot {
    fn default() -> Self {
        Self {
            mid: NEUTRAL_BAND_GAIN,
            side: NEUTRAL_BAND_GAIN,
            width: NEUTRAL,
        }
    }
}

impl Deref for Parameters {
    type Target = ParameterStore;

    fn deref(&self) -> &ParameterStore {
        &self.store
    }
}

impl Parameters {
    /// Allocates no DSP or GUI state and initializes every parameter to its fixed default.
    #[must_use]
    pub fn new() -> Self {
        Self {
            store: ParameterStore::new(&SOUND_SCHEMA),
            layout: crate::editor_preferences::EditorLayout::default(),
        }
    }

    /// Samples independent atomics into a detached snapshot. Recall is not a sample-atomic transaction.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        self.store.values().into()
    }

    /// Applies an entirely validated detached state without entering DSP history or UI objects.
    /// Detached recalls retain their validated normalized values. Only new host/editor edits apply editing steps.
    pub fn restore(&self, snapshot: Snapshot) -> bool {
        self.store.restore(&snapshot.values())
    }

    /// Returns the phase mode that the current value selects, without allocating, locking, or waiting.
    #[must_use]
    pub fn phase_mode(&self) -> PhaseMode {
        phase_mode(self.store.get(PHASE_PARAMETER).unwrap_or_default())
    }

    /// Samples authoritative atomics into DSP targets. Call only while holding exclusive audio ownership.
    /// This performs no kernel design, allocation, locks, channels, GUI wakes, or reference-count operations.
    /// When a restore overlaps the read, the targets keep their previous block's values,
    /// and the next block publishes the complete restored state.
    pub fn publish(&self, shared: &SharedState) {
        let Some(snapshot) = self.store.coherent_values().map(Snapshot::from) else {
            return;
        };
        // The normalized zero-dB default publishes exact unity. Other recalled values keep their full precision.
        let gain = if snapshot.gain.to_bits() == NEUTRAL_GAIN.to_bits() {
            1.0
        } else {
            let gain_db = snapshot.gain.mul_add(36.0, -24.0);
            10.0_f64.powf(gain_db / 20.0) as f32
        };
        if let Some(parameters) = DspParameters::new(gain, 1.0) {
            shared.set_parameters(parameters);
        }
        for (band, controls) in snapshot.bands.into_iter().enumerate() {
            for (field, normalized) in controls
                .values()
                .into_iter()
                .chain(controls.channels().map(|value| f64::from(value >= 0.5)))
                .enumerate()
            {
                shared.set_band_parameter(band, field, normalized as f32);
            }
        }
        for (index, normalized) in snapshot.crossovers.into_iter().enumerate() {
            if let Some(spec) = parameter_spec(CROSSOVER_PARAMETER_START + index as u32) {
                shared.set_crossover(index, spec.normalized_to_plain(normalized) as f32);
            }
        }
        for (field, normalized) in snapshot.full_band.values().into_iter().enumerate() {
            shared.set_full_band_parameter(field, normalized as f32);
        }
        shared.set_phase_mode(phase_mode(snapshot.phase));
        shared.set_crossover_slope(if snapshot.slope >= 0.5 {
            CrossoverSlope::Decibels48
        } else {
            CrossoverSlope::Decibels24
        });
        shared.set_bypass(snapshot.bypass >= 0.5);
        shared.set_delta(snapshot.delta >= 0.5);
        shared.set_mono(snapshot.mono >= 0.5);
    }
}

impl Default for Parameters {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns one stable band's parameter id, rejecting unknown bands or fields.
#[must_use]
pub const fn band_parameter_id(band: usize, field: usize) -> Option<u32> {
    if band < 4 && field < BAND_CONTROL_COUNT {
        Some(BAND_PARAMETER_START + (band * BAND_CONTROL_COUNT + field) as u32)
    } else {
        None
    }
}

/// Maps parameter offsets to the DSP controls they drive.
///
/// Bypass switches every band and output control, so a later bypass event moves their start too.
/// Solo of any band changes every band's audibility, so the latest Solo event applies to all.
/// The full-band Side and Width glide as one Side scale, so the later of their events moves it.
#[must_use]
pub fn control_offsets(offsets: &ParameterOffsets) -> ControlOffsets {
    let bypass = offsets.get(BYPASS_PARAMETER);
    let band = |band: usize, field: usize| band_parameter_id(band, field).map_or(0, |id| offsets.get(id));
    ControlOffsets {
        bands: std::array::from_fn(|index| std::array::from_fn(|field| band(index, field).max(bypass))),
        channels: std::array::from_fn(|band| {
            std::array::from_fn(|field| offsets.get(BAND_CHANNEL_START + (3 * band + field) as u32).max(bypass))
        }),
        solo: (0..4).map(|index| band(index, 5)).max().unwrap_or_default().max(bypass),
        gain: offsets.get(GAIN_PARAMETER).max(bypass),
        width: bypass,
        delta: offsets.get(DELTA_PARAMETER).max(bypass),
        mono: offsets.get(MONO_PARAMETER),
        full_band_mid: offsets.get(FULL_BAND_MID_PARAMETER).max(bypass),
        full_band_side: offsets
            .get(FULL_BAND_SIDE_PARAMETER)
            .max(offsets.get(FULL_BAND_WIDTH_PARAMETER))
            .max(bypass),
    }
}

/// Returns immutable metadata without allocating or depending on GUI types.
#[must_use]
pub fn parameter_spec(id: u32) -> Option<ParameterSpec> {
    SOUND_SCHEMA.parameter(id)
}

/// Returns the mode that a normalized Phase value selects.
fn phase_mode(normalized: f64) -> PhaseMode {
    if normalized >= 0.5 {
        PhaseMode::Minimum
    } else {
        PhaseMode::Linear
    }
}

/// Returns the id of a band's Solo.
const fn solo_id(band: usize) -> u32 {
    BAND_PARAMETER_START + (band * BAND_CONTROL_COUNT + SOLO_FIELD) as u32
}

/// Builds the specifications in id order at compile time.
#[expect(clippy::indexing_slicing, reason = "compile-time evaluation checks every index")]
const fn parameter_specs() -> [ParameterSpec; PARAMETER_COUNT] {
    let mut specs = [specification(
        GAIN_PARAMETER,
        "Output Gain",
        "dB",
        ParameterKind::OutputGain,
        NEUTRAL_GAIN,
    ); PARAMETER_COUNT];
    let titles = ["Crossover 1", "Crossover 2", "Crossover 3"];
    let crossovers = default_crossovers();
    let mut index = 0;
    while index < CROSSOVER_COUNT {
        let id = CROSSOVER_PARAMETERS[index];
        specs[id as usize] = specification(id, titles[index], "Hz", ParameterKind::Crossover, crossovers[index]);
        index += 1;
    }
    index = 0;
    while index < BAND_COUNT * BAND_CONTROL_COUNT {
        let id = BAND_PARAMETER_START + index as u32;
        let title = BAND_TITLES[index];
        specs[id as usize] = match index % BAND_CONTROL_COUNT {
            0 | 1 => specification(id, title, "dB", ParameterKind::BandGain, NEUTRAL_BAND_GAIN),
            2 => specification(id, title, "", ParameterKind::Width, NEUTRAL),
            3 => specification(id, title, "%", ParameterKind::Recovery, 0.0),
            4 => specification(id, title, "%", ParameterKind::Pan, NEUTRAL),
            _ => specification(id, title, "", ParameterKind::Switch, 0.0),
        };
        index += 1;
    }
    let remaining = [
        specification(BYPASS_PARAMETER, "Bypass", "", ParameterKind::Switch, 0.0),
        specification(DELTA_PARAMETER, "Delta", "", ParameterKind::Switch, 0.0),
        specification(MONO_PARAMETER, "Mono", "", ParameterKind::Switch, 0.0),
        specification(
            FULL_BAND_MID_PARAMETER,
            "Full Band: Mid",
            "dB",
            ParameterKind::BandGain,
            NEUTRAL_BAND_GAIN,
        ),
        specification(
            FULL_BAND_SIDE_PARAMETER,
            "Full Band: Side",
            "dB",
            ParameterKind::BandGain,
            NEUTRAL_BAND_GAIN,
        ),
        specification(
            FULL_BAND_WIDTH_PARAMETER,
            "Full Band: Width",
            "",
            ParameterKind::Width,
            NEUTRAL,
        ),
        fixed_choice(PHASE_PARAMETER, "Phase", PHASE_CHOICES),
        fixed_choice(SLOPE_PARAMETER, "Slope", SLOPE_CHOICES),
        specification(36, "Band 1 Swap L/R", "", ParameterKind::Switch, 0.0),
        specification(37, "Band 1 Invert Left", "", ParameterKind::Switch, 0.0),
        specification(38, "Band 1 Invert Right", "", ParameterKind::Switch, 0.0),
        specification(39, "Band 2 Swap L/R", "", ParameterKind::Switch, 0.0),
        specification(40, "Band 2 Invert Left", "", ParameterKind::Switch, 0.0),
        specification(41, "Band 2 Invert Right", "", ParameterKind::Switch, 0.0),
        specification(42, "Band 3 Swap L/R", "", ParameterKind::Switch, 0.0),
        specification(43, "Band 3 Invert Left", "", ParameterKind::Switch, 0.0),
        specification(44, "Band 3 Invert Right", "", ParameterKind::Switch, 0.0),
        specification(45, "Band 4 Swap L/R", "", ParameterKind::Switch, 0.0),
        specification(46, "Band 4 Invert Left", "", ParameterKind::Switch, 0.0),
        specification(47, "Band 4 Invert Right", "", ParameterKind::Switch, 0.0),
    ];
    index = 0;
    while index < remaining.len() {
        specs[remaining[index].id as usize] = remaining[index];
        index += 1;
    }
    specs
}

/// Describes one automatable parameter.
const fn specification(
    id: u32,
    title: &'static str,
    units: &'static str,
    kind: ParameterKind,
    default_normalized: f64,
) -> ParameterSpec {
    ParameterSpec {
        id,
        title,
        units,
        kind,
        default_normalized,
        automatable: true,
    }
}

/// Describes a choice that starts at its first entry and that hosts can edit and save but not automate.
const fn fixed_choice(id: u32, title: &'static str, entries: &'static [&'static str]) -> ParameterSpec {
    ParameterSpec {
        automatable: false,
        ..specification(id, title, "", ParameterKind::Choice(entries), 0.0)
    }
}

/// Returns fixed nearest-double `log_1000(frequency / 20)` defaults for 100, 500, and 5000 Hz.
/// Constants keep fallback state deterministic across platform libm implementations and Miri.
const fn default_crossovers() -> [f64; CROSSOVER_COUNT] {
    [
        0.232_990_001_445_339_6,
        0.465_980_002_890_679_2,
        0.799_313_336_224_012_5,
    ]
}

#[cfg(test)]
mod tests {
    use super::{PARAMETER_COUNT, ParameterOffsets, SOUND_SCHEMA, Snapshot, control_offsets};

    /// Every specification sits at its own id, and a snapshot keeps every value at its id.
    #[test]
    fn parameter_and_snapshot_positions_are_their_ids() {
        for (position, spec) in SOUND_SCHEMA.parameters.iter().enumerate() {
            assert_eq!(spec.id as usize, position);
        }
        let values = (0..PARAMETER_COUNT).map(|index| index as f64 / 64.0).collect();
        let snapshot = Snapshot::from(values);
        assert_eq!(snapshot.values(), values);
        assert_eq!(snapshot.full_band.width, 33.0 / 64.0);
        assert_eq!(Snapshot::default().values(), SOUND_SCHEMA.defaults());
        assert_eq!([snapshot.phase, snapshot.slope], [34.0 / 64.0, 35.0 / 64.0]);
        assert_eq!(SOUND_SCHEMA.sound_ids().count(), 42);
    }

    /// Each control starts at its own parameter's event, a later Bypass event moves every bypassed control,
    /// and the latest Solo event moves every band's audibility.
    #[test]
    fn parameter_offsets_map_to_the_controls_they_drive() {
        let mut offsets = ParameterOffsets::default();
        offsets.record(super::GAIN_PARAMETER, 10);
        offsets.record(super::band_parameter_id(1, 2).expect("Width"), 20);
        offsets.record(super::band_parameter_id(3, 5).expect("Solo"), 30);
        offsets.record(super::MONO_PARAMETER, 40);
        offsets.record(31, 50);
        offsets.record(47, 73);
        let controls = control_offsets(&offsets);
        assert_eq!(controls.gain, 10);
        assert_eq!(controls.bands[1][2], 20);
        assert_eq!(controls.bands[0][2], 0);
        assert_eq!(controls.solo, 30);
        assert_eq!(controls.mono, 40);
        offsets.record(super::BYPASS_PARAMETER, 25);
        let controls = control_offsets(&offsets);
        assert_eq!(controls.gain, 25);
        assert_eq!(controls.bands[1][2], 25);
        assert_eq!(controls.bands[0][0], 25);
        assert_eq!(controls.solo, 30);
        assert_eq!(controls.width, 25);
        assert_eq!(controls.channels[3], [25, 25, 73]);
        assert_eq!(controls.mono, 40);
    }
}
