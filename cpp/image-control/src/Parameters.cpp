/// Implements the parameter layout of ImageControl, the parameter ids,
/// the conversion of band gains from dB and of band pans from percent, and the crossover ordering rule.

#include "Parameters.h"

#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/ParameterSupport.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <functional>
#include <memory>
#include <span>

namespace esgrove::image_control
{
namespace
{
/// Display names of the bands, from the lowest to the highest.
constexpr std::array<const char*, BAND_COUNT> BAND_NAMES {"Low", "Low Mid", "High Mid", "High"};
/// Display names of the crossovers, from the lowest to the highest.
constexpr std::array<const char*, CROSSOVER_COUNT> CROSSOVER_NAMES {"Low Crossover", "Mid Crossover", "High Crossover"};
/// Id stems of the crossover parameters, from the lowest to the highest.
constexpr std::array<const char*, CROSSOVER_COUNT> CROSSOVER_IDS {"crossover_low", "crossover_mid", "crossover_high"};
/// Version hint of the parameters of the first version,
/// for hosts that use it to recognise parameters across plugin versions.
constexpr int PARAMETER_VERSION {1};
/// Version hint of the pan parameters, which came after the first version,
/// so hosts such as Audio Unit hosts tell them apart from the parameters they already know.
constexpr int PAN_PARAMETER_VERSION {2};
/// Version hint of the delta parameter, which came after the pan parameters.
constexpr int DELTA_PARAMETER_VERSION {3};
/// Version hint of the solo parameters, which came after the delta parameter.
constexpr int SOLO_PARAMETER_VERSION {4};
/// Version hint of the mono parameter, ordered after the existing host parameters.
constexpr int MONO_PARAMETER_VERSION {5};
/// Version hint of the independent Width parameters, appended after Mono.
constexpr int WIDTH_PARAMETER_VERSION {6};
/// Version hint of the Recover parameters, appended after every Width parameter.
constexpr int RECOVER_PARAMETER_VERSION {7};
/// Version hint of the full-band Mid, Side, and Width parameters, appended after every Recover parameter.
constexpr int FULL_BAND_PARAMETER_VERSION {8};
/// Version hint of the phase mode and slope parameters, appended after the full-band parameters.
constexpr int PHASE_PARAMETER_VERSION {9};
/// Host version of the per-band routing switches.
constexpr int ROUTING_PARAMETER_VERSION {10};
/// Precomputed upper bounds for each ordered crossover so neighboring bands stay at least MIN_CROSSOVER_RATIO apart.
constexpr std::array<float, CROSSOVER_COUNT> CROSSOVER_UPPER_LIMITS {
    MAX_FREQUENCY / (MIN_CROSSOVER_RATIO * MIN_CROSSOVER_RATIO),
    MAX_FREQUENCY / MIN_CROSSOVER_RATIO,
    MAX_FREQUENCY,
};

/// Creates a gain parameter in dB with a 0 dB default and the given host version hint.
std::unique_ptr<FiniteParameter> makeGainParameter(
    const juce::String& parameterId,
    const juce::String& name,
    const float minDecibels,
    const float maxDecibels,
    const int version = PARAMETER_VERSION
)
{
    return plugin_shared::makeGainParameter(parameterId, name, minDecibels, maxDecibels, version);
}

/// Returns the number that a setting holds when it is one of the selectable choices, and the fallback otherwise,
/// so a missing or hand-edited value never selects an unsupported one.
double selectableSetting(
    const juce::ValueTree& editorState,
    const char* property,
    const std::span<const double> choices,
    const double fallback
)
{
    const auto& value = editorState.getProperty(property);
    if (value.isVoid()) {
        return fallback;
    }
    const auto number = static_cast<double>(value);
    const bool selectable = std::ranges::any_of(choices, [number](const double choice) {
        return juce::approximatelyEqual(choice, number);
    });
    return selectable ? number : fallback;
}
}  // namespace

/// Creates the crossover, band gain, pan, solo, output gain, bypass, Delta, Mono, Width, Recover, full-band,
/// phase mode, and slope parameters.
/// All Width parameters follow Mono, then all Recover parameters, the full-band parameters, Phase, and Slope,
/// preserving existing host indices.
/// The band gains are in dB, and their lowest value turns the signal off.
/// The band pans are in percent, from fully left at -100 through the centre at 0 to fully right at 100.
juce::AudioProcessorValueTreeState::ParameterLayout createParameterLayout()
{
    juce::AudioProcessorValueTreeState::ParameterLayout layout;
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        layout.add(
            plugin_shared::makeFrequencyParameter(
                crossoverParameterId(crossover),
                CROSSOVER_NAMES.at(crossover),
                DEFAULT_CROSSOVERS.at(crossover),
                PARAMETER_VERSION
            )
        );
    }
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        layout.add(
            makeGainParameter(midGainParameterId(band), bandName(band) + ": Mid", BAND_GAIN_MIN_DB, BAND_GAIN_MAX_DB),
            makeGainParameter(sideGainParameterId(band), bandName(band) + ": Side", BAND_GAIN_MIN_DB, BAND_GAIN_MAX_DB),
            plugin_shared::makePanParameter(panParameterId(band), bandName(band) + ": Pan", PAN_PARAMETER_VERSION)
        );
        layout.add(
            plugin_shared::makeBooleanParameter(
                soloParameterId(band), bandName(band) + ": Solo", SOLO_PARAMETER_VERSION
            )
        );
    }
    layout.add(makeGainParameter(OUTPUT_GAIN_ID, "Output Gain", OUTPUT_GAIN_MIN_DB, OUTPUT_GAIN_MAX_DB));
    layout.add(plugin_shared::makeBooleanParameter(BYPASS_ID, "Bypass", PARAMETER_VERSION));
    layout.add(plugin_shared::makeBooleanParameter(DELTA_ID, "Delta", DELTA_PARAMETER_VERSION));
    layout.add(plugin_shared::makeBooleanParameter(MONO_ID, "Mono", MONO_PARAMETER_VERSION));
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        layout.add(
            plugin_shared::makeWidthParameter(
                widthParameterId(band), bandName(band) + ": Width", WIDTH_PARAMETER_VERSION
            )
        );
    }
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        layout.add(
            plugin_shared::makeRecoverParameter(
                recoverParameterId(band), bandName(band) + ": Recover", RECOVER_PARAMETER_VERSION
            )
        );
    }
    layout.add(
        makeGainParameter(
            FULL_MID_ID, "Full Band: Mid", BAND_GAIN_MIN_DB, BAND_GAIN_MAX_DB, FULL_BAND_PARAMETER_VERSION
        ),
        makeGainParameter(
            FULL_SIDE_ID, "Full Band: Side", BAND_GAIN_MIN_DB, BAND_GAIN_MAX_DB, FULL_BAND_PARAMETER_VERSION
        ),
        plugin_shared::makeWidthParameter(FULL_WIDTH_ID, "Full Band: Width", FULL_BAND_PARAMETER_VERSION)
    );
    layout.add(
        plugin_shared::makePhaseParameter(plugin_shared::PhaseMode::linear, PHASE_PARAMETER_VERSION),
        plugin_shared::makeSlopeParameter(PHASE_PARAMETER_VERSION)
    );
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        layout.add(
            plugin_shared::makeBooleanParameter(
                swapParameterId(band), bandName(band) + ": Swap L/R", ROUTING_PARAMETER_VERSION
            )
        );
        layout.add(
            plugin_shared::makeBooleanParameter(
                invertLeftParameterId(band), bandName(band) + ": Invert Left", ROUTING_PARAMETER_VERSION
            )
        );
        layout.add(
            plugin_shared::makeBooleanParameter(
                invertRightParameterId(band), bandName(band) + ": Invert Right", ROUTING_PARAMETER_VERSION
            )
        );
    }
    return layout;
}

