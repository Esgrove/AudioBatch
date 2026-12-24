//! Band and output controls of the imager, with the ramps that glide them.

use plugin_shared_dsp::{ControlRamp, PARTITION_SIZE};

/// Highest linear Mid, Side, and output gain.
const MAX_GAIN: f32 = 16.0;
/// Highest Width of a band and of the full band.
const MAX_WIDTH: f32 = 2.0;

/// Validated finite plain-unit controls for one band, independent of global output gain and Width.
#[derive(Clone, Copy, Debug)]
pub struct BandControls {
    /// Linear Mid gain after channel routing.
    mid_gain: f32,
    /// Linear Side gain before Width and Recover.
    side_gain: f32,
    /// Side scale, with unity preserving the source width.
    width: f32,
    /// Multiplier for removed Side returned to Mid in quadrature.
    recover: f32,
    /// Signed channel transfer, positive toward the right.
    pan: f32,
    /// Whether the band remains audible when any band is soloed.
    solo: bool,
    /// Swap, Invert Left and Invert Right, in that order.
    channels: [bool; 3],
}

/// Frame offsets, counted from the start of the current host block, at which new control targets begin to ramp.
/// An offset beyond the partition being filled carries into later partitions.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ControlOffsets {
    /// Mid, Side, Width, Recover, and Pan of each band.
    pub bands: [[u32; 5]; 4],
    /// Solo-derived audibility of every band.
    pub solo: u32,
    /// Swap, Invert Left and Invert Right, in that order.
    pub channels: [[u32; 3]; 4],
    /// Output gain.
    pub gain: u32,
    /// Output Width.
    pub width: u32,
    /// Delta blend.
    pub delta: u32,
    /// Final mono fold, which `Imager` applies after the bands.
    pub mono: u32,
    /// Full-band Mid gain.
    pub full_band_mid: u32,
    /// Full-band Side scale, the product of the full-band Side gain and Width.
    pub full_band_side: u32,
}

/// Every ramp of the mixing stage, which advances once per mixed sample.
#[derive(Clone, Copy)]
pub struct MixRamps {
    /// Control ramps of each band.
    pub bands: [BandRamps; 4],
    /// Linear Mid gain of the band sum, before output gain and Delta.
    pub full_band_mid: ControlRamp,
    /// Linear Side scale of the band sum, the full-band Side gain times the full-band Width.
    pub full_band_side: ControlRamp,
    /// Linear output gain, after the full-band stage.
    pub output_gain: ControlRamp,
    /// Output Side multiplier, after the full-band stage.
    pub output_width: ControlRamp,
    /// Delta amount, from the heard output at zero to the processed-minus-dry difference at one.
    pub delta: ControlRamp,
}

/// All finite linear ramps for one band, including the audible factor derived from the complete Solo set.
#[derive(Clone, Copy)]
pub struct BandRamps {
    /// Linear source Mid gain.
    pub mid: ControlRamp,
    /// Linear source Side gain, shared by the ordinary and the recovered Side.
    pub side: ControlRamp,
    /// Side multiplier, applied after the source gain.
    pub width: ControlRamp,
    /// Amount of the removed Side to recover into Mid.
    pub recover: ControlRamp,
    /// Pan from minus one at the left to one at the right.
    pub pan: ControlRamp,
    /// How much of the band is heard, one unless the Solo of another band mutes it.
    pub audible: ControlRamp,
    /// Swap, Invert Left and Invert Right, in that order.
    pub channels: [ControlRamp; 3],
}

/// Values of every mixing control at one sample.
#[derive(Clone, Copy)]
pub struct MixLevels {
    /// Control values of each band.
    pub bands: [BandLevels; 4],
    /// Linear full-band Mid gain.
    pub full_band_mid: f32,
    /// Linear full-band Side scale.
    pub full_band_side: f32,
    /// Linear output gain.
    pub output_gain: f32,
    /// Output Side multiplier.
    pub output_width: f32,
    /// Delta amount.
    pub delta: f32,
}

