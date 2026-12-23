//! Minimum-phase band split with Linkwitz-Riley crossovers of fourth or eighth order.
//!
//! The filters are topology-preserving-transform state variable filters in double precision.
//! Their states stay meaningful while the coefficients glide, so a moving crossover neither swells nor clicks.
//! Every band below a crossover passes the allpass of that crossover,
//! so the bands of any split sum to one allpass cascade with a flat magnitude.
//! Nothing here allocates or locks, so designing and processing are safe on the audio thread.

use std::f64::consts::{PI, SQRT_2};

/// Highest crossover design frequency as a share of the sample rate, 95 percent of the Nyquist frequency.
///
/// Prewarping maps frequencies at or above the Nyquist frequency to a non-positive cutoff with unstable poles,
/// so a higher crossover is designed at this frequency, and a drawn response must follow it.
/// At 44.1 kHz it is above 20 kHz, the highest crossover, so it only acts at lower sample rates.
pub const MAX_DESIGN_FREQUENCY_RATIO: f64 = 0.475;

/// Most second-order sections of one Butterworth filter, two for the fourth order.
const MAX_BUTTERWORTH_SECTIONS: usize = 2;
/// Sections that only the lowpass or only the highpass of one crossover runs.
/// Both share the first section of the first Butterworth pass and run the rest of the two passes on their own.
const SEPARATE_SECTIONS: usize = MAX_BUTTERWORTH_SECTIONS * 2 - 1;
/// Damping of the single section of a second-order Butterworth filter.
const SECOND_ORDER_DAMPING: f64 = SQRT_2;
/// Dampings of the sections of a fourth-order Butterworth filter, 2 cos(pi / 8) and 2 cos(3 pi / 8),
/// from the lowest quality factor.
const FOURTH_ORDER_DAMPINGS: [f64; MAX_BUTTERWORTH_SECTIONS] = [1.847_759_065_022_573_5, 0.765_366_864_730_179_6];

/// Coefficients of a whole split, which every splitter of a plugin shares.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitCoefficients<const COUNT: usize> {
    /// Coefficients of each crossover, from the lowest.
    crossovers: [CrossoverCoefficients; COUNT],
}

/// One sample of every band of a split, one band more than its crossovers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitBands<const COUNT: usize> {
    /// Bands whose upper edge is a crossover, from the lowest.
    pub lower: [f64; COUNT],
    /// Band above the highest crossover.
    pub highest: f64,
}

/// Splits one signal into Linkwitz-Riley bands at `COUNT` crossovers.
///
/// Band `i` is the lowpass of crossover `i` applied to the highpass of crossover `i - 1`,
/// and it also passes the allpass of every crossover above `i`.
#[derive(Clone, Debug)]
pub struct LinkwitzRileySplitter<const COUNT: usize> {
    /// Filter states of the lowpass and highpass of each crossover.
    crossovers: [CrossoverStates; COUNT],
    /// Allpass states for each band and each crossover, of which only crossovers above the band are used.
    compensation: [[[StateVariableState; MAX_BUTTERWORTH_SECTIONS]; COUNT]; COUNT],
}

/// Butterworth sections of one crossover, which its lowpass, highpass, and allpass share.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CrossoverCoefficients {
    /// Sections from the lowest quality factor, of which the first `section_count` are used.
    sections: [StateVariableCoefficients; MAX_BUTTERWORTH_SECTIONS],
    /// Number of used sections, one for 24 dB per octave and two for 48 dB per octave.
    section_count: usize,
}

/// Coefficients of one state variable filter section.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct StateVariableCoefficients {
    /// Damping, the inverse of the quality factor.
    damping: f64,
    /// First integrator gain, `1 / (1 + g (g + damping))` for the prewarped cutoff `g`.
    gain1: f64,
    /// Second integrator gain, `g` times `gain1`.
    gain2: f64,
    /// Third integrator gain, `g` times `gain2`.
    gain3: f64,
}

/// The two integrator memories of one state variable filter section.
#[derive(Clone, Copy, Debug, Default)]
struct StateVariableState {
    /// First integrator memory.
    integrator1: f64,
    /// Second integrator memory.
    integrator2: f64,
}

/// Outputs of one state variable filter section for one sample.
#[derive(Clone, Copy)]
struct StateVariableOutputs {
    /// Lowpass output.
    lowpass: f64,
    /// Bandpass output.
    bandpass: f64,
    /// Highpass output.
    highpass: f64,
}