/// Returns the stable id of the Swap L/R switch for a zero-based band.
juce::String swapParameterId(const std::size_t band)
{
    return "band" + juce::String(band + 1) + "_swap";
}

/// Returns the stable id of the Invert Left switch for a zero-based band.
juce::String invertLeftParameterId(const std::size_t band)
{
    return "band" + juce::String(band + 1) + "_invert_left";
}

/// Returns the stable id of the Invert Right switch for a zero-based band.
juce::String invertRightParameterId(const std::size_t band)
{
    return "band" + juce::String(band + 1) + "_invert_right";
}

/// Returns the range of the crossover parameters: a logarithmically skewed range from MIN_FREQUENCY to MAX_FREQUENCY.
juce::NormalisableRange<float> crossoverRange()
{
    return plugin_shared::frequencyRange();
}

/// Returns the id of the crossover with the given index, counted from the lowest.
juce::String crossoverParameterId(const std::size_t crossover)
{
    return CROSSOVER_IDS.at(crossover);
}

/// Returns the id of the mid gain parameter of a band, counted from the lowest band, such as `band1_mid`.
juce::String midGainParameterId(const std::size_t band)
{
    return "band" + juce::String(band + 1) + "_mid";
}

/// Returns the id of the side gain parameter of a band, counted from the lowest band, such as `band1_side`.
juce::String sideGainParameterId(const std::size_t band)
{
    return "band" + juce::String(band + 1) + "_side";
}

/// Returns the id of the pan parameter of a band, counted from the lowest band, such as `band1_pan`.
juce::String panParameterId(const std::size_t band)
{
    return "band" + juce::String(band + 1) + "_pan";
}

