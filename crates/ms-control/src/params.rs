//! The 48 parameters of MS Control RS in their fixed host order, its sound schema, and their publication to the DSP.
//!
//! Only the exclusive audio owner publishes values to the processor.
//! State callbacks never touch mutable processing or editor state.

use std::ops::Deref;

use ms_control_dsp::{
    BandOffsets, BandParameters, CROSSOVER_COUNT, CrossoverSlope, Listen, MAX_BANDS, MIN_BANDS, PanLaw, PhaseMode,
    SharedState, StripOffsets, StripParameters,
};
use plugin_shared_framework::{
    NEUTRAL, NEUTRAL_BAND_GAIN, NEUTRAL_GAIN, NormalizedValues, ParameterKind, ParameterOffsets, ParameterSpec,
    ParameterStore, PresetIdentity, SoundSchema,
};
use serde::{Deserialize, Serialize};

use crate::editor_preferences::PreferenceStore;

/// Mid gain of the whole signal.
pub const MID_PARAMETER: u32 = 0;
/// Side gain of the whole signal.
pub const SIDE_PARAMETER: u32 = 1;
/// Width of the whole signal.
pub const WIDTH_PARAMETER: u32 = 2;
/// Share of the removed Side that returns in Mid.
pub const RECOVER_PARAMETER: u32 = 3;
/// Pan position.
pub const PAN_PARAMETER: u32 = 4;
/// How Pan moves the signal.
pub const PAN_LAW_PARAMETER: u32 = 5;
/// Number of bands.
pub const BAND_COUNT_PARAMETER: u32 = 6;
/// Whether the input channels trade places.
pub const SWAP_PARAMETER: u32 = 18;
/// Whether the left channel is inverted.
pub const INVERT_LEFT_PARAMETER: u32 = 19;
/// Whether the right channel is inverted.
pub const INVERT_RIGHT_PARAMETER: u32 = 20;
/// Output gain.
pub const OUTPUT_GAIN_PARAMETER: u32 = 21;
/// What the output carries.
pub const LISTEN_PARAMETER: u32 = 22;
/// Whether the output is the unprocessed input.
pub const BYPASS_PARAMETER: u32 = 23;
/// Choice between linear-phase and minimum-phase bands, which changes the latency.
pub const PHASE_PARAMETER: u32 = 24;
/// Slope of the minimum-phase crossovers.
pub const SLOPE_PARAMETER: u32 = 25;
/// Whether the output keeps only what the processing changes.
pub const DELTA_PARAMETER: u32 = 26;
/// Whether the output is folded to mono.
pub const MONO_PARAMETER: u32 = 27;
/// Number of parameters.
pub const PARAMETER_COUNT: usize = 48;

/// Crossovers from the lowest. The third one came after the other parameters, so its id is not next to theirs.
pub const CROSSOVER_PARAMETERS: [u32; CROSSOVER_COUNT] = [7, 8, 31];
/// Controls of the bands from the lowest.
/// The fourth band came after the other parameters, and the solos after the trims of the first three bands.
pub const BAND_PARAMETERS: [BandParameterIds; MAX_BANDS] = [
    BandParameterIds::new(0, 9, 28),
    BandParameterIds::new(1, 12, 29),
    BandParameterIds::new(2, 15, 30),
    BandParameterIds::new(3, 32, 35),
];

/// Entries of the Pan Law choice.
pub const PAN_LAW_CHOICES: &[&str] = &["Transfer", "Balance"];
/// Entries of the Bands choice.
pub const BAND_COUNT_CHOICES: &[&str] = &["2", "3", "4"];
/// Entries of the Listen choice.
pub const LISTEN_CHOICES: &[&str] = &["Stereo", "Mid", "Side", "Delta"];
/// Entries of the Phase choice.
pub const PHASE_CHOICES: &[&str] = &["Linear", "Minimum"];
/// Entries of the Slope choice.
pub const SLOPE_CHOICES: &[&str] = &["24 dB/oct", "48 dB/oct"];

