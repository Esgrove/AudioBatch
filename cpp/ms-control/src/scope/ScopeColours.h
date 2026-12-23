/// Declares the stereo scope's colours:
/// the level and frequency colours that every display shares, and ScopeColouring,
/// which gives every sample of the sample displays its colour by level,
/// by frequency through a band split of its own, or by phase.

#pragma once

#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/dsp/StereoMoments.h"
#include "plugin-shared/ui/particles/ParticleColours.h"
#include "scope/ScopeSettings.h"

#include <array>
#include <cstddef>
#include <span>

namespace esgrove::ms_control
{
/// Number of bands of the frequency colours: low, mid, and high.
constexpr std::size_t SCOPE_BAND_COUNT {3};

/// One stereo sample to draw, before the projection and the gain.
struct ColouredSample final {
    /// Colour in linear light.
    plugin_shared::LinearColour colour;
    /// Left channel.
    float left {0.0F};
    /// Right channel.
    float right {0.0F};
};

[[nodiscard]] plugin_shared::LinearColour scopeFrequencyColour(double frequency);
[[nodiscard]] plugin_shared::LinearColour scopeLevelColour(float amplitude);

/// Colours the samples of the time-domain displays with the selected scheme.
/// The level and phase colours keep the sample as it is.
/// The frequency colours replace it with its low, mid, and high parts, which add to white where they coincide.
/// The state advances once per sample, so the colours do not depend on how the input is split into blocks.
/// It belongs to one thread and never touches the audio path.
class ScopeColouring final
{
public:
    explicit ScopeColouring(double sampleRate);

    [[nodiscard]] std::span<const ColouredSample> process(float left, float right) noexcept;

    void setColours(ScopeColours newColours) noexcept;

private:
    /// Moments behind the short-term correlation of the phase colours.
    plugin_shared::CorrelationMoments moments;
    /// Band split of the left channel.
    plugin_shared::LinkwitzRileySplitter leftSplitter;
    /// Band split of the right channel.
    plugin_shared::LinkwitzRileySplitter rightSplitter;
    /// Coefficients of both band splits.
    plugin_shared::SplitCoefficients splitCoefficients;

    /// Colours of the low, mid, and high bands.
    std::array<plugin_shared::LinearColour, SCOPE_BAND_COUNT> bandColours;
    /// Storage of the samples that `process` returns.
    std::array<ColouredSample, SCOPE_BAND_COUNT> samples {};

    /// The selected scheme.
    ScopeColours colours {ScopeColours::level};
    /// Weight of one new sample in the moments.
    double momentWeight;
};
}  // namespace esgrove::ms_control
