/// Declares ScopeGain, the automatic and fixed gains of the stereo scope's sample displays.

#pragma once

#include "scope/ScopeProjection.h"
#include "scope/ScopeSettings.h"

namespace esgrove::ms_control
{
/// Follows the level of the projected samples and derives the automatic gain from it.
/// The state advances once per point, so the gain does not depend on how the input is split into blocks,
/// and its time constants are in seconds at any sample rate.
/// It belongs to one thread, and keeps following while a fixed gain is shown,
/// so switching to automatic needs no warm-up.
class ScopeGain final
{
public:
    explicit ScopeGain(double sampleRate) noexcept;

    [[nodiscard]] float getGain(ScopeGainChoice choice) const noexcept;
    void follow(const ScopePoint& point) noexcept;

private:
    /// Weight of one new sample while an envelope rises.
    double attackWeight;
    /// Weight of one new sample while an envelope falls.
    double releaseWeight;
    /// Mean square of the distance over the attack time, which the RMS envelope follows.
    double meanSquare {0.0};
    /// Envelope of the distance from the origin.
    double peakEnvelope {0.0};
    /// Envelope of the RMS distance from the origin.
    double rmsEnvelope {0.0};
    /// Linear automatic gain, which stays at its last value while the level is too low to measure.
    float automaticGain {1.0F};
};
}  // namespace esgrove::ms_control
