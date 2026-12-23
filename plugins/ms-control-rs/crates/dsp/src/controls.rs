//! Glides of every control, and the values that they give the processing for one sample.

use plugin_shared_dsp::{ControlRamp, ramp_samples};

use crate::parameters::{Listen, PanLaw, StripParameters, gain_from_decibels, pan_share, trim_gain};

/// Sample rate assumed before preparation and in place of an unusable host rate, in hertz.
pub const DEFAULT_SAMPLE_RATE: f32 = 48_000.0;

/// One value of a kind for every control.
///
/// Switches and choices are weights from zero to one, so a change crossfades instead of jumping,
/// and the polarities lie between one and minus one.
#[derive(Clone, Copy, Debug)]
pub struct ControlSet<T> {
    /// Weight of the swapped channels.
    pub swap: T,
    /// Polarity of the left channel after the swap.
    pub left_polarity: T,
    /// Polarity of the right channel after the swap.
    pub right_polarity: T,
    /// Linear Mid gain.
    pub mid_gain: T,
    /// Linear Side gain.
    pub side_gain: T,
    /// Side scale after the Side gain.
    pub width: T,
    /// Pan from minus one for fully left to one for fully right.
    pub pan: T,
    /// Weight of the transferring Pan law against the attenuating one.
    pub transfer: T,
    /// Linear output gain.
    pub output_gain: T,
    /// Weight of the stereo signal in the output.
    pub stereo: T,
    /// Weight of Mid on both output channels.
    pub mid: T,
    /// Weight of Side on both output channels.
    pub side: T,
    /// Weight of the processed output against the unprocessed input.
    pub wet: T,
}

/// Value of every control for one sample.
pub type StripValues = ControlSet<f32>;

/// Glides of every control toward its target, advanced once per sample.
pub struct StripControls {
    /// Glide of each control.
    ramps: ControlSet<ControlRamp>,
    /// Values of the current sample.
    values: StripValues,
    /// Samples until the last glide has ended.
    moving_samples: u32,
    /// Length of a glide in samples.
    ramp_samples: u32,
    /// Whether every glide has settled at a value that returns the input unchanged.
    neutral: bool,
}

impl<T> ControlSet<T> {
    /// Calls a function with each control of this set and the same control of another one.
    fn zip_with<U>(&mut self, other: &mut ControlSet<U>, mut function: impl FnMut(&mut T, &mut U)) {
        function(&mut self.swap, &mut other.swap);
        function(&mut self.left_polarity, &mut other.left_polarity);
        function(&mut self.right_polarity, &mut other.right_polarity);
        function(&mut self.mid_gain, &mut other.mid_gain);
        function(&mut self.side_gain, &mut other.side_gain);
        function(&mut self.width, &mut other.width);
        function(&mut self.pan, &mut other.pan);
        function(&mut self.transfer, &mut other.transfer);
        function(&mut self.output_gain, &mut other.output_gain);
        function(&mut self.stereo, &mut other.stereo);
        function(&mut self.mid, &mut other.mid);
        function(&mut self.side, &mut other.side);
        function(&mut self.wet, &mut other.wet);
    }
}

impl StripValues {
    /// Converts parameters to the values that the glides end at.
    fn from_parameters(parameters: &StripParameters) -> Self {
        Self {
            swap: weight(parameters.swap),
            left_polarity: polarity(parameters.invert_left),
            right_polarity: polarity(parameters.invert_right),
            mid_gain: trim_gain(parameters.mid_decibels),
            side_gain: trim_gain(parameters.side_decibels),
            width: parameters.width,
            pan: pan_share(parameters.pan_percent),
            transfer: weight(parameters.pan_law == PanLaw::Transfer),
            output_gain: gain_from_decibels(parameters.output_decibels),
            stereo: weight(parameters.listen == Listen::Stereo),
            mid: weight(parameters.listen == Listen::Mid),
            side: weight(parameters.listen == Listen::Side),
            wet: weight(!parameters.bypass),
        }
    }

