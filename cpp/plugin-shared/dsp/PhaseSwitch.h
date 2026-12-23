/// Declares PhaseSwitch, the faded change of the phase mode and the crossover slope that both plugins share:
/// the output fades out, the plugin switches its processing path while it is silent,
/// and the input of the new path fades in, because the paths are not time-aligned.

#pragma once

#include "plugin-shared/dsp/LinkwitzRileySplitter.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <cstdint>

namespace esgrove::plugin_shared
{
/// Time the output fades out, and the input of the newly selected path fades in, when the mode or the slope changes.
constexpr double PHASE_SWITCH_FADE_SECONDS {0.01};

/// Stage of a change of the phase mode or the slope.
enum class PhaseSwitchStage : std::uint8_t { steady, fadingOut, fadingIn };

/// Tracks the requested and active phase mode and slope, and fades a change between them.
/// A slope change matters only in minimum-phase mode, so it starts no fade in linear-phase mode
/// and takes effect at the next switch or settle.
/// The caller processes each block in the segments beginSegment returns,
/// fades the input and output of each segment, and switches its path when advance asks it to.
/// Every method runs on the audio thread, or while processing is stopped, and none allocates.
class PhaseSwitch
{
public:
    [[nodiscard]] CrossoverSlope getActiveSlope() const noexcept;
    [[nodiscard]] PhaseMode getActiveMode() const noexcept;
    [[nodiscard]] PhaseMode getRequestedMode() const noexcept;
    [[nodiscard]] PhaseSwitchStage getStage() const noexcept;

    [[nodiscard]] bool advance(int length) noexcept;
    [[nodiscard]] int beginSegment(int remaining) noexcept;

    void fadeInput(juce::AudioBuffer<float>& buffer, int channels, int start, int length) const noexcept;
    void fadeOutput(juce::AudioBuffer<float>& buffer, int channels, int start, int length) const noexcept;
    void prepare(double sampleRate, PhaseMode mode, CrossoverSlope slope) noexcept;
    void request(PhaseMode mode, CrossoverSlope slope) noexcept;
    void settle() noexcept;

private:
    void applyFade(juce::AudioBuffer<float>& buffer, int channels, int start, int length, bool rising) const noexcept;

    /// Phase mode the output currently comes from.
    PhaseMode activeMode {PhaseMode::linear};
    /// Phase mode last requested, which the output switches to after its fade.
    PhaseMode requestedMode {PhaseMode::linear};
    /// Slope of the minimum-phase crossovers the output currently comes from.
    CrossoverSlope activeSlope {CrossoverSlope::decibels24};
    /// Slope of the minimum-phase crossovers last requested.
    CrossoverSlope requestedSlope {CrossoverSlope::decibels24};
    /// Stage of the current change.
    PhaseSwitchStage stage {PhaseSwitchStage::steady};

    /// Samples of the current fade already applied.
    int fadePosition {0};
    /// Length of each half of a switch fade, in samples.
    int fadeSamples {1};
};
}  // namespace esgrove::plugin_shared
