/// Declares the descriptors of the stereo scope's settings, which its title row and its display list offer.

#pragma once

#include "shared/ui/SettingsChoices.h"

#include <juce_data_structures/juce_data_structures.h>

#include <cstddef>

namespace esgrove::ms_control
{
/// The scope settings with a few options each.
struct ScopeChoices final {
    /// One display or the grid.
    plugin_shared::SettingsChoice layout;
    /// What the plot shows in the single layout.
    plugin_shared::SettingsChoice display;
    /// Particles or Solid layers.
    plugin_shared::SettingsChoice rendering;
    /// What colours the picture.
    plugin_shared::SettingsChoice colours;
};

[[nodiscard]] ScopeChoices scopeChoices();
[[nodiscard]] plugin_shared::SettingsChoice shownDisplayChoice(
    const juce::ValueTree& editorState,
    std::size_t quadrant
);
void cycleSettingsChoice(const plugin_shared::SettingsChoice& choice, juce::ValueTree& editorState, int step);
}  // namespace esgrove::ms_control
