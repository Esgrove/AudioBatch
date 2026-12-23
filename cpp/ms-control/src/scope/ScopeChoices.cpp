/// Implements the descriptors of the stereo scope's settings, the cycling through their options,
/// and which options the shown displays use.

#include "scope/ScopeChoices.h"

#include "Parameters.h"
#include "plugin-shared/ui/HistorySeries.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "scope/ScopeAnalysis.h"
#include "scope/ScopeSettings.h"

#include <algorithm>
#include <array>
#include <cstddef>
#include <iterator>
#include <span>
#include <vector>

namespace esgrove::ms_control
{
namespace
{
/// Pairs the labels of a setting with its saved names, in the same order.
template<std::size_t Count>
std::vector<plugin_shared::SettingsOption> namedOptions(
    const std::array<const char*, Count>& labels,
    const std::array<const char*, Count>& names
)
{
    std::vector<plugin_shared::SettingsOption> options;
    options.reserve(Count);
    for (std::size_t index = 0; index < Count; ++index) {
        options.push_back({.label = labels.at(index), .value = juce::String(names.at(index))});
    }
    return options;
}

/// Returns one option for each number of seconds. A whole number has no decimal point, such as "1 s" next to "0.6 s".
std::vector<plugin_shared::SettingsOption> secondsOptions(const std::span<const double> values)
{
    std::vector<plugin_shared::SettingsOption> options;
    options.reserve(values.size());
    for (const double seconds : values) {
        const int whole = juce::roundToInt(seconds);
        const auto number = juce::approximatelyEqual(seconds, static_cast<double>(whole)) ? juce::String(whole)
                                                                                          : juce::String(seconds);
        options.push_back({.label = number + " s", .value = seconds});
    }
    return options;
}

/// Returns the index of a number of seconds among the options, which contain every value scopeViewSettings returns.
std::size_t indexOfSeconds(const std::span<const double> values, const double seconds)
{
    const auto matches = [seconds](const double value) { return juce::approximatelyEqual(value, seconds); };
    return static_cast<std::size_t>(std::ranges::distance(values.begin(), std::ranges::find_if(values, matches)));
}
}  // namespace

/// Returns the scope settings in the order of their enums.
/// Reading goes through scopeViewSettings, so a corrupt value selects the same option everywhere.
ScopeChoices scopeChoices()
{
    return {
        .layout = {
            .property = SCOPE_LAYOUT_PROPERTY,
            .caption = "Layout",
            .title = "Scope layout",
            .tooltip = "Shows one display or four at once",
            .options = namedOptions({"Single", "Grid"}, SCOPE_LAYOUT_NAMES),
            .selectedIndex = [](const juce::ValueTree& state) {
                return static_cast<std::size_t>(scopeViewSettings(state).layout);
            },
            .store = {},
        },
        .display = {
            .property = SCOPE_MODE_PROPERTY,
            .caption = "Display",
            .title = "Scope display",
            .tooltip = "What the scope shows",
            .options = namedOptions(
                {"Lissajous", "Polar sample", "Polar level", "Mid/Side history", "Position histogram"},
                SCOPE_DISPLAY_NAMES
            ),
            .selectedIndex = [](const juce::ValueTree& state) {
                return static_cast<std::size_t>(scopeViewSettings(state).display);
            },
            .store = {},
        },
        .rendering = {
            .property = SCOPE_RENDERING_PROPERTY,
            .caption = "Rendering",
            .title = "Scope rendering",
            .tooltip = "Draws the scope as glowing particles or as solid layers of density",
            .options = namedOptions({"Particles", "Solid"}, SCOPE_RENDERING_NAMES),
            .selectedIndex = [](const juce::ValueTree& state) {
                return static_cast<std::size_t>(scopeViewSettings(state).rendering);
            },
            .store = {},
        },
        .colours = {
            .property = SCOPE_COLOURS_PROPERTY,
            .caption = "Colours",
            .title = "Scope colours",
            .tooltip = "Colours the scope by level, by frequency, or by the phase between the channels",
            .options = namedOptions({"Level", "Frequency", "Phase"}, SCOPE_COLOUR_NAMES),
            .selectedIndex = [](const juce::ValueTree& state) {
                return static_cast<std::size_t>(scopeViewSettings(state).colours);
            },
            .store = {},
        },
        .trace = {
            .property = SCOPE_TRACE_PROPERTY,
            .caption = "Trace",
            .title = "Scope trace",
            .tooltip = "Draws the samples of Lissajous and Polar sample as dots or as a connected line",
            .options = namedOptions({"Dots", "Connected"}, SCOPE_TRACE_NAMES),
            .selectedIndex = [](const juce::ValueTree& state) {
                return static_cast<std::size_t>(scopeViewSettings(state).trace);
            },
            .store = {},
        },
        .persistence = {
            .property = SCOPE_PERSISTENCE_PROPERTY,
            .caption = "Persistence",
            .title = "Scope persistence",
            .tooltip = "How long the picture takes to fade. The Mid/Side history does not fade",
            .options = secondsOptions(SCOPE_PERSISTENCE_CHOICES),
            .selectedIndex = [](const juce::ValueTree& state) {
                return indexOfSeconds(SCOPE_PERSISTENCE_CHOICES, scopeViewSettings(state).persistenceSeconds);
            },
            .store = {},
        },
        .gain = {
            .property = SCOPE_GAIN_PROPERTY,
            .caption = "Gain",
            .title = "Scope gain",
            .tooltip = "Enlarges Lissajous and Polar sample. Auto follows the signal level. Display only",
            .options = namedOptions({"Auto", "0 dB", "6 dB", "12 dB", "18 dB", "24 dB"}, SCOPE_GAIN_NAMES),
            .selectedIndex = [](const juce::ValueTree& state) {
                return static_cast<std::size_t>(scopeViewSettings(state).gain);
            },
            .store = {},
        },
        .historySpan = {
            .property = SCOPE_HISTORY_SECONDS_PROPERTY,
            .caption = "History span",
            .title = "Scope history span",
            .tooltip = "How many seconds the Mid/Side history shows",
            .options = secondsOptions(plugin_shared::HISTORY_SPAN_CHOICES),
            .selectedIndex = [](const juce::ValueTree& state) {
                return indexOfSeconds(plugin_shared::HISTORY_SPAN_CHOICES, scopeViewSettings(state).historySeconds);
            },
            .store = {},
        },
    };
}

/// Returns the scope settings that are on or off.
ScopeToggles scopeToggles()
{
    return {
        .shown = {
            .property = SHOW_STEREO_SCOPE_PROPERTY,
            .label = "Show stereo scope",
            .tooltip = "Opens the stereo scope beside the controls",
        },
        .paused = {
            .property = SCOPE_PAUSED_PROPERTY,
            .label = "Pause scope",
            .tooltip = "Stops the picture and its analysis",
        },
        .frameRate = {
            .property = SHOW_SCOPE_FPS_PROPERTY,
            .label = "Show frame rate",
            .tooltip = "Shows the refresh rate of the scope. It does not measure audio performance",
        },
    };
}

/// Returns which options the displays of the current layout use.
UsedScopeOptions usedScopeOptions(const ScopeViewSettings& settings)
{
    std::vector<ScopeDisplay> displays {settings.display};
    if (settings.layout == ScopeLayout::grid) {
        displays.assign(settings.gridDisplays.begin(), settings.gridDisplays.end());
    }
    UsedScopeOptions used;
    for (const auto display : displays) {
        const bool history = display == ScopeDisplay::midSideHistory;
        const bool samples = isSampleDisplay(display);
        used.trace = used.trace || samples;
        used.gain = used.gain || samples;
        used.persistence = used.persistence || !history;
        used.historySpan = used.historySpan || history;
    }
    return used;
}

/// Returns the display setting that applies in the current layout:
/// that of one quadrant in the grid, and the single display otherwise.
plugin_shared::SettingsChoice shownDisplayChoice(const juce::ValueTree& editorState, const std::size_t quadrant)
{
    auto choice = scopeChoices().display;
    if (scopeViewSettings(editorState).layout == ScopeLayout::single) {
        return choice;
    }
    choice.selectedIndex = [quadrant](const juce::ValueTree& state) {
        return static_cast<std::size_t>(scopeViewSettings(state).gridDisplays.at(quadrant));
    };
    choice.store = [quadrant](juce::ValueTree& state, const juce::var& value) {
        for (std::size_t index = 0; index < SCOPE_DISPLAY_NAMES.size(); ++index) {
            if (value.toString() == SCOPE_DISPLAY_NAMES.at(index)) {
                storeScopeGridDisplay(state, quadrant, static_cast<ScopeDisplay>(index));
            }
        }
    };
    return choice;
}

/// Selects the option a number of steps after the selected one, wrapping at both ends.
void cycleSettingsChoice(const plugin_shared::SettingsChoice& choice, juce::ValueTree& editorState, const int step)
{
    const int count = static_cast<int>(choice.options.size());
    const int next = juce::negativeAwareModulo(static_cast<int>(choice.selectedIndex(editorState)) + step, count);
    plugin_shared::applySettingsChoice(choice, editorState, static_cast<std::size_t>(next));
}
}  // namespace esgrove::ms_control
