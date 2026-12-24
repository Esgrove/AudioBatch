/// Implements the parameter layout of MS Control, its band and crossover ids, the stereo scope's editor settings,
/// and its SoundSchema.

#include "Parameters.h"

#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/state/SoundSchema.h"
#include "plugin-shared/ui/HistorySeries.h"
#include "scope/ScopeSettings.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <vector>

namespace esgrove::ms_control
{
namespace
{
/// Separates the saved display names of the scope's grid.
constexpr auto GRID_NAME_SEPARATOR {","};

/// Version that MS Control writes its sound states with.
/// Version 1 sounds lack Phase and Slope, which restore to Minimum and 24 dB/oct, the processing they were made with.
/// Sounds before version 3 lack the third crossover and the fourth band and count their bands from one,
/// which migrateOlderSound turns into the count from two.
constexpr int SOUND_STATE_VERSION {4};
/// First sound version with per-band channel routing.
constexpr int ROUTING_SOUND_STATE_VERSION {4};
/// Host version of the per-band routing switches.
constexpr int ROUTING_PARAMETER_VERSION {5};
/// Sound state version that added the Phase and Slope parameters.
constexpr int PHASE_SOUND_STATE_VERSION {2};
/// Sound state version that added the third crossover and the fourth band, and counts the bands from two.
constexpr int BAND_SOUND_STATE_VERSION {3};
/// Number of bands of the first parameter layout, which is also the highest band count of older sounds.
/// Their parameters keep their place in the host order, and those of later bands append to the layout.
constexpr std::size_t FIRST_LAYOUT_BANDS {3};
/// Number of crossovers of the first parameter layout.
constexpr std::size_t FIRST_LAYOUT_CROSSOVERS {FIRST_LAYOUT_BANDS - 1};
/// Display names of the crossovers, from the lowest to the highest.
constexpr std::array<const char*, CROSSOVER_COUNT> CROSSOVER_NAMES {"Low Crossover", "Mid Crossover", "High Crossover"};
/// Plain value of a band's Mid and Side trim that leaves the band unchanged, in dB.
constexpr float NEUTRAL_TRIM_DB {0.0F};
/// Plain value of a band's Width trim that leaves the band unchanged.
constexpr float NEUTRAL_BAND_WIDTH {1.0F};

/// Editor state property of the width of the controls without the open scope,
/// which older versions save instead of the window size.
constexpr auto LEGACY_WIDTH_PROPERTY {"editorWidth"};
/// Editor state property of the content height, which older versions fix for each band count.
constexpr auto LEGACY_HEIGHT_PROPERTY {"editorHeight"};
/// Width of the controls that older versions open at.
constexpr int LEGACY_DEFAULT_WIDTH {800};
/// Largest width of the controls in older versions.
constexpr int LEGACY_MAX_WIDTH {1600};
/// Content height of older versions with their fewest bands.
constexpr int LEGACY_MIN_HEIGHT {456};
/// Difference of the content height of older versions and the width that their open scope adds to the window.
constexpr int LEGACY_SCOPE_INSET {90};

/// Reads a switch of an editor state. Anything but a stored true is off, including a corrupt value.
bool switchSetting(const juce::ValueTree& editorState, const char* property)
{
    const auto text = editorState.getProperty(property).toString();
    return text == "1" || text == "true";
}

/// Returns the choice with a saved name, or the fallback for an unknown name.
/// The names are in the order of the choices.
template<typename Choice, std::size_t Count>
Choice namedChoice(const juce::String& text, const std::array<const char*, Count>& names, const Choice fallback)
{
    for (std::size_t index = 0; index < Count; ++index) {
        if (text == names.at(index)) {
            return static_cast<Choice>(index);
        }
    }
    return fallback;
}

/// Reads an enum of an editor state by its saved name. An unknown name selects the fallback.
template<typename Choice, std::size_t Count>
Choice namedSetting(
    const juce::ValueTree& editorState,
    const char* property,
    const std::array<const char*, Count>& names,
    const Choice fallback
)
{
    return namedChoice(editorState.getProperty(property).toString(), names, fallback);
}

/// Reads a number of an editor state that must be one of the choices. Any other value selects the fallback.
template<std::size_t Count>
double numberSetting(
    const juce::ValueTree& editorState,
    const char* property,
    const std::array<double, Count>& choices,
    const double fallback
)
{
    const auto stored = static_cast<double>(editorState.getProperty(property, fallback));
    for (const double choice : choices) {
        if (juce::approximatelyEqual(choice, stored)) {
            return choice;
        }
    }
    return fallback;
}

/// Reads the persistence of the scope in seconds, limited to its range. Anything but a number selects the fallback.
double persistenceSetting(const juce::ValueTree& editorState, const double fallback)
{
    const auto stored = editorState.getProperty(SCOPE_PERSISTENCE_PROPERTY).toString().toStdString();
    const auto seconds = plugin_shared::parseFiniteDouble(stored).value_or(fallback);
    return std::clamp(seconds, plugin_shared::MIN_PERSISTENCE_SECONDS, plugin_shared::MAX_PERSISTENCE_SECONDS);
}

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

/// Turns a sound saved before sound state version 3 into the same sound with the current band count choices.
/// Those sounds count their bands from one, so two and three bands keep their count on the choice one lower.
/// Their single band played without crossovers and band trims.
/// It becomes two bands with every band trim neutral, which play the same, because neutral bands skip the crossovers.
void migrateOlderSound(plugin_shared::ProcessingSnapshot& sound, const int version)
{
    const auto bandCount = sound.find(BAND_COUNT_ID);
    if (version >= BAND_SOUND_STATE_VERSION || bandCount == sound.end()) {
        return;
    }
    const int savedChoice = static_cast<int>(std::lround(bandCount->second));
    const auto savedBands
        = static_cast<std::size_t>(std::clamp(savedChoice, 0, static_cast<int>(FIRST_LAYOUT_BANDS) - 1)) + 1;
    if (savedBands < MIN_BANDS) {
        for (std::size_t band = 0; band < MAX_BANDS; ++band) {
            sound.insert_or_assign(bandMidParameterId(band), NEUTRAL_TRIM_DB);
            sound.insert_or_assign(bandSideParameterId(band), NEUTRAL_TRIM_DB);
            sound.insert_or_assign(bandWidthParameterId(band), NEUTRAL_BAND_WIDTH);
        }
    }
    bandCount->second = static_cast<float>(std::max(savedBands, MIN_BANDS) - MIN_BANDS);
}

/// Adds one crossover to a layout with a version hint.
void addCrossover(
    juce::AudioProcessorValueTreeState::ParameterLayout& layout,
    const std::size_t crossover,
    const int versionHint
)
{
    layout.add(
        plugin_shared::makeFrequencyParameter(
            crossoverParameterId(crossover),
            CROSSOVER_NAMES.at(crossover),
            DEFAULT_CROSSOVERS.at(crossover),
            versionHint
        )
    );
}

/// Adds the Mid, Side, and Width trims of one band to a layout with a version hint.
void addBandTrims(
    juce::AudioProcessorValueTreeState::ParameterLayout& layout,
    const std::size_t band,
    const int versionHint
)
{
    layout.add(
        plugin_shared::makeGainParameter(
            bandMidParameterId(band),
            bandParameterName(band, "Mid"),
            plugin_shared::GAIN_OFF_DB,
            GAIN_MAX_DB,
            versionHint
        ),
        plugin_shared::makeGainParameter(
            bandSideParameterId(band),
            bandParameterName(band, "Side"),
            plugin_shared::GAIN_OFF_DB,
            GAIN_MAX_DB,
            versionHint
        ),
        plugin_shared::makeWidthParameter(bandWidthParameterId(band), bandParameterName(band, "Width"), versionHint)
    );
}

/// Adds the Solo switch of one band to a layout with a version hint.
void addBandSolo(
    juce::AudioProcessorValueTreeState::ParameterLayout& layout,
    const std::size_t band,
    const int versionHint
)
{
    layout.add(
        plugin_shared::makeBooleanParameter(bandSoloParameterId(band), bandParameterName(band, "Solo"), versionHint)
    );
}

/// Builds MS Control's sound identity.
/// Listen, Bypass, Delta, Mono, and the band solos are audition controls,
/// so A/B, presets, and undo snapshots never recall them.
/// The ids of the parameters that version 3 adds are those of the third crossover and the fourth band's trims.
plugin_shared::SoundSchema makeSoundSchema()
{
    std::vector<juce::String> audition {LISTEN_ID, BYPASS_ID, DELTA_ID, MONO_ID};
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        audition.push_back(bandSoloParameterId(band));
    }
    plugin_shared::SoundSchema schema {
        .pluginIdentity = "com.esgrove.mscontrol",
        .soundStateVersion = SOUND_STATE_VERSION,
        .addedParameters = {
            {.id = PHASE_ID, .neutralValue = 1.0F, .version = PHASE_SOUND_STATE_VERSION},
            {.id = SLOPE_ID, .neutralValue = 0.0F, .version = PHASE_SOUND_STATE_VERSION},
            {
                .id = "crossover3",
                .neutralValue = DEFAULT_CROSSOVERS.back(),
                .version = BAND_SOUND_STATE_VERSION,
            },
            {.id = "band4_mid", .neutralValue = NEUTRAL_TRIM_DB, .version = BAND_SOUND_STATE_VERSION},
            {.id = "band4_side", .neutralValue = NEUTRAL_TRIM_DB, .version = BAND_SOUND_STATE_VERSION},
            {.id = "band4_width", .neutralValue = NEUTRAL_BAND_WIDTH, .version = BAND_SOUND_STATE_VERSION},
        },
        .migrateOlderSound = migrateOlderSound,
        .auditionParameters = audition,
        .presets = {
            .fileTag = "MSControlPreset",
            .productName = "MS Control",
            .libraryFolder = "esgrove/MSControl/Presets",
            .lockName = "com.esgrove.mscontrol.UserPresets.v1",
            .lockFolder = "Library/Caches/com.esgrove.mscontrol",
        },
    };
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        for (const auto& parameterId :
             {swapParameterId(band), invertLeftParameterId(band), invertRightParameterId(band)})
        {
            schema.addedParameters.push_back(
                {.id = parameterId, .neutralValue = 0.0F, .version = ROUTING_SOUND_STATE_VERSION}
            );
        }
    }
    return schema;
}