/// Control values of one band at one sample.
#[derive(Clone, Copy)]
pub struct BandLevels {
    /// Linear source Mid gain.
    pub mid: f32,
    /// Linear source Side gain.
    pub side: f32,
    /// Side multiplier.
    pub width: f32,
    /// Amount of the removed Side to recover into Mid.
    pub recover: f32,
    /// Pan from minus one at the left to one at the right.
    pub pan: f32,
    /// How much of the band is heard.
    pub audible: f32,
    /// Swap, Invert Left and Invert Right, in that order.
    pub channels: [f32; 3],
}

impl BandControls {
    /// Sets the channel operations applied before the band gains.
    #[must_use]
    pub const fn with_channels(mut self, swap: bool, invert_left: bool, invert_right: bool) -> Self {
        self.channels = [swap, invert_left, invert_right];
        self
    }

    /// Validates source gains in [0, 16], Width and Recover in [0, 2], and Pan in [-1, 1].
    #[must_use]
    pub fn new(mid_gain: f32, side_gain: f32, width: f32, recover: f32, pan: f32, solo: bool) -> Option<Self> {
        let values = [mid_gain, side_gain, width, recover, pan];
        (values.into_iter().all(f32::is_finite)
            && (0.0..=16.0).contains(&mid_gain)
            && (0.0..=16.0).contains(&side_gain)
            && (0.0..=2.0).contains(&width)
            && (0.0..=2.0).contains(&recover)
            && (-1.0..=1.0).contains(&pan))
        .then_some(Self {
            mid_gain,
            side_gain,
            width,
            recover,
            pan,
            solo,
            channels: [false; 3],
        })
    }

    /// Returns the linear source Mid trim, before recovery adds its separate contribution.
    #[must_use]
    pub const fn mid_gain(self) -> f32 {
        self.mid_gain
    }

    /// Returns the linear source Side trim, shared by ordinary Side and recovery.
    #[must_use]
    pub const fn side_gain(self) -> f32 {
        self.side_gain
    }

    /// Returns independent stereo Width, applied after the source Side trim.
    #[must_use]
    pub const fn width(self) -> f32 {
        self.width
    }

    /// Returns the removed Side amplitude multiplier recovered into Mid below unity Width, up to two.
    #[must_use]
    pub const fn recover(self) -> f32 {
        self.recover
    }

    /// Returns signal-transfer Pan, negative for left and positive for right.
    #[must_use]
    pub const fn pan(self) -> f32 {
        self.pan
    }

    /// Returns whether this band requests Solo. No Solo or all Solo leaves every band audible.
    #[must_use]
    pub const fn solo(self) -> bool {
        self.solo
    }
}

impl Default for BandControls {
    fn default() -> Self {
        Self {
            mid_gain: 1.0,
            side_gain: 1.0,
            width: 1.0,
            recover: 0.0,
            pan: 0.0,
            solo: false,
            channels: [false; 3],
        }
    }
}

impl ControlOffsets {
    /// Returns the offsets counted from an earlier sample, `position` samples before the start of the host block.
    pub(crate) fn after(&self, position: u32) -> Self {
        Self {
            bands: self.bands.map(|band| band.map(|offset| position + offset)),
            channels: self.channels.map(|band| band.map(|offset| position + offset)),
            solo: position + self.solo,
            gain: position + self.gain,
            width: position + self.width,
            delta: position + self.delta,
            mono: position + self.mono,
            full_band_mid: position + self.full_band_mid,
            full_band_side: position + self.full_band_side,
        }
    }
}

impl MixRamps {
    /// Starts with every control neutral and settled.
    pub const fn new() -> Self {
        Self {
            bands: [BandRamps::new(); 4],
            full_band_mid: ControlRamp::new(1.0),
            full_band_side: ControlRamp::new(1.0),
            output_gain: ControlRamp::new(1.0),
            output_width: ControlRamp::new(1.0),
            delta: ControlRamp::new(0.0),
        }
    }