/// Returns the id of the solo parameter of a band, counted from the lowest band, such as `band1_solo`.
juce::String soloParameterId(const std::size_t band)
{
    return "band" + juce::String(band + 1) + "_solo";
}

/// Returns the stable id of the band's independent Width parameter, such as `band1_width`.
juce::String widthParameterId(const std::size_t band)
{
    return "band" + juce::String(band + 1) + "_width";
}

/// Returns the stable id of the band's recovery amount, such as `band1_recover`.
juce::String recoverParameterId(const std::size_t band)
{
    return "band" + juce::String(band + 1) + "_recover";
}

/// Returns the display name of a band, counted from the lowest.
juce::String bandName(const std::size_t band)
{
    return BAND_NAMES.at(band);
}

/// Returns the name of the editor setting that holds whether a band's Link keeps Side moving with Mid.
juce::Identifier linkPropertyName(const std::size_t band)
{
    return "link" + juce::String(band + 1);
}

/// Returns the saved history span.
double historySpanSetting(const juce::ValueTree& editorState)
{
    return selectableSetting(editorState, HISTORY_SECONDS_PROPERTY, HISTORY_SPAN_CHOICES, DEFAULT_HISTORY_SECONDS);
}

/// Returns the saved level range of the position profile, in dB.
double positionProfileRangeSetting(const juce::ValueTree& editorState)
{
    return selectableSetting(
        editorState, POSITION_PROFILE_RANGE_PROPERTY, POSITION_PROFILE_RANGE_CHOICES, DEFAULT_POSITION_PROFILE_RANGE_DB
    );
}

/// Returns the readings the history graphs plot, both for a missing or unknown name,
/// so a hand-edited value never hides every trace.
/// Reads the live editor state, so it runs on the message thread.
HistoryTraces historyTracesSetting(const juce::ValueTree& editorState)
{
    const auto name = editorState.getProperty(HISTORY_TRACES_PROPERTY).toString();
    for (const auto traces : {HistoryTraces::correlation, HistoryTraces::width}) {
        if (name == historyTracesName(traces)) {
            return traces;
        }
    }
    return HistoryTraces::both;
}

/// Returns the name that HISTORY_TRACES_PROPERTY saves for a trace selection.
juce::String historyTracesName(const HistoryTraces traces)
{
    switch (traces) {
        case HistoryTraces::both:
            return "both";
        case HistoryTraces::correlation:
            return "correlation";
        case HistoryTraces::width:
            return "width";
    }
    return "both";
}

/// Orders requested crossover frequencies so the bands keep their order and a minimum width.
/// Each crossover stays within the frequency range and at least MIN_CROSSOVER_RATIO above the one below it,
/// leaving room for the crossovers above it.
/// The DSP and the editor both apply this rule, so the display matches what is processed.
Crossovers orderCrossovers(const Crossovers& requested)
{
    Crossovers ordered {};
    float lowerLimit = MIN_FREQUENCY;
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        const float upperLimit = CROSSOVER_UPPER_LIMITS.at(crossover);
        const auto frequency
            = std::isfinite(requested.at(crossover)) ? requested.at(crossover) : DEFAULT_CROSSOVERS.at(crossover);
        ordered.at(crossover) = std::clamp(frequency, lowerLimit, upperLimit);
        lowerLimit = ordered.at(crossover) * MIN_CROSSOVER_RATIO;
    }
    return ordered;
}

/// Converts a band gain from dB to a linear gain, with the lowest value of the range turning the signal off.
float bandGainFromDecibels(const float decibels)
{
    return plugin_shared::gainFromDecibels(decibels, BAND_GAIN_MIN_DB);
}

/// Converts the output gain from dB to a linear gain.
float outputGainFromDecibels(const float decibels)
{
    return plugin_shared::gainFromDecibels(decibels, OUTPUT_GAIN_MIN_DB - 1.0F);
}

/// Returns how much of each band is heard from the solo states:
/// every band when no band or every band is soloed, and otherwise only the soloed bands.
/// Soloing every band is the same as soloing none, while each band keeps its own solo state,
/// so unsoloing some of them afterwards leaves the others soloed.
BandGains soloGains(const BandSolos& soloed)
{
    BandGains gains {};
    const bool anySoloed = std::ranges::any_of(soloed, std::identity {});
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        gains.at(band) = !anySoloed || soloed.at(band) ? 1.0F : 0.0F;
    }
    return gains;
}

/// Returns whether two sets of crossovers are the same.
bool sameCrossovers(const Crossovers& first, const Crossovers& second)
{
    return std::ranges::equal(first, second, [](const float left, const float right) {
        return juce::approximatelyEqual(left, right);
    });
}
}  // namespace esgrove::image_control