/// Positions of the crossover defaults of 120, 500, and 5000 Hz on the logarithmic range.
///
/// They are the nearest doubles of `log_1000(frequency / 20)`,
/// so the defaults do not depend on the math library of a platform.
pub const DEFAULT_CROSSOVERS: [f64; CROSSOVER_COUNT] = [
    0.259_383_750_127_881_23,
    0.465_980_002_890_679_2,
    0.799_313_336_224_012_6,
];
/// Normalized Minimum of the Phase choice, the default.
const MINIMUM_PHASE: f64 = 1.0;

/// Specification of every parameter, where each one's position is its id.
const PARAMETERS: [ParameterSpec; PARAMETER_COUNT] = numbered([
    band_gain("Mid"),
    band_gain("Side"),
    width("Width"),
    automatable("Recover", "%", ParameterKind::Recovery, 0.0),
    automatable("Pan", "", ParameterKind::Pan, NEUTRAL),
    fixed_choice("Pan Law", PAN_LAW_CHOICES, 0.0),
    fixed_choice("Bands", BAND_COUNT_CHOICES, 0.0),
    crossover("Low Crossover", DEFAULT_CROSSOVERS[0]),
    crossover("Mid Crossover", DEFAULT_CROSSOVERS[1]),
    band_gain("Band 1: Mid"),
    band_gain("Band 1: Side"),
    width("Band 1: Width"),
    band_gain("Band 2: Mid"),
    band_gain("Band 2: Side"),
    width("Band 2: Width"),
    band_gain("Band 3: Mid"),
    band_gain("Band 3: Side"),
    width("Band 3: Width"),
    switch("Swap L/R"),
    switch("Invert Left"),
    switch("Invert Right"),
    automatable("Output Gain", "dB", ParameterKind::OutputGain, NEUTRAL_GAIN),
    automatable("Listen", "", ParameterKind::Choice(LISTEN_CHOICES), 0.0),
    switch("Bypass"),
    fixed_choice("Phase", PHASE_CHOICES, MINIMUM_PHASE),
    fixed_choice("Slope", SLOPE_CHOICES, 0.0),
    switch("Delta"),
    switch("Mono"),
    switch("Band 1: Solo"),
    switch("Band 2: Solo"),
    switch("Band 3: Solo"),
    crossover("High Crossover", DEFAULT_CROSSOVERS[2]),
    band_gain("Band 4: Mid"),
    band_gain("Band 4: Side"),
    width("Band 4: Width"),
    switch("Band 4: Solo"),
    switch("Band 1: Swap L/R"),
    switch("Band 1: Invert Left"),
    switch("Band 1: Invert Right"),
    switch("Band 2: Swap L/R"),
    switch("Band 2: Invert Left"),
    switch("Band 2: Invert Right"),
    switch("Band 3: Swap L/R"),
    switch("Band 3: Invert Left"),
    switch("Band 3: Invert Right"),
    switch("Band 4: Swap L/R"),
    switch("Band 4: Invert Left"),
    switch("Band 4: Invert Right"),
]);
/// Listen, Bypass, Delta, Mono, and the band solos, which stay out of sounds.
const AUDITION_PARAMETERS: [u32; 8] = [
    LISTEN_PARAMETER,
    BYPASS_PARAMETER,
    DELTA_PARAMETER,
    MONO_PARAMETER,
    BAND_PARAMETERS[0].solo,
    BAND_PARAMETERS[1].solo,
    BAND_PARAMETERS[2].solo,
    BAND_PARAMETERS[3].solo,
];

/// Parameters, saved sound versions, and preset library of this plugin.
pub static SOUND_SCHEMA: SoundSchema = SoundSchema {
    bundle_id: crate::BUNDLE_ID,
    parameters: &PARAMETERS,
    audition: &AUDITION_PARAMETERS,
    sound_lengths: &[28, 40],
    presets: PresetIdentity {
        folder: "MSControl RS",
        lock_filename: ".mscontrol-rs.lock",
        temporary_prefix: ".mscontrol-rs-preset-",
    },
};