    /// Sets the targets of every band, which begin to ramp at their offsets.
    /// Unchanged targets keep their ramps running.
    pub fn set_bands(&mut self, controls: [BandControls; 4], samples: u32, offsets: &ControlOffsets) {
        let any_solo = controls.iter().any(|control| control.solo);
        for (((ramps, control), band), channels) in self
            .bands
            .iter_mut()
            .zip(controls)
            .zip(offsets.bands)
            .zip(offsets.channels)
        {
            for ((ramp, enabled), offset) in ramps.channels.iter_mut().zip(control.channels).zip(channels) {
                ramp.set_target_after(f32::from(enabled), samples, offset);
            }
            let [mid, side, width, recover, pan] = band;
            ramps.mid.set_target_after(control.mid_gain, samples, mid);
            ramps.side.set_target_after(control.side_gain, samples, side);
            ramps.width.set_target_after(control.width, samples, width);
            ramps.recover.set_target_after(control.recover, samples, recover);
            ramps.pan.set_target_after(control.pan, samples, pan);
            ramps
                .audible
                .set_target_after(f32::from(!any_solo || control.solo), samples, offsets.solo);
        }
    }

    /// Sets the targets of the output gain, the output Width, and Delta, which begin to ramp at their offsets.
    /// Returns false for a non-finite or out-of-range gain or Width, retaining every previous target.
    pub fn set_output(&mut self, gain: f32, width: f32, delta: bool, samples: u32, offsets: &ControlOffsets) -> bool {
        // The ranges contain no non-finite value.
        if !(0.0..=MAX_GAIN).contains(&gain) || !(0.0..=MAX_WIDTH).contains(&width) {
            return false;
        }
        self.output_gain.set_target_after(gain, samples, offsets.gain);
        self.output_width.set_target_after(width, samples, offsets.width);
        self.delta.set_target_after(f32::from(delta), samples, offsets.delta);
        true
    }

    /// Sets the targets of the full-band Mid gain and of the product of its Side gain and Width,
    /// which begin to ramp at their offsets.
    /// Returns false for non-finite or out-of-range values, retaining every previous target.
    pub fn set_full_band(
        &mut self,
        mid_gain: f32,
        side_gain: f32,
        width: f32,
        samples: u32,
        offsets: &ControlOffsets,
    ) -> bool {
        if ![mid_gain, side_gain].iter().all(|gain| (0.0..=MAX_GAIN).contains(gain))
            || !(0.0..=MAX_WIDTH).contains(&width)
        {
            return false;
        }
        self.full_band_mid
            .set_target_after(mid_gain, samples, offsets.full_band_mid);
        self.full_band_side
            .set_target_after(side_gain * width, samples, offsets.full_band_side);
        true
    }

    /// Ends every ramp at its target.
    pub fn settle(&mut self) {
        for ramp in self.iter_mut() {
            ramp.settle();
        }
    }

    /// Advances every ramp by one sample and returns the values of that sample.
    #[inline]
    pub fn advance(&mut self) -> MixLevels {
        MixLevels {
            bands: self.bands.each_mut().map(BandRamps::advance),
            full_band_mid: self.full_band_mid.advance(),
            full_band_side: self.full_band_side.advance(),
            output_gain: self.output_gain.advance(),
            output_width: self.output_width.advance(),
            delta: self.delta.advance(),
        }
    }

    /// Reports whether advancing keeps every control value unchanged,
    /// so one set of levels holds for any number of samples and the ramps need no advance.
    #[inline]
    pub fn steady(&self) -> bool {
        self.bands.iter().all(BandRamps::steady)
            && [
                self.full_band_mid,
                self.full_band_side,
                self.output_gain,
                self.output_width,
                self.delta,
            ]
            .iter()
            .all(ControlRamp::is_steady)
    }

