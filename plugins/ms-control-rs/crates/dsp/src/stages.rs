//! Stages that act on one sample and keep no state, each exact while its controls are settled at neutral.

use crate::controls::{BandSet, StripValues, is_unity, is_zero};

/// Swap and polarities of one sample, the stage that acts before any filter.
#[derive(Clone, Copy, Debug)]
pub struct InputControls {
    /// Weight of the swapped channels.
    swap: f32,
    /// Polarity of the left channel after the swap.
    left_polarity: f32,
    /// Polarity of the right channel after the swap.
    right_polarity: f32,
}

/// One sample of the signals that a band's gains act on.
#[derive(Clone, Copy, Debug)]
pub struct BandSource {
    /// Mid of the band.
    pub mid: f32,
    /// Side of the band.
    pub side: f32,
    /// Side of the band, shifted by 90 degrees against the other two.
    pub quadrature: f32,
}

/// Gains of one band after its trims scale the global controls.
#[derive(Clone, Copy, Debug)]
pub struct BandGains {
    /// Linear Mid gain.
    pub mid: f32,
    /// Linear Side gain before Width.
    pub side: f32,
    /// Side scale.
    pub width: f32,
    /// Share of the removed Side that returns in Mid.
    pub recovery: f32,
}

/// Mid and Side of one stereo sample, the half sum and half difference of its channels.
#[derive(Clone, Copy, Debug, Default)]
pub struct MidSide {
    /// Half sum of the channels.
    pub mid: f32,
    /// Half difference of the channels, positive for the left one.
    pub side: f32,
}

impl InputControls {
    /// Takes the swap and the polarities of the current sample.
    #[inline]
    pub const fn new(values: &StripValues) -> Self {
        Self {
            swap: values.swap,
            left_polarity: values.left_polarity,
            right_polarity: values.right_polarity,
        }
    }

    /// Takes only the left polarity for both channels, which is all that acts on a mono signal.
    #[inline]
    pub const fn mono(values: &StripValues) -> Self {
        Self {
            swap: 0.0,
            left_polarity: values.left_polarity,
            right_polarity: values.left_polarity,
        }
    }

    /// Applies the swap and then the polarities. Settled controls move or negate the samples exactly.
    #[inline]
    pub fn apply(self, frame: [f32; 2]) -> [f32; 2] {
        self.invert(self.exchange(frame))
    }

    /// Turns a frame that entered through this stage back. It is exact once the controls have settled.
    #[inline]
    pub fn revert(self, frame: [f32; 2]) -> [f32; 2] {
        self.exchange(self.invert(frame))
    }

    /// Trades the channels by the weight of the swap.
    #[inline]
    fn exchange(self, [left, right]: [f32; 2]) -> [f32; 2] {
        if is_zero(self.swap) {
            [left, right]
        } else {
            [blend(self.swap, left, right), blend(self.swap, right, left)]
        }
    }

    /// Applies the polarities.
    #[inline]
    fn invert(self, [left, right]: [f32; 2]) -> [f32; 2] {
        let scale = |polarity: f32, sample: f32| {
            if is_unity(polarity) { sample } else { sample * polarity }
        };
        [scale(self.left_polarity, left), scale(self.right_polarity, right)]
    }
}

impl Default for InputControls {
    fn default() -> Self {
        Self {
            swap: 0.0,
            left_polarity: 1.0,
            right_polarity: 1.0,
        }
    }
}

impl BandGains {
    /// Returns the global controls, which act on the unsplit signal.
    #[inline]
    pub const fn global(values: &StripValues) -> Self {
        Self {
            mid: values.mid_gain,
            side: values.side_gain,
            width: values.width,
            recovery: values.recovery,
        }
    }

    /// Returns the global controls with the trims of one band.
    #[inline]
    pub fn trimmed(values: &StripValues, band: &BandSet<f32>) -> Self {
        Self {
            mid: values.mid_gain * band.mid_gain,
            side: values.side_gain * band.side_gain,
            width: values.width * band.width,
            recovery: values.recovery,
        }
    }

    /// Returns whether the gains leave a signal unchanged.
    #[inline]
    pub const fn are_neutral(&self) -> bool {
        is_unity(self.mid) && is_unity(self.side) && is_unity(self.width) && is_zero(self.recovery)
    }

    /// Applies the gains to one sample.
    ///
    /// Recovery adds the shifted Side that a Width below one removes to Mid.
    /// It follows the Side gain, so turning Side off also silences what it recovers.
    #[inline]
    pub fn apply(&self, source: BandSource) -> MidSide {
        let mut mid = source.mid * self.mid;
        if !is_zero(self.recovery) {
            let removed = (1.0 - self.width).max(0.0) * self.side;
            mid = (self.recovery * removed).mul_add(source.quadrature, mid);
        }
        MidSide {
            mid,
            side: source.side * (self.side * self.width),
        }
    }
}