/// Ids of the controls of one band.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BandParameterIds {
    /// Mid gain.
    pub mid: u32,
    /// Side gain.
    pub side: u32,
    /// Width, which multiplies the global one.
    pub width: u32,
    /// Solo switch.
    pub solo: u32,
    /// Swap L/R switch.
    pub swap: u32,
    /// Invert Left switch.
    pub invert_left: u32,
    /// Invert Right switch.
    pub invert_right: u32,
}

/// Every normalized parameter value under its name, detached from live instances.
/// Missing fields of a document take their fixed defaults.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Snapshot {
    /// Mid gain of the whole signal.
    pub mid: f64,
    /// Side gain of the whole signal.
    pub side: f64,
    /// Width of the whole signal.
    pub width: f64,
    /// Recover.
    pub recover: f64,
    /// Pan, centered at one half.
    pub pan: f64,
    /// Pan Law choice.
    pub pan_law: f64,
    /// Bands choice.
    pub band_count: f64,
    /// Crossovers from the lowest, on the logarithmic range.
    pub crossovers: [f64; CROSSOVER_COUNT],
    /// Controls of the bands from the lowest.
    pub bands: [BandSnapshot; MAX_BANDS],
    /// Swap switch.
    pub swap: f64,
    /// Polarity switch of the left channel.
    pub invert_left: f64,
    /// Polarity switch of the right channel.
    pub invert_right: f64,
    /// Output gain.
    pub gain: f64,
    /// Listen choice.
    pub listen: f64,
    /// Bypass switch.
    pub bypass: f64,
    /// Phase choice.
    pub phase: f64,
    /// Slope choice.
    pub slope: f64,
    /// Delta switch.
    pub delta: f64,
    /// Mono switch.
    pub mono: f64,
}

/// Normalized controls of one band under their names.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BandSnapshot {
    /// Mid gain.
    pub mid: f64,
    /// Side gain.
    pub side: f64,
    /// Width.
    pub width: f64,
    /// Solo switch.
    pub solo: f64,
    /// Swap L/R switch.
    pub swap: f64,
    /// Invert Left switch.
    pub invert_left: f64,
    /// Invert Right switch.
    pub invert_right: f64,
}

/// The shared parameter values together with the remembered editor preferences of an instance.
/// It dereferences to the store, and adds the named snapshot and the publication to the DSP.
pub struct Parameters {
    /// Authoritative values, local history, and comparison.
    store: ParameterStore,
    /// Editor choices outside the sound, shared by editors and state callbacks, and never read by the audio thread.
    pub editor: PreferenceStore,
}

impl BandParameterIds {
    /// Names the trims, solo and appended channel switches.
    const fn new(band: u32, mid: u32, solo: u32) -> Self {
        let swap = 36 + 3 * band;
        Self {
            mid,
            side: mid + 1,
            width: mid + 2,
            solo,
            swap,
            invert_left: swap + 1,
            invert_right: swap + 2,
        }
    }
}

impl Snapshot {
    /// Returns every value in id order.
    #[must_use]
    pub fn values(mut self) -> NormalizedValues {
        self.fields().into_iter().map(|value| *value).collect()
    }

    /// Lists the fields in id order, the only place that relates the names to the ids.
    const fn fields(&mut self) -> [&mut f64; PARAMETER_COUNT] {
        let [low_crossover, mid_crossover, high_crossover] = &mut self.crossovers;
        let [first, second, third, fourth] = &mut self.bands;
        [
            &mut self.mid,
            &mut self.side,
            &mut self.width,
            &mut self.recover,
            &mut self.pan,
            &mut self.pan_law,
            &mut self.band_count,
            low_crossover,
            mid_crossover,
            &mut first.mid,
            &mut first.side,
            &mut first.width,
            &mut second.mid,
            &mut second.side,
            &mut second.width,
            &mut third.mid,
            &mut third.side,
            &mut third.width,
            &mut self.swap,
            &mut self.invert_left,
            &mut self.invert_right,
            &mut self.gain,
            &mut self.listen,
            &mut self.bypass,
            &mut self.phase,
            &mut self.slope,
            &mut self.delta,
            &mut self.mono,
            &mut first.solo,
            &mut second.solo,
            &mut third.solo,
            high_crossover,
            &mut fourth.mid,
            &mut fourth.side,
            &mut fourth.width,
            &mut fourth.solo,
            &mut first.swap,
            &mut first.invert_left,
            &mut first.invert_right,
            &mut second.swap,
            &mut second.invert_left,
            &mut second.invert_right,
            &mut third.swap,
            &mut third.invert_left,
            &mut third.invert_right,
            &mut fourth.swap,
            &mut fourth.invert_left,
            &mut fourth.invert_right,
        ]
    }
}

