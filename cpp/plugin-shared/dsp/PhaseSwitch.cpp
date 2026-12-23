/// Implements PhaseSwitch: the stages of a faded change of the phase mode or the slope and their linear fades.

#include "plugin-shared/dsp/PhaseSwitch.h"

#include "plugin-shared/dsp/LinkwitzRileySplitter.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <algorithm>
#include <cmath>

namespace esgrove::plugin_shared
{
/// Returns the slope of the minimum-phase crossovers the output currently comes from.
CrossoverSlope PhaseSwitch::getActiveSlope() const noexcept
{
    return activeSlope;
}

/// Returns the phase mode the output currently comes from.
PhaseMode PhaseSwitch::getActiveMode() const noexcept
{
    return activeMode;
}

/// Returns the phase mode last requested, which hosts hear once a pending switch completes.
PhaseMode PhaseSwitch::getRequestedMode() const noexcept
{
    return requestedMode;
}

/// Returns the stage of the current change.
PhaseSwitchStage PhaseSwitch::getStage() const noexcept
{
    return stage;
}

/// Advances the current fade by the samples just processed.
/// Returns true when a finished fade-out made the requested mode and slope active,
/// so the caller switches its path while the output is silent, before the fade-in starts.
bool PhaseSwitch::advance(const int length) noexcept
{
    if (stage == PhaseSwitchStage::steady) {
        return false;
    }
    fadePosition += length;
    if (fadePosition < fadeSamples) {
        return false;
    }
    fadePosition = 0;
    if (stage == PhaseSwitchStage::fadingIn) {
        stage = PhaseSwitchStage::steady;
        return false;
    }
    activeMode = requestedMode;
    activeSlope = requestedSlope;
    stage = PhaseSwitchStage::fadingIn;
    return true;
}

/// Starts the fade-out of a pending change
/// and returns how many of the remaining samples of a block the current stage covers:
/// all of them while steady, and at most the rest of the current fade otherwise.
int PhaseSwitch::beginSegment(const int remaining) noexcept
{
    const bool changeRequested
        = requestedMode != activeMode || (activeMode == PhaseMode::minimum && requestedSlope != activeSlope);
    if (stage == PhaseSwitchStage::steady && changeRequested) {
        stage = PhaseSwitchStage::fadingOut;
        fadePosition = 0;
    }
    if (stage == PhaseSwitchStage::steady) {
        return remaining;
    }
    return std::min(remaining, fadeSamples - fadePosition);
}

/// Fades in the input of a segment while the newly selected path starts, so it starts from silence.
void PhaseSwitch::fadeInput(
    juce::AudioBuffer<float>& buffer,
    const int channels,
    const int start,
    const int length
) const noexcept
{
    if (stage == PhaseSwitchStage::fadingIn) {
        applyFade(buffer, channels, start, length, true);
    }
}

/// Fades out the output of a segment while a change is pending.
void PhaseSwitch::fadeOutput(
    juce::AudioBuffer<float>& buffer,
    const int channels,
    const int start,
    const int length
) const noexcept
{
    if (stage == PhaseSwitchStage::fadingOut) {
        applyFade(buffer, channels, start, length, false);
    }
}

/// Sets the fade length for a sample rate and starts steady in a mode and slope, without a fade.
void PhaseSwitch::prepare(const double sampleRate, const PhaseMode mode, const CrossoverSlope slope) noexcept
{
    fadeSamples = std::max(1, static_cast<int>(std::lround(sampleRate * PHASE_SWITCH_FADE_SECONDS)));
    request(mode, slope);
    settle();
}

/// Requests a mode and slope, which the next segment starts fading to.
void PhaseSwitch::request(const PhaseMode mode, const CrossoverSlope slope) noexcept
{
    requestedMode = mode;
    requestedSlope = slope;
}

/// Completes a pending change at once and ends any fade, such as when the host resets the processing.
void PhaseSwitch::settle() noexcept
{
    activeMode = requestedMode;
    activeSlope = requestedSlope;
    stage = PhaseSwitchStage::steady;
    fadePosition = 0;
}

/// Scales a segment by a linear fade that continues from the samples of the current fade already applied.
void PhaseSwitch::applyFade(
    juce::AudioBuffer<float>& buffer,
    const int channels,
    const int start,
    const int length,
    const bool rising
) const noexcept
{
    const float step = 1.0F / static_cast<float>(fadeSamples);
    for (int sample = 0; sample < length; ++sample) {
        const float progress = static_cast<float>(fadePosition + sample + 1) * step;
        const float gain = rising ? progress : 1.0F - progress;
        for (int channel = 0; channel < channels; ++channel) {
            buffer.setSample(channel, start + sample, buffer.getSample(channel, start + sample) * gain);
        }
    }
}
}  // namespace esgrove::plugin_shared
