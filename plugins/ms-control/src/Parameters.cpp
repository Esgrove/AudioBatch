/// Implements the parameter layout of MS Control, its band and crossover ids, and its SoundSchema.

#include "Parameters.h"

#include "shared/dsp/LinkwitzRileySplitter.h"
#include "shared/ParameterSupport.h"
#include "shared/state/SoundSchema.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <vector>

namespace esgrove::ms_control
{
namespace
{
/// Version that MS Control writes its sound states with.
/// Version 1 sounds lack Phase and Slope, which restore to Minimum and 24 dB/oct, the processing they were made with.
constexpr int SOUND_STATE_VERSION {2};
/// Sound state version that added the Phase and Slope parameters.
constexpr int PHASE_SOUND_STATE_VERSION {2};
/// Display names of the crossovers, from the lowest to the highest.
constexpr std::array<const char*, CROSSOVER_COUNT> CROSSOVER_NAMES {"Low Crossover", "High Crossover"};
/// Default frequencies of the crossovers, from the lowest to the highest.
constexpr std::array<float, CROSSOVER_COUNT> CROSSOVER_DEFAULTS {DEFAULT_LOW_CROSSOVER, DEFAULT_HIGH_CROSSOVER};

/// Returns the id of a per-band parameter, from band1 upwards.
juce::String bandParameterId(const std::size_t band, const char* suffix)
{
    return "band" + juce::String(band + 1) + "_" + suffix;
}

/// Returns the host display name of a per-band parameter, such as "Band 1: Mid".
juce::String bandParameterName(const std::size_t band, const char* control)
{
    return "Band " + juce::String(band + 1) + ": " + control;
}

/// Builds MS Control's sound identity.
/// Listen, Bypass, Delta, Mono, and the band solos are audition controls,
/// so A/B, presets, and undo snapshots never recall them.
plugin_shared::SoundSchema makeSoundSchema()
{
    std::vector<juce::String> audition {LISTEN_ID, BYPASS_ID, DELTA_ID, MONO_ID};
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        audition.push_back(bandSoloParameterId(band));
    }
    return {
        .pluginIdentity = "com.esgrove.mscontrol",
        .soundStateVersion = SOUND_STATE_VERSION,
        .addedParameters = {
            {.id = PHASE_ID, .neutralValue = 1.0F, .version = PHASE_SOUND_STATE_VERSION},
            {.id = SLOPE_ID, .neutralValue = 0.0F, .version = PHASE_SOUND_STATE_VERSION},
        },
        .auditionParameters = audition,
        .presets = {
            .fileTag = "MSControlPreset",
            .productName = "MS Control",
            .libraryFolder = "esgrove/MSControl/Presets",
            .lockName = "com.esgrove.mscontrol.UserPresets.v1",
            .lockFolder = "Library/Caches/com.esgrove.mscontrol",
        },
    };
}
}  // namespace

/// Returns MS Control's sound identity, built on first use and valid for the whole program.
const plugin_shared::SoundSchema& msControlSoundSchema()
{
    static const plugin_shared::SoundSchema schema {makeSoundSchema()};
    return schema;
}