/// Reads the displays of the scope's grid from their comma-separated names.
/// Each missing or unknown name gives that quadrant its default, and names after the last quadrant are ignored.
std::array<ScopeDisplay, SCOPE_QUADRANT_COUNT> gridDisplaysSetting(const juce::ValueTree& editorState)
{
    const auto names = juce::StringArray::fromTokens(
        editorState.getProperty(SCOPE_GRID_MODES_PROPERTY).toString(), GRID_NAME_SEPARATOR, {}
    );
    auto displays = DEFAULT_SCOPE_GRID_DISPLAYS;
    for (std::size_t quadrant = 0; quadrant < displays.size(); ++quadrant) {
        auto& display = displays.at(quadrant);
        display = namedChoice(names[static_cast<int>(quadrant)], SCOPE_DISPLAY_NAMES, display);
    }
    return displays;
}

/// Returns the comma-separated names that save the displays of the scope's grid.
juce::String gridDisplaysText(const std::array<ScopeDisplay, SCOPE_QUADRANT_COUNT>& displays)
{
    juce::StringArray names;
    for (const auto display : displays) {
        names.add(SCOPE_DISPLAY_NAMES.at(static_cast<std::size_t>(display)));
    }
    return names.joinIntoString(GRID_NAME_SEPARATOR);
}
}  // namespace