    /// Returns whether these values leave the input unchanged,
    /// either because the strip is bypassed or because every stage is neutral.
    const fn are_neutral(&self) -> bool {
        is_zero(self.wet)
            || (is_unity(self.wet)
                && is_zero(self.swap)
                && is_unity(self.left_polarity)
                && is_unity(self.right_polarity)
                && is_unity(self.mid_gain)
                && is_unity(self.side_gain)
                && is_unity(self.width)
                && is_zero(self.pan)
                && is_unity(self.output_gain)
                && is_unity(self.stereo))
    }
}

impl StripControls {
    /// Starts settled at neutral parameters, for the default sample rate.
    pub fn new() -> Self {
        let values = StripValues::from_parameters(&StripParameters::default());
        let settled = ControlRamp::new(0.0);
        let mut controls = Self {
            ramps: ControlSet {
                swap: settled,
                left_polarity: settled,
                right_polarity: settled,
                mid_gain: settled,
                side_gain: settled,
                width: settled,
                pan: settled,
                transfer: settled,
                output_gain: settled,
                stereo: settled,
                mid: settled,
                side: settled,
                wet: settled,
            },
            values,
            moving_samples: 0,
            ramp_samples: ramp_samples(DEFAULT_SAMPLE_RATE),
            neutral: false,
        };
        controls.set_targets(&StripParameters::default());
        controls.settle();
        controls
    }

    /// Sets the length of the following glides for a positive sample rate in hertz.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.ramp_samples = ramp_samples(sample_rate);
    }

    /// Starts to glide from the next sample to the values of changed parameters.
    /// An unchanged value keeps its glide running, so repeating the parameters never restarts one.
    pub fn set_targets(&mut self, parameters: &StripParameters) {
        let mut targets = StripValues::from_parameters(parameters);
        let samples = self.ramp_samples;
        let mut changed = false;
        self.ramps.zip_with(&mut targets, |ramp, target| {
            if ramp.final_target().to_bits() != target.to_bits() {
                ramp.set_target(*target, samples);
                changed = true;
            }
        });
        if changed {
            // A rate too low for a glide still needs one advance to pick up the new values.
            self.moving_samples = samples.max(1);
            self.neutral = false;
        }
    }

    /// Advances every glide by one sample.
    #[inline]
    pub fn advance(&mut self) {
        if self.moving_samples == 0 {
            return;
        }
        self.moving_samples -= 1;
        self.ramps
            .zip_with(&mut self.values, |ramp, value| *value = ramp.advance());
        self.neutral = self.moving_samples == 0 && self.values.are_neutral();
    }

    /// Ends every glide at its target.
    pub fn settle(&mut self) {
        self.moving_samples = 0;
        self.ramps.zip_with(&mut self.values, |ramp, value| {
            ramp.settle();
            *value = ramp.advance();
        });
        self.neutral = self.values.are_neutral();
    }

    /// Returns the values of the current sample.
    pub const fn values(&self) -> &StripValues {
        &self.values
    }

    /// Returns whether every glide has settled at a value that returns the input unchanged.
    pub const fn is_neutral(&self) -> bool {
        self.neutral
    }
}

/// Returns whether a value is exactly one, which lets a stage skip its arithmetic and stay exact.
#[inline]
pub const fn is_unity(value: f32) -> bool {
    value.to_bits() == 1.0_f32.to_bits()
}

/// Returns whether a value is exactly zero.
#[inline]
pub const fn is_zero(value: f32) -> bool {
    value == 0.0
}

/// Returns the weight of a switch, one while it is on.
const fn weight(enabled: bool) -> f32 {
    if enabled { 1.0 } else { 0.0 }
}

/// Returns the polarity factor of a channel.
const fn polarity(inverted: bool) -> f32 {
    if inverted { -1.0 } else { 1.0 }
}
