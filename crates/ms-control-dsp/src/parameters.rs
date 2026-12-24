//! Plain parameter values of the strip, their automation offsets, and the conversions to linear processing units.

use plugin_shared_dsp::{CrossoverSlope, PhaseMode};

/// Lowest Mid and Side gain in decibels, which turns the signal off.
pub const GAIN_OFF_DECIBELS: f32 = -60.0;
/// Highest Mid and Side gain in decibels.
pub const GAIN_MAX_DECIBELS: f32 = 12.0;
/// Lowest output gain in decibels, which stays audible.
pub const OUTPUT_MIN_DECIBELS: f32 = -24.0;
/// Highest output gain in decibels.
pub const OUTPUT_MAX_DECIBELS: f32 = 12.0;
/// Highest Width.
pub const WIDTH_MAX: f32 = 2.0;
/// Highest Recover in percent.
pub const RECOVER_MAX_PERCENT: f32 = 200.0;
/// Fewest bands that the band count selects.
pub const MIN_BANDS: usize = 2;
/// Most bands that the band count selects.
pub const MAX_BANDS: usize = 4;
/// Crossovers between the most bands. Fewer bands use the lowest ones.
pub const CROSSOVER_COUNT: usize = MAX_BANDS - 1;
/// Lowest crossover frequency in hertz.
pub const CROSSOVER_MIN_HERTZ: f32 = 20.0;
/// Highest crossover frequency in hertz.
pub const CROSSOVER_MAX_HERTZ: f32 = 20_000.0;
/// Crossover frequencies of a new instance in hertz.
pub const DEFAULT_CROSSOVERS: [f32; CROSSOVER_COUNT] = [120.0, 500.0, 5000.0];
/// Pan fully to one side in percent.
pub const PAN_MAX_PERCENT: f32 = 100.0;

/// Half of the 0.01 dB step of the gain parameters, within which a gain counts as exactly unity.
const UNITY_GAIN_TOLERANCE_DECIBELS: f32 = 0.005;
/// Half of the one percent step of the Pan parameter, within which it counts as exactly centered.
const CENTER_PAN_TOLERANCE_PERCENT: f32 = 0.5;

/// Every control of the strip in the units that a host shows, neutral by default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripParameters {
    /// Mid gain in decibels, where [`GAIN_OFF_DECIBELS`] turns Mid off.
    pub mid_decibels: f32,
    /// Side gain in decibels, where [`GAIN_OFF_DECIBELS`] turns Side off.
    pub side_decibels: f32,
    /// Side scale after the Side gain, from 0 for mono to [`WIDTH_MAX`].
    pub width: f32,
    /// Share of the Side removed by a Width below one that returns in Mid, in percent.
    /// Mono input ignores it.
    pub recover_percent: f32,
    /// Pan in percent, from fully left at minus [`PAN_MAX_PERCENT`] to fully right.
    pub pan_percent: f32,
    /// Output gain in decibels.
    pub output_decibels: f32,
    /// Requested crossover frequencies in hertz, which play in ascending order at least a third of an octave apart.
    pub crossovers: [f32; CROSSOVER_COUNT],
    /// Trims of each band, from the lowest. Bands above the count have no effect.
    pub bands: [BandParameters; MAX_BANDS],
    /// Number of bands, from [`MIN_BANDS`] to [`MAX_BANDS`].
    pub band_count: usize,
    /// How the bands are split. A change fades through silence.
    pub phase_mode: PhaseMode,
    /// Slope of the minimum-phase crossovers. A change fades through silence.
    pub slope: CrossoverSlope,
    /// How Pan moves the signal.
    pub pan_law: PanLaw,
    /// What the output carries.
    pub listen: Listen,
    /// Whether the input channels trade places before everything else.
    pub swap: bool,
    /// Whether the left channel is inverted after the swap.
    pub invert_left: bool,
    /// Whether the right channel is inverted after the swap.
    pub invert_right: bool,
    /// Whether the output keeps only what the processing changes.
    pub delta: bool,
    /// Whether the output is folded to mono after everything else, Bypass included.
    pub mono: bool,
    /// Whether the output is the unprocessed input.
    pub bypass: bool,
}