/// Creates the parameters in their fixed host order: the global strip, the band choice and crossovers,
/// the band trims, the utility switches, the output gain, Listen, Bypass, the Phase and Slope of the crossovers,
/// and Delta, Mono, and the band solos.
/// Pan law, the band count, Phase, and Slope switch the processing topology, so they are not automatable.
/// Phase defaults to Minimum, the zero-latency processing of states saved before it existed.
/// Listen keeps its Delta choice for hosts and projects from before the Delta switch.
juce::AudioProcessorValueTreeState::ParameterLayout createParameterLayout()
{
    juce::AudioProcessorValueTreeState::ParameterLayout layout;
    layout.add(
        plugin_shared::makeGainParameter(MID_ID, "Mid", plugin_shared::GAIN_OFF_DB, GAIN_MAX_DB, PARAMETER_VERSION),
        plugin_shared::makeGainParameter(SIDE_ID, "Side", plugin_shared::GAIN_OFF_DB, GAIN_MAX_DB, PARAMETER_VERSION),
        plugin_shared::makeWidthParameter(WIDTH_ID, "Width", PARAMETER_VERSION),
        plugin_shared::makeRecoverParameter(RECOVER_ID, "Recover", PARAMETER_VERSION),
        plugin_shared::makePanParameter(PAN_ID, "Pan", PARAMETER_VERSION),
        plugin_shared::makeChoiceParameter(PAN_LAW_ID, "Pan Law", {"Transfer", "Balance"}, 0, PARAMETER_VERSION, false),
        plugin_shared::makeChoiceParameter(BAND_COUNT_ID, "Bands", {"1", "2", "3"}, 0, PARAMETER_VERSION, false)
    );
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        layout.add(
            plugin_shared::makeFrequencyParameter(
                crossoverParameterId(crossover),
                CROSSOVER_NAMES.at(crossover),
                CROSSOVER_DEFAULTS.at(crossover),
                PARAMETER_VERSION
            )
        );
    }
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        layout.add(
            plugin_shared::makeGainParameter(
                bandMidParameterId(band),
                bandParameterName(band, "Mid"),
                plugin_shared::GAIN_OFF_DB,
                GAIN_MAX_DB,
                PARAMETER_VERSION
            ),
            plugin_shared::makeGainParameter(
                bandSideParameterId(band),
                bandParameterName(band, "Side"),
                plugin_shared::GAIN_OFF_DB,
                GAIN_MAX_DB,
                PARAMETER_VERSION
            ),
            plugin_shared::makeWidthParameter(
                bandWidthParameterId(band), bandParameterName(band, "Width"), PARAMETER_VERSION
            )
        );
    }
    layout.add(
        plugin_shared::makeBooleanParameter(SWAP_ID, "Swap L/R", PARAMETER_VERSION),
        plugin_shared::makeBooleanParameter(INVERT_LEFT_ID, "Invert Left", PARAMETER_VERSION),
        plugin_shared::makeBooleanParameter(INVERT_RIGHT_ID, "Invert Right", PARAMETER_VERSION),
        plugin_shared::makeGainParameter(
            OUTPUT_GAIN_ID, "Output Gain", OUTPUT_GAIN_MIN_DB, OUTPUT_GAIN_MAX_DB, PARAMETER_VERSION
        ),
        plugin_shared::makeChoiceParameter(
            LISTEN_ID, "Listen", {"Stereo", "Mid", "Side", "Delta"}, 0, PARAMETER_VERSION, true
        ),
        plugin_shared::makeBooleanParameter(BYPASS_ID, "Bypass", PARAMETER_VERSION)
    );
    layout.add(
        plugin_shared::makePhaseParameter(plugin_shared::PhaseMode::minimum, PHASE_PARAMETER_VERSION),
        plugin_shared::makeSlopeParameter(PHASE_PARAMETER_VERSION)
    );
    layout.add(
        plugin_shared::makeBooleanParameter(DELTA_ID, "Delta", AUDITION_PARAMETER_VERSION),
        plugin_shared::makeBooleanParameter(MONO_ID, "Mono", AUDITION_PARAMETER_VERSION)
    );
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        layout.add(
            plugin_shared::makeBooleanParameter(
                bandSoloParameterId(band), bandParameterName(band, "Solo"), AUDITION_PARAMETER_VERSION
            )
        );
    }
    return layout;
}

/// Orders requested crossover frequencies so the bands keep their order and at least a third of an octave each,
/// with the same rule as ImageControl: each crossover stays within the frequency range,
/// at least MIN_CROSSOVER_RATIO above the one below it, and leaves room for the ones above it.
/// A non-finite request falls back to the default of its crossover.
std::array<float, CROSSOVER_COUNT> orderCrossovers(const std::array<float, CROSSOVER_COUNT>& requested)
{
    std::array<float, CROSSOVER_COUNT> ordered {};
    float lowerLimit = plugin_shared::MIN_FREQUENCY;
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        float upperLimit = plugin_shared::MAX_FREQUENCY;
        for (std::size_t above = crossover + 1; above < CROSSOVER_COUNT; ++above) {
            upperLimit /= MIN_CROSSOVER_RATIO;
        }
        const auto frequency
            = std::isfinite(requested.at(crossover)) ? requested.at(crossover) : CROSSOVER_DEFAULTS.at(crossover);
        ordered.at(crossover) = std::clamp(frequency, lowerLimit, upperLimit);
        lowerLimit = ordered.at(crossover) * MIN_CROSSOVER_RATIO;
    }
    return ordered;
}

/// Returns the id of a band's Mid trim, such as "band1_mid".
juce::String bandMidParameterId(const std::size_t band)
{
    return bandParameterId(band, "mid");
}

/// Returns the id of a band's Side trim, such as "band1_side".
juce::String bandSideParameterId(const std::size_t band)
{
    return bandParameterId(band, "side");
}

/// Returns the id of a band's Solo switch, such as "band1_solo".
juce::String bandSoloParameterId(const std::size_t band)
{
    return bandParameterId(band, "solo");
}

/// Returns the id of a band's Width trim, such as "band1_width", which multiplies the global Width.
juce::String bandWidthParameterId(const std::size_t band)
{
    return bandParameterId(band, "width");
}

/// Returns the id of a crossover, "crossover1" for the lower and "crossover2" for the upper one.
juce::String crossoverParameterId(const std::size_t crossover)
{
    return "crossover" + juce::String(crossover + 1);
}
}  // namespace esgrove::ms_control