/// Returns MS Control's sound identity, built on first use and valid for the whole program.
const plugin_shared::SoundSchema& msControlSoundSchema()
{
    static const plugin_shared::SoundSchema schema {makeSoundSchema()};
    return schema;
}

/// Creates the parameters in their fixed host order: the global strip, the band choice,
/// the two crossovers and the trims of the three bands of the first layout,
/// the utility switches, the output gain, Listen, Bypass, the Phase and Slope of the crossovers,
/// Delta, Mono, and the solos of those three bands, and then the third crossover and the fourth band.
/// Pan law, the band count, Phase, and Slope switch the processing topology, so they are not automatable.
/// The band count offers two to four bands and defaults to two.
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
        plugin_shared::makeChoiceParameter(BAND_COUNT_ID, "Bands", {"2", "3", "4"}, 0, PARAMETER_VERSION, false)
    );
    for (std::size_t crossover = 0; crossover < FIRST_LAYOUT_CROSSOVERS; ++crossover) {
        addCrossover(layout, crossover, PARAMETER_VERSION);
    }
    for (std::size_t band = 0; band < FIRST_LAYOUT_BANDS; ++band) {
        addBandTrims(layout, band, PARAMETER_VERSION);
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
    for (std::size_t band = 0; band < FIRST_LAYOUT_BANDS; ++band) {
        addBandSolo(layout, band, AUDITION_PARAMETER_VERSION);
    }
    for (std::size_t crossover = FIRST_LAYOUT_CROSSOVERS; crossover < CROSSOVER_COUNT; ++crossover) {
        addCrossover(layout, crossover, BAND_PARAMETER_VERSION);
    }
    for (std::size_t band = FIRST_LAYOUT_BANDS; band < MAX_BANDS; ++band) {
        addBandTrims(layout, band, BAND_PARAMETER_VERSION);
        addBandSolo(layout, band, BAND_PARAMETER_VERSION);
    }
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        layout.add(
            plugin_shared::makeBooleanParameter(
                swapParameterId(band), bandParameterName(band, "Swap L/R"), ROUTING_PARAMETER_VERSION
            )
        );
        layout.add(
            plugin_shared::makeBooleanParameter(
                invertLeftParameterId(band), bandParameterName(band, "Invert Left"), ROUTING_PARAMETER_VERSION
            )
        );
        layout.add(
            plugin_shared::makeBooleanParameter(
                invertRightParameterId(band), bandParameterName(band, "Invert Right"), ROUTING_PARAMETER_VERSION
            )
        );
    }
    return layout;
}