/// Trims of one band, which act on top of the global Mid, Side, and Width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandParameters {
    /// Mid gain in decibels, where [`GAIN_OFF_DECIBELS`] turns the Mid of the band off.
    pub mid_decibels: f32,
    /// Side gain in decibels, where [`GAIN_OFF_DECIBELS`] turns the Side of the band off.
    pub side_decibels: f32,
    /// Side scale that multiplies the global Width.
    pub width: f32,
    /// Whether only this band and the other soloed ones are heard.
    pub solo: bool,
    /// Swap L/R of this band.
    pub swap: bool,
    /// Invert Left of this band.
    pub invert_left: bool,
    /// Invert Right of this band.
    pub invert_right: bool,
}

/// Frame offsets from the start of a host block at which changed parameters start to glide.
///
/// An offset has no effect while its parameter keeps its value.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StripOffsets {
    /// Offset of the Mid gain.
    pub mid: u32,
    /// Offset of the Side gain.
    pub side: u32,
    /// Offset of Width.
    pub width: u32,
    /// Offset of Recover.
    pub recover: u32,
    /// Offset of Pan.
    pub pan: u32,
    /// Offset of the output gain.
    pub output: u32,
    /// Offset of each crossover.
    pub crossovers: [u32; CROSSOVER_COUNT],
    /// Offsets of each band.
    pub bands: [BandOffsets; MAX_BANDS],
    /// Offset of the band count.
    pub band_count: u32,
    /// Offset of the phase mode.
    pub phase_mode: u32,
    /// Offset of the slope.
    pub slope: u32,
    /// Offset of the Pan law.
    pub pan_law: u32,
    /// Offset of Listen.
    pub listen: u32,
    /// Offset of the channel swap.
    pub swap: u32,
    /// Offset of the left polarity.
    pub invert_left: u32,
    /// Offset of the right polarity.
    pub invert_right: u32,
    /// Offset of Delta.
    pub delta: u32,
    /// Offset of Mono.
    pub mono: u32,
    /// Offset of Bypass.
    pub bypass: u32,
}

/// Frame offsets from the start of a host block at which the changed trims of one band start to glide.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BandOffsets {
    /// Offset of the Mid gain.
    pub mid: u32,
    /// Offset of the Side gain.
    pub side: u32,
    /// Offset of Width.
    pub width: u32,
    /// Offset of the solo.
    pub solo: u32,
    /// Swap L/R of this band.
    pub swap: u32,
    /// Invert Left of this band.
    pub invert_left: u32,
    /// Invert Right of this band.
    pub invert_right: u32,
}

/// How Pan moves a stereo signal.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PanLaw {
    /// Moves the signal of the attenuated channel into the receiving one.
    #[default]
    Transfer,
    /// Only attenuates the channel away from the pan direction.
    Balance,
}

/// What the output carries.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Listen {
    /// The processed stereo signal.
    #[default]
    Stereo,
    /// The processed Mid on both channels.
    Mid,
    /// The processed Side on both channels.
    Side,
    /// The stereo signal with Delta on, whatever its own switch is.
    Delta,
}

impl Default for StripParameters {
    fn default() -> Self {
        Self {
            mid_decibels: 0.0,
            side_decibels: 0.0,
            width: 1.0,
            recover_percent: 0.0,
            pan_percent: 0.0,
            output_decibels: 0.0,
            crossovers: DEFAULT_CROSSOVERS,
            bands: [BandParameters::default(); MAX_BANDS],
            band_count: MIN_BANDS,
            phase_mode: PhaseMode::Minimum,
            slope: CrossoverSlope::default(),
            pan_law: PanLaw::default(),
            listen: Listen::default(),
            swap: false,
            invert_left: false,
            invert_right: false,
            delta: false,
            mono: false,
            bypass: false,
        }
    }
}