impl MidSide {
    /// Splits a left and right sample. The sum cannot overflow, so finite channels give a finite result.
    #[inline]
    pub const fn from_channels([left, right]: [f32; 2]) -> Self {
        Self {
            mid: left.midpoint(right),
            side: left.midpoint(-right),
        }
    }

    /// Returns the left and right samples.
    #[inline]
    pub const fn channels(self) -> [f32; 2] {
        [self.mid + self.side, self.mid - self.side]
    }

    /// Adds another sample scaled by a weight.
    #[inline]
    pub const fn add(&mut self, weight: f32, other: Self) {
        self.mid = weight.mul_add(other.mid, self.mid);
        self.side = weight.mul_add(other.side, self.side);
    }
}

/// Applies Pan, the output gain, Delta, Listen, the bypass crossfade, and the mono fold to a processed stereo sample.
///
/// The reference is the unprocessed input behind the same filters as the processed sample, which Delta subtracts.
#[inline]
pub fn output_stage(values: &StripValues, processed: [f32; 2], reference: [f32; 2], dry: [f32; 2]) -> [f32; 2] {
    let [mut left, mut right] = pan(values, processed);
    if !is_unity(values.output_gain) {
        left *= values.output_gain;
        right *= values.output_gain;
    }
    let [reference_left, reference_right] = reference;
    left = subtract_reference(values, left, reference_left);
    right = subtract_reference(values, right, reference_right);
    let source = MidSide::from_channels([left, right]);
    let [dry_left, dry_right] = dry;
    fold_to_mono(
        values,
        [
            blend_dry(values.wet, dry_left, listen(values, left, source)),
            blend_dry(values.wet, dry_right, listen(values, right, source)),
        ],
    )
}

/// Applies the output gain, Delta, Listen, and the bypass crossfade to a processed mono sample, which is its own Mid.
#[inline]
pub fn mono_output_stage(values: &StripValues, processed: f32, reference: f32, dry: f32) -> f32 {
    let output = if is_unity(values.output_gain) {
        processed
    } else {
        processed * values.output_gain
    };
    let output = subtract_reference(values, output, reference);
    let source = MidSide { mid: output, side: 0.0 };
    blend_dry(values.wet, dry, listen(values, output, source))
}

/// Crossfades from one sample to another. A settled weight returns either one exactly.
#[inline]
pub fn blend(weight: f32, from: f32, to: f32) -> f32 {
    if is_unity(weight) {
        to
    } else if is_zero(weight) {
        from
    } else {
        weight.mul_add(to, (1.0 - weight) * from)
    }
}

/// Crossfades from the unprocessed to the processed sample.
/// Equal samples stay exact during the glide too, so the bypass of a neutral strip never changes its input.
#[inline]
fn blend_dry(wet: f32, dry: f32, processed: f32) -> f32 {
    if processed.to_bits() == dry.to_bits() {
        dry
    } else {
        blend(wet, dry, processed)
    }
}

/// Subtracts the Delta share of the unprocessed reference from one channel.
#[inline]
fn subtract_reference(values: &StripValues, processed: f32, reference: f32) -> f32 {
    if is_zero(values.delta) {
        processed
    } else {
        values.delta.mul_add(-reference, processed)
    }
}

/// Crossfades both channels to their average. It follows Bypass, so it also checks the unprocessed input in mono.
#[inline]
fn fold_to_mono(values: &StripValues, [left, right]: [f32; 2]) -> [f32; 2] {
    if is_zero(values.mono) {
        return [left, right];
    }
    let folded = left.midpoint(right);
    [blend(values.mono, left, folded), blend(values.mono, right, folded)]
}

/// Mixes the Listen selection of one output channel from the channel and the Mid and Side of the output.
#[inline]
fn listen(values: &StripValues, channel: f32, source: MidSide) -> f32 {
    if is_unity(values.stereo) {
        channel
    } else {
        values
            .side
            .mul_add(source.side, values.mid.mul_add(source.mid, values.stereo * channel))
    }
}

/// Attenuates the channel away from the pan direction,
/// and adds what the transferring law takes from it to the receiving channel.
#[inline]
fn pan(values: &StripValues, [left, right]: [f32; 2]) -> [f32; 2] {
    let amount = values.pan.abs();
    if values.pan > 0.0 {
        [left * (1.0 - amount), values.transfer.mul_add(amount * left, right)]
    } else if values.pan < 0.0 {
        [values.transfer.mul_add(amount * right, left), right * (1.0 - amount)]
    } else {
        [left, right]
    }
}
