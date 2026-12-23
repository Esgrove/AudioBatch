//! Faded change of the phase mode and the crossover slope.
//!
//! The paths of the two phase modes are not time-aligned, and the two slopes do not share filter states.
//! So the output fades out, the plugin switches its path while it is silent, and the input of the new path fades in.
//! Every method runs on the processing thread, or while processing is stopped, and none allocates or locks.

use crate::linkwitz_riley::CrossoverSlope;

/// Time the output fades out, and the input of the newly selected path fades in, in seconds.
const FADE_SECONDS: f64 = 0.01;

/// A phase mode together with the slope of its minimum-phase crossovers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PhaseSelection {
    /// How the bands are split.
    pub mode: PhaseMode,
    /// Slope of the crossovers, which only the minimum-phase mode uses.
    pub slope: CrossoverSlope,
}

/// Tracks the requested and active selection, and fades a change between them.
///
/// The caller processes each block in the segments that [`Self::begin_segment`] returns,
/// fades the input and output of each segment, and switches its path when [`Self::advance`] asks it to.
/// A slope change starts no fade in linear-phase mode, and takes effect at the next switch or settle.
#[derive(Clone, Debug)]
pub struct PhaseSwitch {
    /// Selection that the output comes from.
    active: PhaseSelection,
    /// Selection last requested, which the output switches to after its fade.
    requested: PhaseSelection,
    /// Stage of the current change.
    stage: PhaseSwitchStage,
    /// Samples of the current fade that are already applied.
    fade_position: usize,
    /// Length of each half of a switch, in samples.
    fade_samples: usize,
}

/// How a plugin splits its bands.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PhaseMode {
    /// Long FIR filters that delay every frequency equally, with latency.
    #[default]
    Linear,
    /// Linkwitz-Riley crossovers with zero latency and a phase shift that depends on the frequency.
    Minimum,
}

/// Stage of a change of the selection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PhaseSwitchStage {
    /// The output comes from the active selection at full level.
    #[default]
    Steady,
    /// The output of the active selection fades out.
    FadingOut,
    /// The input of the newly active selection fades in.
    FadingIn,
}

/// Direction of a fade.
#[derive(Clone, Copy)]
enum FadeDirection {
    /// From silence to the full level.
    In,
    /// From the full level to silence.
    Out,
}

impl PhaseSwitch {
    /// Starts steady with a selection, for a positive sample rate in hertz.
    #[must_use]
    pub fn new(sample_rate: f32, selection: PhaseSelection) -> Self {
        Self {
            active: selection,
            requested: selection,
            stage: PhaseSwitchStage::Steady,
            fade_position: 0,
            fade_samples: ((f64::from(sample_rate) * FADE_SECONDS).round() as usize).max(1),
        }
    }

    /// Returns the selection that the output comes from.
    #[must_use]
    pub const fn active(&self) -> PhaseSelection {
        self.active
    }

    /// Returns the selection last requested, which the output reaches once a pending switch completes.
    #[must_use]
    pub const fn requested(&self) -> PhaseSelection {
        self.requested
    }

    /// Returns the stage of the current change.
    #[must_use]
    pub const fn stage(&self) -> PhaseSwitchStage {
        self.stage
    }

    /// Requests a selection, which the next segment starts to fade to.
    /// A request during a fade-out replaces its destination,
    /// and one during a fade-in starts another fade-out after it.
    pub const fn request(&mut self, selection: PhaseSelection) {
        self.requested = selection;
    }

    /// Completes a pending change at once and ends any fade, such as when the host resets the processing.
    pub const fn settle(&mut self) {
        self.active = self.requested;
        self.stage = PhaseSwitchStage::Steady;
        self.fade_position = 0;
    }

    /// Starts the fade-out of a pending change
    /// and returns how many of the remaining samples of a block the current stage covers,
    /// which is all of them while steady, and at most the rest of the current fade otherwise.
    #[must_use]
    pub fn begin_segment(&mut self, remaining: usize) -> usize {
        if self.stage == PhaseSwitchStage::Steady {
            if !self.change_requested() {
                return remaining;
            }
            self.stage = PhaseSwitchStage::FadingOut;
            self.fade_position = 0;
        }
        remaining.min(self.fade_samples - self.fade_position)
    }

    /// Fades in the input of a segment while the newly selected path starts, so it starts from silence.
    pub fn fade_input<const CHANNELS: usize>(&self, segment: &mut [[f32; CHANNELS]]) {
        if self.stage == PhaseSwitchStage::FadingIn {
            self.apply_fade(segment, FadeDirection::In);
        }
    }

    /// Fades out the output of a segment while a change is pending.
    pub fn fade_output<const CHANNELS: usize>(&self, segment: &mut [[f32; CHANNELS]]) {
        if self.stage == PhaseSwitchStage::FadingOut {
            self.apply_fade(segment, FadeDirection::Out);
        }
    }

    /// Advances the current fade by the samples of the segment just processed.
    ///
    /// Returns true when a finished fade-out made the requested selection active,
    /// so the caller switches its path while the output is silent, before the fade-in starts.
    #[must_use]
    pub const fn advance(&mut self, length: usize) -> bool {
        if matches!(self.stage, PhaseSwitchStage::Steady) {
            return false;
        }
        self.fade_position += length;
        if self.fade_position < self.fade_samples {
            return false;
        }
        self.fade_position = 0;
        if matches!(self.stage, PhaseSwitchStage::FadingIn) {
            self.stage = PhaseSwitchStage::Steady;
            return false;
        }
        self.active = self.requested;
        self.stage = PhaseSwitchStage::FadingIn;
        true
    }

    /// Returns whether the requested selection sounds different from the active one.
    fn change_requested(&self) -> bool {
        self.requested.mode != self.active.mode
            || (self.active.mode == PhaseMode::Minimum && self.requested.slope != self.active.slope)
    }

    /// Scales a segment by a linear fade that continues after the samples already applied.
    fn apply_fade<const CHANNELS: usize>(&self, segment: &mut [[f32; CHANNELS]], direction: FadeDirection) {
        let step = 1.0 / self.fade_samples as f32;
        for (frame, position) in segment.iter_mut().zip(self.fade_position + 1..) {
            let progress = position as f32 * step;
            let gain = match direction {
                FadeDirection::In => progress,
                FadeDirection::Out => 1.0 - progress,
            };
            for sample in frame {
                *sample *= gain;
            }
        }
    }
}
