//! Glides of every control, and the values that they give the processing for one sample.

use plugin_shared_dsp::{ControlRamp, order_crossovers, ramp_samples};

use crate::parameters::{
    BandParameters, CROSSOVER_COUNT, DEFAULT_CROSSOVERS, Listen, MAX_BANDS, MIN_BANDS, PanLaw, StripParameters,
    gain_from_decibels, pan_share, trim_gain,
};

/// Number of ways to play the bands: as the unsplit signal, or split into two, three, or four bands.
pub const TOPOLOGY_COUNT: usize = MAX_BANDS - MIN_BANDS + 2;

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
    /// Share of the removed Side that returns in Mid.
    pub recovery: T,
    /// Weight of the reference allpass paths against the direct signal, engaged with recovery.
    pub allpass: T,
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
    /// Share of the unprocessed reference that Delta subtracts.
    pub delta: T,
    /// Weight of the mono fold of the output.
    pub mono: T,
    /// Weight of the processed output against the unprocessed input.
    pub wet: T,
    /// Trims of each band, from the lowest.
    pub bands: [BandSet<T>; MAX_BANDS],
    /// Weight of each topology: the unsplit signal, and the split into two, three, and four bands.
    pub topologies: [T; TOPOLOGY_COUNT],
    /// Crossover frequencies in hertz, in order.
    pub crossovers: [T; CROSSOVER_COUNT],
}

/// One value of a kind for every trim of a band.
#[derive(Clone, Copy, Debug)]
pub struct BandSet<T> {
    /// Linear Mid gain on top of the global one.
    pub mid_gain: T,
    /// Linear Side gain on top of the global one.
    pub side_gain: T,
    /// Side scale that multiplies the global Width.
    pub width: T,
    /// Share of the band that the solos leave heard.
    pub level: T,
    /// Swap and the two polarity weights, Left then Right.
    pub channels: [T; 3],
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
        function(&mut self.recovery, &mut other.recovery);
        function(&mut self.allpass, &mut other.allpass);
        function(&mut self.pan, &mut other.pan);
        function(&mut self.transfer, &mut other.transfer);
        function(&mut self.output_gain, &mut other.output_gain);
        function(&mut self.stereo, &mut other.stereo);
        function(&mut self.mid, &mut other.mid);
        function(&mut self.side, &mut other.side);
        function(&mut self.delta, &mut other.delta);
        function(&mut self.mono, &mut other.mono);
        function(&mut self.wet, &mut other.wet);
        for (band, other) in self.bands.iter_mut().zip(&mut other.bands) {
            function(&mut band.mid_gain, &mut other.mid_gain);
            function(&mut band.side_gain, &mut other.side_gain);
            function(&mut band.width, &mut other.width);
            for (channel, target) in band.channels.iter_mut().zip(&mut other.channels) {
                function(channel, target);
            }
            function(&mut band.level, &mut other.level);
        }
        for (topology, other) in self.topologies.iter_mut().zip(&mut other.topologies) {
            function(topology, other);
        }
        for (crossover, other) in self.crossovers.iter_mut().zip(&mut other.crossovers) {
            function(crossover, other);
        }
    }
}

impl BandSet<f32> {
    /// Converts the trims of one band to the values that their glides end at.
    /// While any band in use is soloed, only the soloed bands are heard.
    fn from_parameters(band: &BandParameters, soloing: bool) -> Self {
        Self {
            mid_gain: trim_gain(band.mid_decibels),
            side_gain: trim_gain(band.side_decibels),
            width: band.width,
            channels: [band.swap, band.invert_left, band.invert_right].map(weight),
            level: weight(band.solo || !soloing),
        }
    }

    /// Returns whether the band plays its part of the signal unchanged.
    pub const fn is_neutral(&self) -> bool {
        let [swap, left, right] = self.channels;
        is_zero(swap)
            && is_zero(left)
            && is_zero(right)
            && is_unity(self.mid_gain)
            && is_unity(self.side_gain)
            && is_unity(self.width)
            && is_unity(self.level)
    }
}