/// Filter states of the Linkwitz-Riley lowpass and highpass of one crossover.
#[derive(Clone, Copy, Debug, Default)]
struct CrossoverStates {
    /// State of the first section, whose outputs start both filters.
    shared: StateVariableState,
    /// States of the remaining lowpass sections.
    lowpass: [StateVariableState; SEPARATE_SECTIONS],
    /// States of the remaining highpass sections.
    highpass: [StateVariableState; SEPARATE_SECTIONS],
}

/// One sample below and above a crossover.
#[derive(Clone, Copy)]
struct CrossoverOutputs {
    /// Signal below the crossover.
    lowpass: f64,
    /// Signal above the crossover.
    highpass: f64,
}

/// Slope of the minimum-phase Linkwitz-Riley crossovers.
///
/// 24 dB per octave squares a second-order Butterworth filter, and 48 dB per octave a fourth-order one.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CrossoverSlope {
    /// Fourth order, 24 dB per octave.
    #[default]
    Decibels24,
    /// Eighth order, 48 dB per octave.
    Decibels48,
}

impl<const COUNT: usize> SplitCoefficients<COUNT> {
    /// Designs every crossover for ascending positive frequencies in hertz and a positive sample rate.
    ///
    /// A frequency above [`MAX_DESIGN_FREQUENCY_RATIO`] of the sample rate is designed at that frequency,
    /// so every crossover stays stable at low sample rates, and lower frequencies keep their exact design.
    /// It is cheap enough to run for every sample while a crossover glides.
    #[must_use]
    pub fn design(frequencies: [f32; COUNT], sample_rate: f32, slope: CrossoverSlope) -> Self {
        let sample_rate = f64::from(sample_rate);
        Self {
            crossovers: frequencies.map(|frequency| {
                let frequency = f64::from(frequency).min(MAX_DESIGN_FREQUENCY_RATIO * sample_rate);
                CrossoverCoefficients::design((PI * frequency / sample_rate).tan(), slope)
            }),
        }
    }

    /// Returns the split at only the lowest crossovers, which keeps their designs.
    ///
    /// A plugin with a selectable band count designs its crossovers once and shares them between its splits.
    #[must_use]
    pub fn lowest<const LOWEST: usize>(&self) -> SplitCoefficients<LOWEST> {
        const { assert!(LOWEST <= COUNT, "a split has no more crossovers than its source") };
        let mut crossovers = [CrossoverCoefficients::default(); LOWEST];
        for (destination, &source) in crossovers.iter_mut().zip(&self.crossovers) {
            *destination = source;
        }
        SplitCoefficients { crossovers }
    }
}

impl<const COUNT: usize> SplitBands<COUNT> {
    /// Returns every band from the lowest to the highest.
    pub fn iter(&self) -> impl Iterator<Item = f64> {
        self.lower.into_iter().chain([self.highest])
    }
}

impl<const COUNT: usize> LinkwitzRileySplitter<COUNT> {
    /// Starts without signal history.
    #[must_use]
    pub fn new() -> Self {
        Self {
            crossovers: [CrossoverStates::default(); COUNT],
            compensation: [[[StateVariableState::default(); MAX_BUTTERWORTH_SECTIONS]; COUNT]; COUNT],
        }
    }

    /// Splits one sample into bands that sum to the allpass cascade of every crossover.
    ///
    /// The coefficients may change on every sample. A change of the slope needs a reset,
    /// because the filters of the two slopes have different states.
    #[must_use]
    #[inline]
    pub fn process(&mut self, input: f64, coefficients: &SplitCoefficients<COUNT>) -> SplitBands<COUNT> {
        let mut lower = [0.0; COUNT];
        let mut highest = input;
        for ((band, crossover), states) in lower.iter_mut().zip(&coefficients.crossovers).zip(&mut self.crossovers) {
            let outputs = crossover.split(highest, states);
            *band = outputs.lowpass;
            highest = outputs.highpass;
        }
        for (index, (band, states)) in lower.iter_mut().zip(&mut self.compensation).enumerate() {
            for (crossover, states) in coefficients.crossovers.iter().zip(states).skip(index + 1) {
                *band = crossover.allpass(*band, states);
            }
        }
        SplitBands { lower, highest }
    }

    /// Returns whether every filter state is finite.
    ///
    /// A non-finite input sample stays in the recursive states forever,
    /// so the owner checks this once per block and resets the splitter when it fails.
    #[must_use]
    pub fn has_finite_state(&self) -> bool {
        self.crossovers.iter().all(CrossoverStates::is_finite)
            && self
                .compensation
                .iter()
                .flatten()
                .flatten()
                .all(StateVariableState::is_finite)
    }

    /// Clears every filter state, so the next sample starts without history.
    pub fn reset(&mut self) {
        *self = Self::new();
    }
}