impl StripParameters {
    /// Takes over every value of `next` whose offset lies at or before a position in the block.
    pub(crate) fn take_due(&mut self, next: &Self, offsets: &StripOffsets, position: u32) {
        take(&mut self.mid_decibels, next.mid_decibels, offsets.mid, position);
        take(&mut self.side_decibels, next.side_decibels, offsets.side, position);
        take(&mut self.width, next.width, offsets.width, position);
        take(
            &mut self.recover_percent,
            next.recover_percent,
            offsets.recover,
            position,
        );
        take(&mut self.pan_percent, next.pan_percent, offsets.pan, position);
        take(
            &mut self.output_decibels,
            next.output_decibels,
            offsets.output,
            position,
        );
        for ((current, next), &offset) in self.crossovers.iter_mut().zip(next.crossovers).zip(&offsets.crossovers) {
            take(current, next, offset, position);
        }
        for ((current, next), offsets) in self.bands.iter_mut().zip(&next.bands).zip(&offsets.bands) {
            take(&mut current.mid_decibels, next.mid_decibels, offsets.mid, position);
            take(&mut current.side_decibels, next.side_decibels, offsets.side, position);
            take(&mut current.width, next.width, offsets.width, position);
            take(&mut current.solo, next.solo, offsets.solo, position);
            take(&mut current.swap, next.swap, offsets.swap, position);
            take(
                &mut current.invert_left,
                next.invert_left,
                offsets.invert_left,
                position,
            );
            take(
                &mut current.invert_right,
                next.invert_right,
                offsets.invert_right,
                position,
            );
        }
        take(&mut self.band_count, next.band_count, offsets.band_count, position);
        take(&mut self.phase_mode, next.phase_mode, offsets.phase_mode, position);
        take(&mut self.slope, next.slope, offsets.slope, position);
        take(&mut self.pan_law, next.pan_law, offsets.pan_law, position);
        take(&mut self.listen, next.listen, offsets.listen, position);
        take(&mut self.swap, next.swap, offsets.swap, position);
        take(&mut self.invert_left, next.invert_left, offsets.invert_left, position);
        take(
            &mut self.invert_right,
            next.invert_right,
            offsets.invert_right,
            position,
        );
        take(&mut self.delta, next.delta, offsets.delta, position);
        take(&mut self.mono, next.mono, offsets.mono, position);
        take(&mut self.bypass, next.bypass, offsets.bypass, position);
    }
}

impl Default for BandParameters {
    fn default() -> Self {
        Self {
            mid_decibels: 0.0,
            side_decibels: 0.0,
            width: 1.0,
            solo: false,
            swap: false,
            invert_left: false,
            invert_right: false,
        }
    }
}

impl StripOffsets {
    /// Returns the nearest offset after a position in the block.
    pub(crate) fn next_after(&self, position: u32) -> Option<u32> {
        [
            self.mid,
            self.side,
            self.width,
            self.recover,
            self.pan,
            self.output,
            self.band_count,
            self.phase_mode,
            self.slope,
            self.pan_law,
            self.listen,
            self.swap,
            self.invert_left,
            self.invert_right,
            self.delta,
            self.mono,
            self.bypass,
        ]
        .into_iter()
        .chain(self.crossovers)
        .chain(self.bands.iter().flat_map(|band| {
            [
                band.mid,
                band.side,
                band.width,
                band.solo,
                band.swap,
                band.invert_left,
                band.invert_right,
            ]
        }))
        .filter(|&offset| offset > position)
        .min()
    }
}

impl PanLaw {
    /// Every law in the order of its parameter's choices.
    pub const ALL: [Self; 2] = [Self::Transfer, Self::Balance];

    /// Returns the law at a choice index, or the last one for a higher index.
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Transfer,
            _ => Self::Balance,
        }
    }
}

impl Listen {
    /// Every choice in the order of its parameter's choices.
    pub const ALL: [Self; 4] = [Self::Stereo, Self::Mid, Self::Side, Self::Delta];

    /// Returns the choice at an index, or the last one for a higher index.
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Stereo,
            1 => Self::Mid,
            2 => Self::Side,
            _ => Self::Delta,
        }
    }
}

/// Converts a Mid or Side gain to a linear gain, with silence at the bottom of its range.
pub fn trim_gain(decibels: f32) -> f32 {
    if decibels <= GAIN_OFF_DECIBELS {
        0.0
    } else {
        gain_from_decibels(decibels)
    }
}

/// Converts decibels to a linear gain, treating values within half a parameter step of 0 dB as exactly unity.
///
/// A host may store 0 dB with a rounding error, and only an exact unity gain passes the input through bit for bit.
pub fn gain_from_decibels(decibels: f32) -> f32 {
    if decibels.abs() < UNITY_GAIN_TOLERANCE_DECIBELS {
        1.0
    } else {
        10.0_f32.powf(decibels * 0.05)
    }
}

/// Converts Pan to a share from minus one to one, treating values within half a parameter step as exactly centered.
pub fn pan_share(percent: f32) -> f32 {
    if percent.abs() < CENTER_PAN_TOLERANCE_PERCENT {
        0.0
    } else {
        (percent / PAN_MAX_PERCENT).clamp(-1.0, 1.0)
    }
}

/// Replaces a value once its offset has been reached.
const fn take<T: Copy>(current: &mut T, next: T, offset: u32, position: u32) {
    if offset <= position {
        *current = next;
    }
}