    /// Advances every ramp by one partition whose output needs no control values.
    /// Settled ramps stay unchanged. A retarget that waits for a later partition counts down its delay.
    pub fn advance_partition(&mut self) {
        for ramp in self.iter_mut() {
            for _ in 0..PARTITION_SIZE {
                ramp.advance();
            }
        }
    }

    /// Tests whether every band stays neutral through the next partition.
    #[inline]
    pub fn bands_neutral(&self, stereo: bool) -> bool {
        self.bands.iter().all(|ramps| ramps.neutral(stereo))
    }

    /// Tests whether every band stays fully audible through the next partition.
    #[inline]
    pub fn unsoloed(&self) -> bool {
        self.bands.iter().all(|ramps| ramps.audible.settled_at(1.0))
    }

    /// Tests whether every pan stays at the centre through the next partition.
    #[inline]
    pub fn centered(&self) -> bool {
        self.bands.iter().all(|ramps| ramps.pan.settled_at(0.0))
    }

    /// Tests whether recovered Side can contribute at any sample of the next partition.
    #[inline]
    pub fn recovering(&self) -> bool {
        self.bands.iter().any(BandRamps::recovering)
    }

    /// A recovering band can mix Mid into Side unless its polarities stay equal for the whole partition.
    /// Check both ramps, since their endpoints alone miss delayed events and glides back to zero.
    pub fn needs_quadrature_mid(&self) -> bool {
        self.bands.iter().any(|band| {
            let [_, left, right] = &band.channels;
            let equal =
                (left.settled_at(0.0) && right.settled_at(0.0)) || (left.settled_at(1.0) && right.settled_at(1.0));
            !equal && band.recovering()
        })
    }

    /// Tests whether any band recovers Side or is about to, independently of its Width.
    /// The minimum-phase split keeps the phase relation for recovery that long,
    /// so moving Width across unity does not change the phase.
    #[inline]
    pub fn recovery_engaged(&self) -> bool {
        self.bands.iter().any(|ramps| ramps.recover.highest() > 0.0)
    }

    /// Tests whether the full-band stage stays at unity through the next partition, ignoring its Side for mono input.
    #[inline]
    pub const fn full_band_neutral(&self, stereo: bool) -> bool {
        self.full_band_mid.settled_at(1.0) && (!stereo || self.full_band_side.settled_at(1.0))
    }

    /// Tests whether every stage after the bands stays neutral through the next partition,
    /// with Delta settled fully off or fully on.
    #[inline]
    pub const fn output_neutral(&self, stereo: bool) -> bool {
        self.full_band_neutral(stereo)
            && self.output_gain.settled_at(1.0)
            && (!stereo || self.output_width.settled_at(1.0))
            && (self.delta.settled_at(0.0) || self.delta.settled_at(1.0))
    }

    /// Returns every ramp, including the currently ineffective stereo controls,
    /// so cold starts apply saved targets to pre-ringing.
    fn iter_mut(&mut self) -> impl Iterator<Item = &mut ControlRamp> {
        let Self {
            bands,
            full_band_mid,
            full_band_side,
            output_gain,
            output_width,
            delta,
        } = self;
        bands.iter_mut().flat_map(BandRamps::iter_mut).chain([
            full_band_mid,
            full_band_side,
            output_gain,
            output_width,
            delta,
        ])
    }
}

impl BandRamps {
    /// Starts with neutral controls and the band audible.
    const fn new() -> Self {
        Self {
            mid: ControlRamp::new(1.0),
            side: ControlRamp::new(1.0),
            width: ControlRamp::new(1.0),
            recover: ControlRamp::new(0.0),
            pan: ControlRamp::new(0.0),
            channels: [ControlRamp::new(0.0); 3],
            audible: ControlRamp::new(1.0),
        }
    }

    /// Returns every ramp of the band.
    fn iter_mut(&mut self) -> impl Iterator<Item = &mut ControlRamp> {
        let Self {
            mid,
            side,
            width,
            recover,
            pan,
            audible,
            channels,
        } = self;
        [mid, side, width, recover, pan, audible].into_iter().chain(channels)
    }