impl StripValues {
    /// Converts parameters to the values that the glides end at.
    fn from_parameters(parameters: &StripParameters) -> Self {
        let soloing = parameters
            .bands
            .iter()
            .take(parameters.band_count)
            .any(|band| band.solo);
        let bands = parameters.bands.map(|band| BandSet::from_parameters(&band, soloing));
        let played = played_topology(&bands, parameters.band_count);
        let mut topologies = [0.0; TOPOLOGY_COUNT];
        for (index, topology) in topologies.iter_mut().enumerate() {
            *topology = weight(index == played);
        }
        Self {
            swap: weight(parameters.swap),
            left_polarity: polarity(parameters.invert_left),
            right_polarity: polarity(parameters.invert_right),
            mid_gain: trim_gain(parameters.mid_decibels),
            side_gain: trim_gain(parameters.side_decibels),
            width: parameters.width,
            recovery: parameters.recover_percent * 0.01,
            allpass: weight(parameters.recover_percent > 0.0),
            pan: pan_share(parameters.pan_percent),
            transfer: weight(parameters.pan_law == PanLaw::Transfer),
            output_gain: gain_from_decibels(parameters.output_decibels),
            stereo: weight(matches!(parameters.listen, Listen::Stereo | Listen::Delta)),
            mid: weight(parameters.listen == Listen::Mid),
            side: weight(parameters.listen == Listen::Side),
            delta: weight(parameters.delta || parameters.listen == Listen::Delta),
            mono: weight(parameters.mono),
            wet: weight(!parameters.bypass),
            bands,
            topologies,
            crossovers: order_crossovers(parameters.crossovers).unwrap_or(DEFAULT_CROSSOVERS),
        }
    }

    /// Returns whether these values leave the input unchanged,
    /// either because the strip is bypassed or because every stage is neutral.
    ///
    /// An engaged band split keeps a bypassed strip running,
    /// so its filters have a current history once Bypass is released,
    /// and the settled crossfade then returns the input exactly.
    const fn are_neutral(&self) -> bool {
        let [unsplit, ..] = self.topologies;
        is_unity(unsplit)
            && is_zero(self.mono)
            && (is_zero(self.wet)
                || (is_unity(self.wet)
                    && is_zero(self.swap)
                    && is_unity(self.left_polarity)
                    && is_unity(self.right_polarity)
                    && is_unity(self.mid_gain)
                    && is_unity(self.side_gain)
                    && is_unity(self.width)
                    && is_zero(self.recovery)
                    && is_zero(self.allpass)
                    && is_zero(self.pan)
                    && is_unity(self.output_gain)
                    && is_unity(self.stereo)
                    && is_zero(self.delta)))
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
                recovery: settled,
                allpass: settled,
                pan: settled,
                transfer: settled,
                output_gain: settled,
                stereo: settled,
                mid: settled,
                side: settled,
                delta: settled,
                mono: settled,
                wet: settled,
                bands: [BandSet {
                    mid_gain: settled,
                    side_gain: settled,
                    width: settled,
                    level: settled,
                    channels: [settled; 3],
                }; MAX_BANDS],
                topologies: [settled; TOPOLOGY_COUNT],
                crossovers: [settled; CROSSOVER_COUNT],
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

    /// Returns the ordered crossover frequencies that the glides end at, in hertz.
    pub fn crossover_targets(&self) -> [f32; CROSSOVER_COUNT] {
        self.ramps.crossovers.map(|ramp| ramp.final_target())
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

/// Returns the index of the topology that settled controls play.
///
/// Neutral bands would sum to the signal behind the phase shift of their crossovers,
/// so the unsplit signal plays instead, which keeps a neutral strip exact.
fn played_topology(bands: &[BandSet<f32>; MAX_BANDS], band_count: usize) -> usize {
    if bands.iter().take(band_count).all(BandSet::is_neutral) {
        0
    } else {
        band_count - 1
    }
}

/// Returns the weight of a switch, one while it is on.
const fn weight(enabled: bool) -> f32 {
    if enabled { 1.0 } else { 0.0 }
}

/// Returns the polarity factor of a channel.
const fn polarity(inverted: bool) -> f32 {
    if inverted { -1.0 } else { 1.0 }
}
