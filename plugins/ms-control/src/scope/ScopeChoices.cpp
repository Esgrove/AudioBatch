/// Implements the descriptors of the stereo scope's settings and the cycling through their options.

#include "scope/ScopeChoices.h"

#include "Parameters.h"
#include "shared/ui/SettingsChoices.h"

#include <array>
#include <cstddef>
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
}  // namespace

/// Returns the scope settings in the order of their enums.
/// Reading goes through scopeViewSettings, so a corrupt value selects the same option everywhere.
ScopeChoices scopeChoices()
{
    return {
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
    };
}

/// Selects the option a number of steps after the selected one, wrapping at both ends.
void cycleSettingsChoice(const plugin_shared::SettingsChoice& choice, juce::ValueTree& editorState, const int step)
{
    const int count = static_cast<int>(choice.options.size());
    const int next = juce::negativeAwareModulo(static_cast<int>(choice.selectedIndex(editorState)) + step, count);
    plugin_shared::applySettingsChoice(choice, editorState, static_cast<std::size_t>(next));
}
}  // namespace esgrove::ms_control