impl<const COUNT: usize> Default for LinkwitzRileySplitter<COUNT> {
    fn default() -> Self {
        Self::new()
    }
}

impl CrossoverCoefficients {
    /// Designs the Butterworth sections of one slope for a prewarped cutoff.
    fn design(prewarped_cutoff: f64, slope: CrossoverSlope) -> Self {
        match slope {
            CrossoverSlope::Decibels24 => Self {
                sections: [
                    StateVariableCoefficients::design(prewarped_cutoff, SECOND_ORDER_DAMPING),
                    StateVariableCoefficients::default(),
                ],
                section_count: 1,
            },
            CrossoverSlope::Decibels48 => Self {
                sections: FOURTH_ORDER_DAMPINGS
                    .map(|damping| StateVariableCoefficients::design(prewarped_cutoff, damping)),
                section_count: MAX_BUTTERWORTH_SECTIONS,
            },
        }
    }

    /// Returns the used sections, from the lowest quality factor.
    fn sections(&self) -> impl Iterator<Item = &StateVariableCoefficients> {
        self.sections.iter().take(self.section_count)
    }

    /// Applies the Butterworth lowpass and highpass twice each, which gives a Linkwitz-Riley pair.
    #[inline]
    fn split(&self, input: f64, states: &mut CrossoverStates) -> CrossoverOutputs {
        let [first, ..] = &self.sections;
        let StateVariableOutputs {
            mut lowpass,
            mut highpass,
            ..
        } = first.process(input, &mut states.shared);
        let remaining = self.sections().skip(1).chain(self.sections());
        for ((section, lowpass_state), highpass_state) in remaining.zip(&mut states.lowpass).zip(&mut states.highpass) {
            lowpass = section.process(lowpass, lowpass_state).lowpass;
            highpass = section.process(highpass, highpass_state).highpass;
        }
        CrossoverOutputs { lowpass, highpass }
    }

    /// Applies the allpass that the lowpass and highpass of this crossover sum to.
    /// Each Butterworth section with its bandpass subtracted twice mirrors its denominator over its own.
    #[inline]
    fn allpass(&self, input: f64, states: &mut [StateVariableState; MAX_BUTTERWORTH_SECTIONS]) -> f64 {
        self.sections().zip(states).fold(input, |signal, (section, state)| {
            let bandpass = section.process(signal, state).bandpass;
            (2.0 * section.damping).mul_add(-bandpass, signal)
        })
    }
}

impl Default for CrossoverCoefficients {
    /// Returns sections without gain, as placeholders before a design replaces them.
    fn default() -> Self {
        Self {
            sections: [StateVariableCoefficients::default(); MAX_BUTTERWORTH_SECTIONS],
            section_count: 1,
        }
    }
}

impl StateVariableCoefficients {
    /// Designs one section with a prewarped cutoff,
    /// which matches the bilinear transform of the analog section at every frequency
    /// and puts the cutoff exactly at the requested frequency.
    fn design(prewarped_cutoff: f64, damping: f64) -> Self {
        let gain1 = 1.0 / prewarped_cutoff.mul_add(prewarped_cutoff + damping, 1.0);
        let gain2 = prewarped_cutoff * gain1;
        Self {
            damping,
            gain1,
            gain2,
            gain3: prewarped_cutoff * gain2,
        }
    }

    /// Filters one sample. The trapezoidal integrators keep the section stable while the coefficients change.
    #[inline]
    fn process(&self, input: f64, state: &mut StateVariableState) -> StateVariableOutputs {
        let difference = input - state.integrator2;
        let bandpass = self.gain1.mul_add(state.integrator1, self.gain2 * difference);
        let lowpass = self
            .gain3
            .mul_add(difference, self.gain2.mul_add(state.integrator1, state.integrator2));
        state.integrator1 = 2.0_f64.mul_add(bandpass, -state.integrator1);
        state.integrator2 = 2.0_f64.mul_add(lowpass, -state.integrator2);
        StateVariableOutputs {
            lowpass,
            bandpass,
            highpass: self.damping.mul_add(-bandpass, input) - lowpass,
        }
    }
}

impl StateVariableState {
    /// Returns whether both integrator memories are finite.
    const fn is_finite(&self) -> bool {
        self.integrator1.is_finite() && self.integrator2.is_finite()
    }
}

impl CrossoverStates {
    /// Returns whether every section state is finite.
    fn is_finite(&self) -> bool {
        self.shared.is_finite()
            && self
                .lowpass
                .iter()
                .chain(&self.highpass)
                .all(StateVariableState::is_finite)
    }
}
