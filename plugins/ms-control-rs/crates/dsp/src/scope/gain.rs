//! The automatic and fixed gains of the sample displays.

use std::f64::consts::SQRT_2;

use serde::{Deserialize, Serialize};

use super::projection::ScopePoint;
use super::{SCOPE_PLOT_RADIUS, exponential_weight};
use crate::parameters::gain_from_decibels;

/// Time constant of a rising level in seconds.
const ATTACK_SECONDS: f64 = 0.01;
/// Time constant of a falling level in seconds.
const RELEASE_SECONDS: f64 = 1.5;
/// Distance from the origin that the automatic gain brings the level to, 90% of the plot radius.
const TARGET_LEVEL: f64 = 0.9 * SCOPE_PLOT_RADIUS as f64;
/// Level at and below which the automatic gain holds its value, 60 dB below the plot radius.
const HOLD_LEVEL: f64 = 0.001 * SCOPE_PLOT_RADIUS as f64;
/// Largest automatic gain, 30 dB.
const MAX_AUTOMATIC_GAIN: f64 = 31.622_776_601_683_793;

/// Follows the level of the projected samples and derives the automatic gain from it.
///
/// The state advances once per point, so the gain does not depend on how the signal is split into blocks,
/// and its time constants hold at every sample rate.
/// It also follows the signal while a fixed gain is shown, so a change to the automatic one needs no warm-up.
#[derive(Clone, Debug)]
pub struct ScopeGain {
    /// Weight of one new sample while an envelope rises.
    attack_weight: f64,
    /// Weight of one new sample while an envelope falls.
    release_weight: f64,
    /// Mean square of the distance over the attack time, which the RMS envelope follows.
    mean_square: f64,
    /// Envelope of the distance from the origin.
    peak_envelope: f64,
    /// Envelope of the RMS distance from the origin.
    rms_envelope: f64,
    /// Linear automatic gain, which stays at its last value while the level is too low to measure.
    automatic_gain: f32,
}

/// The gain of the sample displays, which either follows the signal level or is fixed.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ScopeGainChoice {
    /// Brings the signal level to 90% of the plot radius.
    #[default]
    Automatic,
    /// A fixed gain of 0 dB.
    Decibels0,
    /// A fixed gain of 6 dB.
    Decibels6,
    /// A fixed gain of 12 dB.
    Decibels12,
    /// A fixed gain of 18 dB.
    Decibels18,
    /// A fixed gain of 24 dB.
    Decibels24,
}

impl ScopeGain {
    /// Starts at 0 dB without a signal, at a positive sample rate in hertz.
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        Self {
            attack_weight: exponential_weight(sample_rate, ATTACK_SECONDS),
            release_weight: exponential_weight(sample_rate, RELEASE_SECONDS),
            mean_square: 0.0,
            peak_envelope: 0.0,
            rms_envelope: 0.0,
            automatic_gain: 1.0,
        }
    }

    /// Returns the linear gain of a choice.
    #[must_use]
    pub fn gain(&self, choice: ScopeGainChoice) -> f32 {
        choice.decibels().map_or(self.automatic_gain, gain_from_decibels)
    }

    /// Advances the envelopes by one point and updates the automatic gain. A point that is not finite changes nothing.
    ///
    /// The level is half the sum of the peak envelope and the square root of two times the RMS envelope,
    /// which is the peak of a steady sine.
    /// The square is averaged over the attack time before the RMS envelope follows its root,
    /// because a fast attack and a slow release on the square itself would settle near the peak instead of the mean.
    pub fn follow(&mut self, point: ScopePoint) {
        let [x, y] = [point.x, point.y].map(f64::from);
        let square = x.mul_add(x, y * y);
        if !square.is_finite() {
            return;
        }
        let distance = square.sqrt();
        let peak_weight = if distance > self.peak_envelope {
            self.attack_weight
        } else {
            self.release_weight
        };
        self.peak_envelope = peak_weight.mul_add(distance - self.peak_envelope, self.peak_envelope);
        self.mean_square = self
            .attack_weight
            .mul_add(square - self.mean_square, self.mean_square)
            .max(0.0);
        // The mean square already rises with the attack time.
        let rms = self.mean_square.sqrt();
        self.rms_envelope = if rms > self.rms_envelope {
            rms
        } else {
            self.release_weight.mul_add(rms - self.rms_envelope, self.rms_envelope)
        };
        let level = 0.5 * SQRT_2.mul_add(self.rms_envelope, self.peak_envelope);
        if level > HOLD_LEVEL {
            self.automatic_gain = (TARGET_LEVEL / level).clamp(1.0, MAX_AUTOMATIC_GAIN) as f32;
        }
    }
}

impl ScopeGainChoice {
    /// Every gain in the order in which an editor offers them.
    pub const ALL: [Self; 6] = [
        Self::Automatic,
        Self::Decibels0,
        Self::Decibels6,
        Self::Decibels12,
        Self::Decibels18,
        Self::Decibels24,
    ];

    /// Returns the fixed gain in decibels, or nothing for the automatic one.
    #[must_use]
    pub const fn decibels(self) -> Option<f32> {
        match self {
            Self::Automatic => None,
            Self::Decibels0 => Some(0.0),
            Self::Decibels6 => Some(6.0),
            Self::Decibels12 => Some(12.0),
            Self::Decibels18 => Some(18.0),
            Self::Decibels24 => Some(24.0),
        }
    }
}