    /// Advances every ramp by one sample and returns the values of that sample.
    #[inline]
    fn advance(&mut self) -> BandLevels {
        BandLevels {
            mid: self.mid.advance(),
            side: self.side.advance(),
            width: self.width.advance(),
            recover: self.recover.advance(),
            pan: self.pan.advance(),
            channels: self.channels.each_mut().map(ControlRamp::advance),
            audible: self.audible.advance(),
        }
    }

    /// Reports whether advancing keeps every control value of the band unchanged.
    #[inline]
    fn steady(&self) -> bool {
        [self.mid, self.side, self.width, self.recover, self.pan, self.audible]
            .iter()
            .chain(&self.channels)
            .all(ControlRamp::is_steady)
    }

    /// Tests the exact-neutral shortcut, ignoring controls with no contribution in mono.
    #[inline]
    fn neutral(&self, stereo: bool) -> bool {
        self.mid.settled_at(1.0)
            && self.audible.settled_at(1.0)
            && (!stereo
                || (self.channels.iter().all(|ramp| ramp.settled_at(0.0))
                    && self.side.settled_at(1.0)
                    && self.width.settled_at(1.0)
                    && self.pan.settled_at(0.0)))
    }

    /// Tests whether recovered Side can contribute at any sample of the next partition.
    /// Includes current and target ramps, keeping activation and deactivation histories continuous.
    /// A band whose Side trim or audibility stays at zero multiplies its recovered Side by zero, so it needs none.
    fn recovering(&self) -> bool {
        self.width.lowest() < 1.0
            && self.recover.highest() > 0.0
            && self.side.highest() > 0.0
            && self.audible.highest() > 0.0
    }
}

impl MixLevels {
    /// Within a partition with a waiting switch, frames before its offset still need the exact dry copy.
    #[inline]
    pub fn bands_neutral(&self, stereo: bool) -> bool {
        self.bands.iter().all(|band| {
            band.mid.to_bits() == 1.0_f32.to_bits()
                && band.audible.to_bits() == 1.0_f32.to_bits()
                && (!stereo
                    || (band.side.to_bits() == 1.0_f32.to_bits()
                        && band.width.to_bits() == 1.0_f32.to_bits()
                        && band.pan == 0.0
                        && band.channels.iter().all(|&weight| weight == 0.0)))
        })
    }
}

#[cfg(test)]
mod test_recovering {
    use super::BandRamps;

    /// Returns ramps whose Width and Recover call for the quadrature outputs.
    fn recovering_ramps() -> BandRamps {
        let mut ramps = BandRamps::new();
        ramps.width.set_target(0.5, 0);
        ramps.recover.set_target(1.0, 0);
        ramps
    }

    #[test]
    fn needs_removed_side_and_recovery() {
        assert!(recovering_ramps().recovering());
        assert!(!BandRamps::new().recovering());
        let mut unity_width = recovering_ramps();
        unity_width.width.set_target(1.0, 0);
        assert!(!unity_width.recovering());
        let mut no_recovery = recovering_ramps();
        no_recovery.recover.set_target(0.0, 0);
        assert!(!no_recovery.recovering());
    }

    #[test]
    fn a_silent_side_or_band_needs_no_recovery() {
        let mut side_off = recovering_ramps();
        side_off.side.set_target(0.0, 0);
        assert!(!side_off.recovering());
        let mut muted = recovering_ramps();
        muted.audible.set_target(0.0, 0);
        assert!(!muted.recovering());
    }

    #[test]
    fn a_ramp_from_or_to_silence_keeps_recovering() {
        let mut fading_out = recovering_ramps();
        fading_out.side.set_target(0.0, 960);
        assert!(fading_out.recovering());
        let mut fading_in = recovering_ramps();
        fading_in.side.set_target(0.0, 0);
        fading_in.side.set_target_after(1.0, 960, 100);
        assert!(fading_in.recovering());
    }
}
