/// Implements the particle colours: the frequency palette, the phase colours, and the sRGB transfer curve.

#include "plugin-shared/ui/particles/ParticleColours.h"

#include "plugin-shared/ParameterSupport.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <iterator>

namespace esgrove::plugin_shared
{
namespace
{
/// Colour of in-phase content in the phase colours, in linear light: a light blue.
constexpr LinearColour IN_PHASE_COLOUR {.red = 0.1F, .green = 0.45F, .blue = 1.0F};
/// Colour of anti-phase content in the phase colours, in linear light: a warm red.
constexpr LinearColour ANTI_PHASE_COLOUR {.red = 1.0F, .green = 0.07F, .blue = 0.1F};

/// Channel value up to which the sRGB transfer curve is linear, in encoded sRGB.
constexpr float SRGB_LINEAR_LIMIT {0.04045F};
/// Channel value up to which the sRGB transfer curve is linear, in linear light.
constexpr float LINEAR_SRGB_LIMIT {0.0031308F};
/// Slope of the linear part of the sRGB transfer curve.
constexpr float SRGB_LINEAR_SLOPE {12.92F};
/// Offset of the power part of the sRGB transfer curve.
constexpr float SRGB_OFFSET {0.055F};
/// Exponent of the power part of the sRGB transfer curve.
constexpr float SRGB_EXPONENT {2.4F};

/// A colour of the frequency palette at a frequency, as sRGB channels from 0 to 1.
struct FrequencyColourStop {
    float frequency {0.0F};
    float red {0.0F};
    float green {0.0F};
    float blue {0.0F};
};

/// The frequency palette from the bass to the highs, interpolated in linear light on the logarithmic axis.
/// The bass is red, the low mids yellow, 1 kHz green, the presence range cyan, the highs blue,
/// and the air band violet towards magenta.
constexpr std::array FREQUENCY_COLOUR_STOPS {
    FrequencyColourStop {.frequency = 20.0F, .red = 1.0F, .green = 0.06F, .blue = 0.04F},
    FrequencyColourStop {.frequency = 50.0F, .red = 1.0F, .green = 0.1F, .blue = 0.04F},
    FrequencyColourStop {.frequency = 75.0F, .red = 1.0F, .green = 0.6F, .blue = 0.05F},
    FrequencyColourStop {.frequency = 150.0F, .red = 1.0F, .green = 0.92F, .blue = 0.1F},
    FrequencyColourStop {.frequency = 400.0F, .red = 0.92F, .green = 1.0F, .blue = 0.1F},
    FrequencyColourStop {.frequency = 1000.0F, .red = 0.2F, .green = 1.0F, .blue = 0.15F},
    FrequencyColourStop {.frequency = 2500.0F, .red = 0.1F, .green = 1.0F, .blue = 0.7F},
    FrequencyColourStop {.frequency = 4000.0F, .red = 0.1F, .green = 0.9F, .blue = 1.0F},
    FrequencyColourStop {.frequency = 8000.0F, .red = 0.2F, .green = 0.45F, .blue = 1.0F},
    FrequencyColourStop {.frequency = 13'000.0F, .red = 0.6F, .green = 0.3F, .blue = 1.0F},
    FrequencyColourStop {.frequency = 20'000.0F, .red = 0.95F, .green = 0.3F, .blue = 1.0F},
};

/// Returns an sRGB channel value from 0 to 1 in linear light.
float srgbToLinear(const float value)
{
    return value <= SRGB_LINEAR_LIMIT ? value / SRGB_LINEAR_SLOPE
                                      : std::pow((value + SRGB_OFFSET) / (1.0F + SRGB_OFFSET), SRGB_EXPONENT);
}

/// Returns a linear channel value from 0 to 1 encoded with the sRGB transfer curve.
float linearToSrgb(const float value)
{
    return value <= LINEAR_SRGB_LIMIT ? value * SRGB_LINEAR_SLOPE
                                      : (1.0F + SRGB_OFFSET) * std::pow(value, 1.0F / SRGB_EXPONENT) - SRGB_OFFSET;
}

/// Returns the colour of a palette stop in linear light.
LinearColour linearStopColour(const FrequencyColourStop& stop)
{
    return fromSrgb({.red = stop.red, .green = stop.green, .blue = stop.blue});
}
}  // namespace

/// Returns the frequency colour, in linear light, of a share of the logarithmic frequency axis:
/// red in the bass through yellow, green, cyan, and blue to violet in the highs.
LinearColour frequencyColour(const float share)
{
    const double frequency = static_cast<double>(MIN_FREQUENCY)
        * std::pow(LOG_FREQUENCY_RATIO, std::clamp(static_cast<double>(share), 0.0, 1.0));
    const auto upperIndex = static_cast<std::size_t>(std::ranges::distance(
        FREQUENCY_COLOUR_STOPS.begin(),
        std::ranges::find_if(FREQUENCY_COLOUR_STOPS, [frequency](const FrequencyColourStop& stop) {
            return static_cast<double>(stop.frequency) >= frequency;
        })
    ));
    if (upperIndex == 0) {
        return linearStopColour(FREQUENCY_COLOUR_STOPS.front());
    }
    if (upperIndex == FREQUENCY_COLOUR_STOPS.size()) {
        return linearStopColour(FREQUENCY_COLOUR_STOPS.back());
    }
    const auto& lower = FREQUENCY_COLOUR_STOPS.at(upperIndex - 1);
    const auto& upper = FREQUENCY_COLOUR_STOPS.at(upperIndex);
    const auto position = static_cast<float>(
        std::log(frequency / static_cast<double>(lower.frequency))
        / std::log(static_cast<double>(upper.frequency) / static_cast<double>(lower.frequency))
    );
    const LinearColour low = linearStopColour(lower);
    const LinearColour high = linearStopColour(upper);
    return {
        .red = low.red + (high.red - low.red) * position,
        .green = low.green + (high.green - low.green) * position,
        .blue = low.blue + (high.blue - low.blue) * position,
    };
}

/// Returns the phase colour, in linear light, of the coherence between the channels:
/// blue for in-phase content at 1, through a mix, to red for anti-phase content at -1.
/// A coherence outside that range takes the colour of the nearer end.
LinearColour phaseColour(const float coherence)
{
    const float antiPhaseShare = std::clamp((1.0F - coherence) * 0.5F, 0.0F, 1.0F);
    return {
        .red = IN_PHASE_COLOUR.red + (ANTI_PHASE_COLOUR.red - IN_PHASE_COLOUR.red) * antiPhaseShare,
        .green = IN_PHASE_COLOUR.green + (ANTI_PHASE_COLOUR.green - IN_PHASE_COLOUR.green) * antiPhaseShare,
        .blue = IN_PHASE_COLOUR.blue + (ANTI_PHASE_COLOUR.blue - IN_PHASE_COLOUR.blue) * antiPhaseShare,
    };
}

/// Returns a colour with sRGB channels from 0 to 1 in linear light, for drawing a theme colour with the renderer.
LinearColour fromSrgb(const LinearColour& colour)
{
    return {.red = srgbToLinear(colour.red), .green = srgbToLinear(colour.green), .blue = srgbToLinear(colour.blue)};
}

/// Returns a colour in linear light encoded with the sRGB transfer curve,
/// for drawing it with JUCE outside the renderer, which works in sRGB.
LinearColour toSrgb(const LinearColour& colour)
{
    return {.red = linearToSrgb(colour.red), .green = linearToSrgb(colour.green), .blue = linearToSrgb(colour.blue)};
}
}  // namespace esgrove::plugin_shared
