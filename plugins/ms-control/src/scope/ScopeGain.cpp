/// Implements the level follower behind the stereo scope's automatic gain, and the fixed gains.

#include "scope/ScopeGain.h"

#include "scope/ScopeProjection.h"
#include "scope/ScopeSettings.h"

#include <juce_audio_basics/juce_audio_basics.h>
#include <juce_core/juce_core.h>

#include <algorithm>
#include <cmath>
#include <numbers>

namespace esgrove::ms_control
{
namespace
{
/// Time constant of a rising level, in seconds.
constexpr double ATTACK_SECONDS {0.01};
/// Time constant of a falling level, in seconds.
constexpr double RELEASE_SECONDS {1.5};
/// Distance from the origin that the automatic gain brings the level to, 90% of the plot radius.
constexpr double TARGET_LEVEL {0.9 * static_cast<double>(SCOPE_PLOT_RADIUS)};
/// Level at and below which the automatic gain holds its value, 60 dB below the plot radius.
constexpr double HOLD_LEVEL {0.001 * static_cast<double>(SCOPE_PLOT_RADIUS)};
/// Smallest automatic gain, 0 dB.
constexpr double MIN_AUTOMATIC_GAIN {1.0};
/// Largest automatic gain, 30 dB.
constexpr double MAX_AUTOMATIC_GAIN {31.622'776'601'683'793};
/// Distance between the fixed gains, in dB.
constexpr float FIXED_GAIN_STEP {6.0F};

/// Returns the weight of one new sample in an exponential average with the given time constant.
double sampleWeight(const double sampleRate, const double seconds) noexcept
{
    return -std::expm1(-1.0 / (sampleRate * seconds));
}
}  // namespace

/// Starts at 0 dB with no signal. The sample rate is that of the points and must be positive.
ScopeGain::ScopeGain(const double sampleRate) noexcept :
    attackWeight(sampleWeight(sampleRate, ATTACK_SECONDS)),
    releaseWeight(sampleWeight(sampleRate, RELEASE_SECONDS))
{
    jassert(sampleRate > 0.0);
}

/// Returns the linear gain of a choice: the current automatic gain, or the fixed one.
float ScopeGain::getGain(const ScopeGainChoice choice) const noexcept
{
    switch (choice) {
        case ScopeGainChoice::automatic:
            return automaticGain;
        case ScopeGainChoice::decibels0:
            return 1.0F;
        case ScopeGainChoice::decibels6:
            return juce::Decibels::decibelsToGain(FIXED_GAIN_STEP);
        case ScopeGainChoice::decibels12:
            return juce::Decibels::decibelsToGain(2 * FIXED_GAIN_STEP);
        case ScopeGainChoice::decibels18:
            return juce::Decibels::decibelsToGain(3 * FIXED_GAIN_STEP);
        case ScopeGainChoice::decibels24:
            return juce::Decibels::decibelsToGain(4 * FIXED_GAIN_STEP);
    }
    return 1.0F;
}

/// Advances the envelopes by one point and updates the automatic gain. A non-finite point changes nothing.
/// The level is half the sum of the peak envelope and sqrt(2) times the RMS envelope,
/// which is the peak of a steady sine.
/// The square is averaged over the attack time before the RMS envelope follows its root,
/// because a fast attack and a slow release on the square itself would settle near the peak instead of the mean.
void ScopeGain::follow(const ScopePoint& point) noexcept
{
    const auto x = static_cast<double>(point.x);
    const auto y = static_cast<double>(point.y);
    const double square = x * x + y * y;
    if (!std::isfinite(square)) {
        return;
    }
    const double distance = std::sqrt(square);
    peakEnvelope += (distance > peakEnvelope ? attackWeight : releaseWeight) * (distance - peakEnvelope);
    meanSquare += attackWeight * (square - meanSquare);
    const double rms = std::sqrt(meanSquare);
    // The mean square already rises with the attack time.
    rmsEnvelope = rms > rmsEnvelope ? rms : rmsEnvelope + releaseWeight * (rms - rmsEnvelope);

    const double level = 0.5 * (peakEnvelope + std::numbers::sqrt2 * rmsEnvelope);
    if (level > HOLD_LEVEL) {
        automaticGain = static_cast<float>(std::clamp(TARGET_LEVEL / level, MIN_AUTOMATIC_GAIN, MAX_AUTOMATIC_GAIN));
    }
}
}  // namespace esgrove::ms_control