impl From<NormalizedValues> for Snapshot {
    /// Names the values of a store by their ids.
    fn from(values: NormalizedValues) -> Self {
        let mut snapshot = Self::default();
        for (field, value) in snapshot.fields().into_iter().zip(values.iter()) {
            *field = *value;
        }
        snapshot
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            mid: NEUTRAL_BAND_GAIN,
            side: NEUTRAL_BAND_GAIN,
            width: NEUTRAL,
            recover: 0.0,
            pan: NEUTRAL,
            pan_law: 0.0,
            band_count: 0.0,
            crossovers: DEFAULT_CROSSOVERS,
            bands: [BandSnapshot::default(); MAX_BANDS],
            swap: 0.0,
            invert_left: 0.0,
            invert_right: 0.0,
            gain: NEUTRAL_GAIN,
            listen: 0.0,
            bypass: 0.0,
            phase: MINIMUM_PHASE,
            slope: 0.0,
            delta: 0.0,
            mono: 0.0,
        }
    }
}

impl Default for BandSnapshot {
    fn default() -> Self {
        Self {
            mid: NEUTRAL_BAND_GAIN,
            side: NEUTRAL_BAND_GAIN,
            width: NEUTRAL,
            solo: 0.0,
            swap: 0.0,
            invert_left: 0.0,
            invert_right: 0.0,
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
    /// Starts with the default sound and the default editor preferences.
    #[must_use]
    pub fn new() -> Self {
        Self {
            store: ParameterStore::new(&SOUND_SCHEMA),
            editor: PreferenceStore::default(),
        }
    }

    /// Samples the independent atomics into a detached snapshot.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        self.store.values().into()
    }

    /// Returns the phase mode that the current value selects, without allocating, locking, or waiting.
    #[must_use]
    pub fn phase_mode(&self) -> PhaseMode {
        phase_mode(self.store.get(PHASE_PARAMETER).unwrap_or(MINIMUM_PHASE))
    }

    /// Samples the values into the targets of the processor, without allocating, locking, or waiting.
    ///
    /// Only the exclusive audio owner calls this.
    /// When a restore overlaps the read, the targets keep the values of the previous block,
    /// and the next block publishes the complete restored state.
    pub fn publish(&self, shared: &SharedState) {
        if let Some(values) = self.store.coherent_values() {
            shared.set_parameters(&strip_parameters(&values));
        }
    }
}

impl Default for Parameters {
    fn default() -> Self {
        Self::new()
    }
}

/// Converts normalized values in id order to the plain controls of the processor.
#[must_use]
pub fn strip_parameters(values: &NormalizedValues) -> StripParameters {
    let plain = |id: u32| {
        SOUND_SCHEMA
            .parameter(id)
            .zip(values.get(id as usize))
            .map_or(0.0, |(spec, value)| spec.normalized_to_plain(*value))
    };
    let number = |id: u32| plain(id) as f32;
    let index = |id: u32| plain(id) as usize;
    let switch = |id: u32| plain(id) >= 0.5;
    StripParameters {
        mid_decibels: number(MID_PARAMETER),
        side_decibels: number(SIDE_PARAMETER),
        width: number(WIDTH_PARAMETER),
        recover_percent: number(RECOVER_PARAMETER),
        pan_percent: number(PAN_PARAMETER),
        output_decibels: number(OUTPUT_GAIN_PARAMETER),
        crossovers: CROSSOVER_PARAMETERS.map(number),
        bands: BAND_PARAMETERS.map(|band| BandParameters {
            mid_decibels: number(band.mid),
            side_decibels: number(band.side),
            width: number(band.width),
            solo: switch(band.solo),
            swap: switch(band.swap),
            invert_left: switch(band.invert_left),
            invert_right: switch(band.invert_right),
        }),
        band_count: MIN_BANDS + index(BAND_COUNT_PARAMETER),
        phase_mode: phase_mode(plain(PHASE_PARAMETER)),
        slope: if switch(SLOPE_PARAMETER) {
            CrossoverSlope::Decibels48
        } else {
            CrossoverSlope::Decibels24
        },
        pan_law: PanLaw::from_index(index(PAN_LAW_PARAMETER)),
        listen: Listen::from_index(index(LISTEN_PARAMETER)),
        swap: switch(SWAP_PARAMETER),
        invert_left: switch(INVERT_LEFT_PARAMETER),
        invert_right: switch(INVERT_RIGHT_PARAMETER),
        delta: switch(DELTA_PARAMETER),
        mono: switch(MONO_PARAMETER),
        bypass: switch(BYPASS_PARAMETER),
    }
}

/// Maps the event offsets of a block to the controls that glide from them.
#[must_use]
pub fn strip_offsets(offsets: &ParameterOffsets) -> StripOffsets {
    let offset = |id: u32| offsets.get(id);
    StripOffsets {
        mid: offset(MID_PARAMETER),
        side: offset(SIDE_PARAMETER),
        width: offset(WIDTH_PARAMETER),
        recover: offset(RECOVER_PARAMETER),
        pan: offset(PAN_PARAMETER),
        output: offset(OUTPUT_GAIN_PARAMETER),
        crossovers: CROSSOVER_PARAMETERS.map(offset),
        bands: BAND_PARAMETERS.map(|band| BandOffsets {
            mid: offset(band.mid),
            side: offset(band.side),
            width: offset(band.width),
            solo: offset(band.solo),
            swap: offset(band.swap),
            invert_left: offset(band.invert_left),
            invert_right: offset(band.invert_right),
        }),
        band_count: offset(BAND_COUNT_PARAMETER),
        phase_mode: offset(PHASE_PARAMETER),
        slope: offset(SLOPE_PARAMETER),
        pan_law: offset(PAN_LAW_PARAMETER),
        listen: offset(LISTEN_PARAMETER),
        swap: offset(SWAP_PARAMETER),
        invert_left: offset(INVERT_LEFT_PARAMETER),
        invert_right: offset(INVERT_RIGHT_PARAMETER),
        delta: offset(DELTA_PARAMETER),
        mono: offset(MONO_PARAMETER),
        bypass: offset(BYPASS_PARAMETER),
    }
}

/// Returns the mode that a Phase value selects.
fn phase_mode(value: f64) -> PhaseMode {
    if value >= 0.5 {
        PhaseMode::Minimum
    } else {
        PhaseMode::Linear
    }
}

/// Gives every specification its position as its id.
#[expect(clippy::indexing_slicing, reason = "compile-time evaluation checks every index")]
const fn numbered(mut specifications: [ParameterSpec; PARAMETER_COUNT]) -> [ParameterSpec; PARAMETER_COUNT] {
    let mut index = 0;
    while index < PARAMETER_COUNT {
        specifications[index].id = index as u32;
        index += 1;
    }
    specifications
}

/// Describes a parameter that hosts can automate, before it has its id.
const fn automatable(
    title: &'static str,
    units: &'static str,
    kind: ParameterKind,
    default_normalized: f64,
) -> ParameterSpec {
    ParameterSpec {
        id: 0,
        title,
        units,
        kind,
        default_normalized,
        automatable: true,
    }
}

/// Describes a Mid or Side gain, neutral at 0 dB.
const fn band_gain(title: &'static str) -> ParameterSpec {
    automatable(title, "dB", ParameterKind::BandGain, NEUTRAL_BAND_GAIN)
}

/// Describes a Width, neutral at one.
const fn width(title: &'static str) -> ParameterSpec {
    automatable(title, "", ParameterKind::Width, NEUTRAL)
}

/// Describes a crossover with its default position.
const fn crossover(title: &'static str, default_normalized: f64) -> ParameterSpec {
    automatable(title, "Hz", ParameterKind::Crossover, default_normalized)
}

/// Describes a switch that starts off.
const fn switch(title: &'static str) -> ParameterSpec {
    automatable(title, "", ParameterKind::Switch, 0.0)
}

/// Describes a choice that changes the processing topology, which hosts can edit and save but not automate.
const fn fixed_choice(title: &'static str, choices: &'static [&'static str], default_normalized: f64) -> ParameterSpec {
    ParameterSpec {
        automatable: false,
        ..automatable(title, "", ParameterKind::Choice(choices), default_normalized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names of the snapshot sit at the ids of the constants, and both defaults agree.
    #[test]
    fn snapshot_names_match_the_ids() {
        assert_eq!(Snapshot::default().values(), SOUND_SCHEMA.defaults());
        let values: NormalizedValues = (0..PARAMETER_COUNT).map(|id| id as f64 / 64.0).collect();
        let snapshot = Snapshot::from(values);
        assert_eq!(snapshot.values(), values);
        let value = |id: u32| f64::from(id) / 64.0;
        assert_eq!(snapshot.crossovers, CROSSOVER_PARAMETERS.map(value));
        for (band, ids) in snapshot.bands.iter().zip(BAND_PARAMETERS) {
            assert_eq!([band.mid, band.side], [ids.mid, ids.side].map(value));
            assert_eq!(
                [band.swap, band.invert_left, band.invert_right],
                [ids.swap, ids.invert_left, ids.invert_right].map(value)
            );
            assert_eq!([band.width, band.solo], [ids.width, ids.solo].map(value));
        }
        for (field, id) in [
            (snapshot.mid, MID_PARAMETER),
            (snapshot.side, SIDE_PARAMETER),
            (snapshot.width, WIDTH_PARAMETER),
            (snapshot.recover, RECOVER_PARAMETER),
            (snapshot.pan, PAN_PARAMETER),
            (snapshot.pan_law, PAN_LAW_PARAMETER),
            (snapshot.band_count, BAND_COUNT_PARAMETER),
            (snapshot.swap, SWAP_PARAMETER),
            (snapshot.invert_left, INVERT_LEFT_PARAMETER),
            (snapshot.invert_right, INVERT_RIGHT_PARAMETER),
            (snapshot.gain, OUTPUT_GAIN_PARAMETER),
            (snapshot.listen, LISTEN_PARAMETER),
            (snapshot.bypass, BYPASS_PARAMETER),
            (snapshot.phase, PHASE_PARAMETER),
            (snapshot.slope, SLOPE_PARAMETER),
            (snapshot.delta, DELTA_PARAMETER),
            (snapshot.mono, MONO_PARAMETER),
        ] {
            assert_eq!(field, value(id), "parameter {id}");
        }
    }

    /// Every event offset reaches the control of its own parameter and no other one.
    #[test]
    fn each_offset_reaches_its_own_control() {
        let mut offsets = ParameterOffsets::default();
        for id in 0..PARAMETER_COUNT as u32 {
            offsets.record(id, id + 100);
        }
        let band = |ids: BandParameterIds| BandOffsets {
            mid: ids.mid + 100,
            side: ids.side + 100,
            width: ids.width + 100,
            solo: ids.solo + 100,
            swap: ids.swap + 100,
            invert_left: ids.invert_left + 100,
            invert_right: ids.invert_right + 100,
        };
        let expected = StripOffsets {
            mid: 100,
            side: 101,
            width: 102,
            recover: 103,
            pan: 104,
            pan_law: 105,
            band_count: 106,
            crossovers: [107, 108, 131],
            bands: BAND_PARAMETERS.map(band),
            swap: 118,
            invert_left: 119,
            invert_right: 120,
            output: 121,
            listen: 122,
            bypass: 123,
            phase_mode: 124,
            slope: 125,
            delta: 126,
            mono: 127,
        };
        assert_eq!(strip_offsets(&offsets), expected);
    }
}
