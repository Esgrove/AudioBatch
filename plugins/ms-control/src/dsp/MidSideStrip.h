/// Declares MidSideStrip, MS Control's zero-latency single-band processing:
/// the L/R swap and polarity inversion, the Mid and Side gains, Width, Pan with either law,
/// the Listen selection, the output gain, and the bypass crossfade, each gliding over SMOOTHING_SECONDS.
/// It uses no components and no parameter tree, so tests drive it directly with targets.

#pragma once

#include "Parameters.h"
#include "shared/dsp/SmoothedGain.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <array>
#include <cstddef>
#include <functional>
#include <span>

namespace esgrove::ms_control
{
/// Length of every control glide, in seconds.
constexpr double SMOOTHING_SECONDS {0.02};
/// Number of glides in a strip.
constexpr std::size_t SMOOTHER_COUNT {14};

/// The targets of every control of the strip, in the linear units the processing applies.
struct StripTargets final {
    /// Linear Mid gain, where 0 turns Mid off.
    float midGain {1.0F};
    /// Linear Side gain, where 0 turns Side off.
    float sideGain {1.0F};
    /// Side scale after the Side gain, from 0 for mono to 2.
    float width {1.0F};
    /// Pan from -1 for fully left through 0 for the centre to 1 for fully right.
    float pan {0.0F};
    /// Linear output gain.
    float outputGain {1.0F};
    /// How Pan moves the signal.
    PanLaw panLaw {PanLaw::transfer};
    /// What the output carries.
    Listen listen {Listen::stereo};
    /// Whether the input channels trade places before everything else.
    bool swap {false};
    /// Whether the left input channel is inverted after the swap.
    bool invertLeft {false};
    /// Whether the right input channel is inverted after the swap.
    bool invertRight {false};
    /// Whether the output is the unprocessed input.
    bool bypassed {false};
};

/// The current value of every glide for one sample, in the units StripTargets uses.
/// Switches are weights between 0 and 1, and the polarities glide between 1 and -1.
struct StripValues final {
    /// Weight of the swapped channels.
    float swap {0.0F};
    /// Polarity of the left channel after the swap.
    float leftPolarity {1.0F};
    /// Polarity of the right channel after the swap.
    float rightPolarity {1.0F};
    /// Linear Mid gain.
    float midGain {1.0F};
    /// Linear Side gain.
    float sideGain {1.0F};
    /// Side scale after the Side gain.
    float width {1.0F};
    /// Pan from -1 to 1.
    float pan {0.0F};
    /// Weight of the transferring pan law against the Balance law.
    float transfer {1.0F};
    /// Linear output gain.
    float outputGain {1.0F};
    /// Weight of the processed stereo signal in the output.
    float stereo {1.0F};
    /// Weight of the processed Mid on both output channels.
    float mid {0.0F};
    /// Weight of the processed Side on both output channels.
    float side {0.0F};
    /// Weight of the processed signal minus the input.
    float delta {0.0F};
    /// Weight of the processed output against the unprocessed input.
    float wet {1.0F};
};

/// The Mid/Side processing of one track, with zero latency.
/// A neutral strip passes the input through bit for bit,
/// because every stage is skipped while its controls sit exactly at their neutral values,
/// and every control glides from the first sample of the block that changed it,
/// so the output does not depend on how the host splits its blocks.
/// Preparation and target changes do not allocate, and processing neither allocates nor locks.
class MidSideStrip
{
public:
    MidSideStrip();

    [[nodiscard]] bool isSettledNeutral() const noexcept;

    void prepare(double sampleRate) noexcept;
    void process(juce::AudioBuffer<float>& buffer, int inputChannels) noexcept;
    void reset() noexcept;
    void setTargets(const StripTargets& targets) noexcept;

private:
    [[nodiscard]] StripValues currentValues() const noexcept;
    [[nodiscard]] StripValues nextValues() noexcept;

    [[nodiscard]] std::array<std::reference_wrapper<plugin_shared::SmoothedGain>, SMOOTHER_COUNT> smoothers() noexcept;

    [[nodiscard]] bool isSmoothing() const noexcept;

    void processMono(std::span<float> samples) noexcept;
    void processStereo(std::span<float> left, std::span<float> right) noexcept;

    /// Weight of the swapped channels.
    plugin_shared::SmoothedGain swapSmoother;
    /// Polarity of the left channel after the swap.
    plugin_shared::SmoothedGain leftPolaritySmoother;
    /// Polarity of the right channel after the swap.
    plugin_shared::SmoothedGain rightPolaritySmoother;

    /// Linear Mid gain.
    plugin_shared::SmoothedGain midGainSmoother;
    /// Linear Side gain.
    plugin_shared::SmoothedGain sideGainSmoother;
    /// Side scale after the Side gain.
    plugin_shared::SmoothedGain widthSmoother;
    /// Pan from -1 to 1.
    plugin_shared::SmoothedGain panSmoother;
    /// Weight of the transferring pan law against the Balance law.
    plugin_shared::SmoothedGain transferSmoother;

    /// Linear output gain.
    plugin_shared::SmoothedGain outputGainSmoother;
    /// Weight of Listen Stereo.
    plugin_shared::SmoothedGain stereoSmoother;
    /// Weight of Listen Mid.
    plugin_shared::SmoothedGain midListenSmoother;
    /// Weight of Listen Side.
    plugin_shared::SmoothedGain sideListenSmoother;
    /// Weight of Listen Delta.
    plugin_shared::SmoothedGain deltaSmoother;
    /// Weight of the processed output against the unprocessed input, 0 while bypassed.
    plugin_shared::SmoothedGain wetSmoother;
};
}  // namespace esgrove::ms_control
