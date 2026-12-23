/// Declares the descriptors of the stereo scope's settings, which its title row and its display list offer.

#pragma once

#include "shared/ui/SettingsChoices.h"

#include <juce_data_structures/juce_data_structures.h>

namespace esgrove::ms_control
{
/// The scope settings with a few options each.
struct ScopeChoices final {
    /// What the plot shows.
    plugin_shared::SettingsChoice display;
    /// Particles or Solid layers.
    plugin_shared::SettingsChoice rendering;
    /// What colours the picture.
    plugin_shared::SettingsChoice colours;
};

[[nodiscard]] ScopeChoices scopeChoices();
void cycleSettingsChoice(const plugin_shared::SettingsChoice& choice, juce::ValueTree& editorState, int step);
}  // namespace esgrove::ms_control