/// Returns the stable id of the Swap L/R switch for a zero-based band.
juce::String swapParameterId(const std::size_t band)
{
    return bandParameterId(band, "swap");
}

/// Returns the stable id of the Invert Left switch for a zero-based band.
juce::String invertLeftParameterId(const std::size_t band)
{
    return bandParameterId(band, "invert_left");
}

/// Returns the stable id of the Invert Right switch for a zero-based band.
juce::String invertRightParameterId(const std::size_t band)
{
    return bandParameterId(band, "invert_right");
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
            = std::isfinite(requested.at(crossover)) ? requested.at(crossover) : DEFAULT_CROSSOVERS.at(crossover);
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

/// Returns the id of a crossover, from "crossover1" for the lowest one upwards.
juce::String crossoverParameterId(const std::size_t crossover)
{
    return "crossover" + juce::String(crossover + 1);
}

/// Reads the stereo scope settings of an editor state on the message thread.
/// Every setting falls back to its default on its own, so one corrupt value keeps the others.
ScopeViewSettings scopeViewSettings(const juce::ValueTree& editorState)
{
    const ScopeViewSettings defaults;
    return {
        .gridDisplays = gridDisplaysSetting(editorState),
        .layout = namedSetting(editorState, SCOPE_LAYOUT_PROPERTY, SCOPE_LAYOUT_NAMES, defaults.layout),
        .placement = namedSetting(editorState, SCOPE_PLACEMENT_PROPERTY, SCOPE_PLACEMENT_NAMES, defaults.placement),
        .display = namedSetting(editorState, SCOPE_MODE_PROPERTY, SCOPE_DISPLAY_NAMES, defaults.display),
        .rendering = namedSetting(editorState, SCOPE_RENDERING_PROPERTY, SCOPE_RENDERING_NAMES, defaults.rendering),
        .colours = namedSetting(editorState, SCOPE_COLOURS_PROPERTY, SCOPE_COLOUR_NAMES, defaults.colours),
        .trace = namedSetting(editorState, SCOPE_TRACE_PROPERTY, SCOPE_TRACE_NAMES, defaults.trace),
        .gain = namedSetting(editorState, SCOPE_GAIN_PROPERTY, SCOPE_GAIN_NAMES, defaults.gain),
        .persistenceSeconds = persistenceSetting(editorState, defaults.persistenceSeconds),
        .historySeconds = numberSetting(
            editorState, SCOPE_HISTORY_SECONDS_PROPERTY, plugin_shared::HISTORY_SPAN_CHOICES, defaults.historySeconds
        ),
        .shown = switchSetting(editorState, SHOW_STEREO_SCOPE_PROPERTY),
        .paused = switchSetting(editorState, SCOPE_PAUSED_PROPERTY),
        .framesPerSecondShown = switchSetting(editorState, SHOW_SCOPE_FPS_PROPERTY),
    };
}

/// Reads the window size of an editor state, clamped to the limits of the editor.
WindowSize windowSizeSetting(const juce::ValueTree& editorState)
{
    const WindowSize defaults;
    const int width = editorState.getProperty(WINDOW_WIDTH_PROPERTY, defaults.width);
    const int height = editorState.getProperty(WINDOW_HEIGHT_PROPERTY, defaults.height);
    return {
        .width = std::clamp(width, EDITOR_MIN_WIDTH, EDITOR_MAX_WIDTH),
        .height = std::clamp(height, EDITOR_MIN_HEIGHT, EDITOR_MAX_HEIGHT),
    };
}

/// Replaces the size that older versions save with the window size it stands for,
/// so a project opens as wide as it was, with the open scope that the saved width leaves out.
/// Only those versions save the width of the controls, so its presence tells their states apart.
void migrateWindowSize(juce::ValueTree& editorState)
{
    if (!editorState.hasProperty(LEGACY_WIDTH_PROPERTY)) {
        return;
    }
    const int controls = editorState.getProperty(LEGACY_WIDTH_PROPERTY, LEGACY_DEFAULT_WIDTH);
    const int savedHeight = editorState.getProperty(LEGACY_HEIGHT_PROPERTY, LEGACY_MIN_HEIGHT);
    const int height = std::clamp(savedHeight, LEGACY_MIN_HEIGHT, EDITOR_MIN_HEIGHT);
    const int scope = switchSetting(editorState, SHOW_STEREO_SCOPE_PROPERTY) ? height - LEGACY_SCOPE_INSET : 0;
    storeWindowSize(
        editorState,
        {.width = std::clamp(controls, EDITOR_MIN_WIDTH, LEGACY_MAX_WIDTH) + scope, .height = EDITOR_MIN_HEIGHT}
    );
    editorState.removeProperty(LEGACY_WIDTH_PROPERTY, nullptr);
    editorState.removeProperty(LEGACY_HEIGHT_PROPERTY, nullptr);
}

/// Stores the window size in an editor state.
void storeWindowSize(juce::ValueTree& editorState, const WindowSize size)
{
    editorState.setProperty(WINDOW_WIDTH_PROPERTY, size.width, nullptr);
    editorState.setProperty(WINDOW_HEIGHT_PROPERTY, size.height, nullptr);
}

/// Writes the settings of a new instance's stereo scope into an editor state.
void storeScopeDefaults(juce::ValueTree& editorState)
{
    const ScopeViewSettings defaults;
    const auto nameOf = [](const auto& names, const auto choice) { return names.at(static_cast<std::size_t>(choice)); };
    editorState.setProperty(SHOW_STEREO_SCOPE_PROPERTY, defaults.shown, nullptr);
    editorState.setProperty(SCOPE_PAUSED_PROPERTY, defaults.paused, nullptr);
    editorState.setProperty(SCOPE_LAYOUT_PROPERTY, nameOf(SCOPE_LAYOUT_NAMES, defaults.layout), nullptr);
    editorState.setProperty(SCOPE_PLACEMENT_PROPERTY, nameOf(SCOPE_PLACEMENT_NAMES, defaults.placement), nullptr);
    editorState.setProperty(SCOPE_GRID_MODES_PROPERTY, gridDisplaysText(defaults.gridDisplays), nullptr);
    editorState.setProperty(SCOPE_MODE_PROPERTY, nameOf(SCOPE_DISPLAY_NAMES, defaults.display), nullptr);
    editorState.setProperty(SCOPE_RENDERING_PROPERTY, nameOf(SCOPE_RENDERING_NAMES, defaults.rendering), nullptr);
    editorState.setProperty(SCOPE_COLOURS_PROPERTY, nameOf(SCOPE_COLOUR_NAMES, defaults.colours), nullptr);
    editorState.setProperty(SCOPE_TRACE_PROPERTY, nameOf(SCOPE_TRACE_NAMES, defaults.trace), nullptr);
    editorState.setProperty(SCOPE_PERSISTENCE_PROPERTY, defaults.persistenceSeconds, nullptr);
    editorState.setProperty(SCOPE_GAIN_PROPERTY, nameOf(SCOPE_GAIN_NAMES, defaults.gain), nullptr);
    editorState.setProperty(SCOPE_HISTORY_SECONDS_PROPERTY, defaults.historySeconds, nullptr);
    editorState.setProperty(SHOW_SCOPE_FPS_PROPERTY, defaults.framesPerSecondShown, nullptr);
}

/// Changes the display of one quadrant of the scope's grid and keeps the others.
void storeScopeGridDisplay(juce::ValueTree& editorState, const std::size_t quadrant, const ScopeDisplay display)
{
    auto displays = gridDisplaysSetting(editorState);
    displays.at(quadrant) = display;
    editorState.setProperty(SCOPE_GRID_MODES_PROPERTY, gridDisplaysText(displays), nullptr);
}
}  // namespace esgrove::ms_control
