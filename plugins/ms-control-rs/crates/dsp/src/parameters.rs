//! Plain parameter values of the strip, their automation offsets, and the conversions to linear processing units.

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
    /// Pan in percent, from fully left at minus [`PAN_MAX_PERCENT`] to fully right.
    pub pan_percent: f32,
    /// Output gain in decibels.
    pub output_decibels: f32,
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
    /// Whether the output is the unprocessed input.
    pub bypass: bool,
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
    /// Offset of Pan.
    pub pan: u32,
    /// Offset of the output gain.
    pub output: u32,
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
    /// Offset of Bypass.
    pub bypass: u32,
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
}

impl Default for StripParameters {
    fn default() -> Self {
        Self {
            mid_decibels: 0.0,
            side_decibels: 0.0,
            width: 1.0,
            pan_percent: 0.0,
            output_decibels: 0.0,
            pan_law: PanLaw::default(),
            listen: Listen::default(),
            swap: false,
            invert_left: false,
            invert_right: false,
            bypass: false,
        }
    }
}

impl StripParameters {
    /// Takes over every value of `next` whose offset lies at or before a position in the block.
    pub(crate) const fn take_due(&mut self, next: &Self, offsets: &StripOffsets, position: u32) {
        take(&mut self.mid_decibels, next.mid_decibels, offsets.mid, position);
        take(&mut self.side_decibels, next.side_decibels, offsets.side, position);
        take(&mut self.width, next.width, offsets.width, position);
        take(&mut self.pan_percent, next.pan_percent, offsets.pan, position);
        take(
            &mut self.output_decibels,
            next.output_decibels,
            offsets.output,
            position,
        );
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
        take(&mut self.bypass, next.bypass, offsets.bypass, position);
    }
}

impl StripOffsets {
    /// Returns the nearest offset after a position in the block.
    pub(crate) fn next_after(&self, position: u32) -> Option<u32> {
        [
            self.mid,
            self.side,
            self.width,
            self.pan,
            self.output,
            self.pan_law,
            self.listen,
            self.swap,
            self.invert_left,
            self.invert_right,
            self.bypass,
        ]
        .into_iter()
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
    pub const ALL: [Self; 3] = [Self::Stereo, Self::Mid, Self::Side];

    /// Returns the choice at an index, or the last one for a higher index.
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Stereo,
            1 => Self::Mid,
            _ => Self::Side,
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
