/// Implements the level, frequency, and phase colours of the stereo scope's sample displays.

#include "scope/ScopeColours.h"

#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/dsp/StereoMoments.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/particles/ParticleColours.h"
#include "plugin-shared/ui/Theme.h"
#include "scope/ScopeSettings.h"

#include <juce_audio_basics/juce_audio_basics.h>
#include <juce_core/juce_core.h>
#include <juce_graphics/juce_graphics.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <span>

namespace esgrove::ms_control
{
using plugin_shared::LinearColour;

namespace
{
/// Crossovers between the low, mid, and high bands of the frequency colours, in Hz.
constexpr std::array<float, SCOPE_BAND_COUNT - 1> BAND_CROSSOVERS {250.0F, 4000.0F};
/// Frequencies whose palette colours the low, mid, and high bands start from, in Hz.
constexpr std::array<double, SCOPE_BAND_COUNT> BAND_COLOUR_FREQUENCIES {50.0, 1000.0, 8000.0};
/// Time constant of the short-term correlation behind the phase colours, in seconds.
constexpr double CORRELATION_SECONDS {0.01};
/// Level from which a sample has the alert colour, in dBFS.
constexpr float ALERT_DECIBELS {-1.0F};

/// A colour of the level palette at a level, as sRGB channels from 0 to 1.
struct LevelColourStop final {
    /// Level in dBFS.
    float decibels {0.0F};
    /// Colour at the level.
    LinearColour colour;
};

/// The level palette from quiet to loud: from dark blue through cyan, green, and yellow to amber,
/// which leaves orange and red to the alert colour.
/// Most of its colours lie from -36 to -6 dBFS, where music has most of its samples.
constexpr std::array ENCODED_LEVEL_STOPS {
    LevelColourStop {.decibels = -60.0F, .colour = {.red = 0.08F, .green = 0.1F, .blue = 0.35F}},
    LevelColourStop {.decibels = -45.0F, .colour = {.red = 0.1F, .green = 0.25F, .blue = 0.8F}},
    LevelColourStop {.decibels = -33.0F, .colour = {.red = 0.05F, .green = 0.6F, .blue = 1.0F}},
    LevelColourStop {.decibels = -24.0F, .colour = {.red = 0.05F, .green = 0.9F, .blue = 0.75F}},
    LevelColourStop {.decibels = -16.0F, .colour = {.red = 0.35F, .green = 1.0F, .blue = 0.25F}},
    LevelColourStop {.decibels = -9.0F, .colour = {.red = 1.0F, .green = 0.9F, .blue = 0.1F}},
    LevelColourStop {.decibels = -3.0F, .colour = {.red = 1.0F, .green = 0.72F, .blue = 0.08F}},
};

/// Returns the level palette in linear light, decoded once, because every sample looks its colour up.
const auto& levelStops()
{
    static const auto stops = [] {
        auto decoded = ENCODED_LEVEL_STOPS;
        for (auto& stop : decoded) {
            stop.colour = plugin_shared::fromSrgb(stop.colour);
        }
        return decoded;
    }();
    return stops;
}

/// Returns the colours of the bands: their palette colours with each channel divided by its sum over the bands,
/// so equal amounts of the bands add to white.
std::array<LinearColour, SCOPE_BAND_COUNT> buildBandColours()
{
    std::array<LinearColour, SCOPE_BAND_COUNT> result;
    LinearColour sum;
    for (std::size_t band = 0; band < SCOPE_BAND_COUNT; ++band) {
        const LinearColour colour = scopeFrequencyColour(BAND_COLOUR_FREQUENCIES.at(band));
        result.at(band) = colour;
        sum.red += colour.red;
        sum.green += colour.green;
        sum.blue += colour.blue;
    }
    for (auto& colour : result) {
        colour.red /= sum.red;
        colour.green /= sum.green;
        colour.blue /= sum.blue;
    }
    return result;
}
}  // namespace

/// Returns the palette colour, in linear light, of a frequency's place on the logarithmic frequency axis.
LinearColour scopeFrequencyColour(const double frequency)
{
    const double share = std::log(frequency / static_cast<double>(plugin_shared::MIN_FREQUENCY))
        / std::log(plugin_shared::LOG_FREQUENCY_RATIO);
    return plugin_shared::frequencyColour(static_cast<float>(share));
}

/// Returns the level colour of a linear amplitude: from blue through green to amber as the level rises in dB,
/// interpolated in linear light, and the active theme's alert colour near full scale.
LinearColour scopeLevelColour(const float amplitude)
{
    const auto& stops = levelStops();
    const float decibels = juce::Decibels::gainToDecibels(amplitude, stops.front().decibels);
    if (decibels >= ALERT_DECIBELS) {
        const juce::Colour alert(plugin_shared::activePalette().alert);
        return plugin_shared::fromSrgb(
            {.red = alert.getFloatRed(), .green = alert.getFloatGreen(), .blue = alert.getFloatBlue()}
        );
    }
    for (std::size_t index = 1; index < stops.size(); ++index) {
        const auto& lower = stops[index - 1];
        const auto& upper = stops[index];
        if (decibels <= upper.decibels) {
            const float share = (decibels - lower.decibels) / (upper.decibels - lower.decibels);
            return {
                .red = lower.colour.red + (upper.colour.red - lower.colour.red) * share,
                .green = lower.colour.green + (upper.colour.green - lower.colour.green) * share,
                .blue = lower.colour.blue + (upper.colour.blue - lower.colour.blue) * share,
            };
        }
    }
    return stops.back().colour;
}

/// Starts with the level colours and no signal. The sample rate is that of the samples and must be positive.
ScopeColouring::ScopeColouring(const double sampleRate) :
    splitCoefficients(
        plugin_shared::designSplit(BAND_CROSSOVERS, sampleRate, plugin_shared::CrossoverSlope::decibels24)
    ),
    bandColours(buildBandColours()),
    momentWeight(plugin_shared::exponentialSampleWeight(sampleRate, CORRELATION_SECONDS))
{
    jassert(sampleRate > 0.0);
}

/// Advances the selected scheme by one stereo sample and returns what to draw for it:
/// the sample in its level or phase colour, or its low, mid, and high parts, in that order, in their band colours.
/// The result is valid until the next call. A non-finite sample gives nothing and changes no state.
/// Without a correlation, as for a single channel, the phase colour is the one halfway between its ends.
std::span<const ColouredSample> ScopeColouring::process(const float left, const float right) noexcept
{
    if (!std::isfinite(left) || !std::isfinite(right)) {
        return {};
    }
    switch (colours) {
        case ScopeColours::level:
            // The louder channel sets the level.
            samples[0] = {
                .colour = scopeLevelColour(std::max(std::abs(left), std::abs(right))),
                .left = left,
                .right = right,
            };
            break;
        case ScopeColours::frequency: {
            const auto leftBands = leftSplitter.process(static_cast<double>(left), splitCoefficients);
            const auto rightBands = rightSplitter.process(static_cast<double>(right), splitCoefficients);
            for (std::size_t band = 0; band < SCOPE_BAND_COUNT; ++band) {
                samples[band] = {
                    .colour = bandColours[band],
                    .left = static_cast<float>(leftBands[band]),
                    .right = static_cast<float>(rightBands[band]),
                };
            }
            return samples;
        }
        case ScopeColours::phase: {
            plugin_shared::accumulateMoments(moments, momentWeight, left, right);
            const float correlation = plugin_shared::readMoments(moments).correlation;
            samples[0] = {
                .colour = plugin_shared::phaseColour(std::isfinite(correlation) ? correlation : 0.0F),
                .left = left,
                .right = right,
            };
            break;
        }
    }
    return std::span(samples).first(1);
}

/// Selects the scheme of the following samples. A new scheme starts without history,
/// because only the selected one follows the signal, and selecting the current one changes nothing.
void ScopeColouring::setColours(const ScopeColours newColours) noexcept
{
    if (colours == newColours) {
        return;
    }
    colours = newColours;
    moments = {};
    leftSplitter.reset();
    rightSplitter.reset();
}
}  // namespace esgrove::ms_control
