/// Declares the descriptors of the stereo scope's settings, which its title row, its context menu, and Settings offer,
/// and which of them the shown displays use.

#pragma once

#include "Parameters.h"
#include "plugin-shared/ui/SettingsChoices.h"

#include <juce_data_structures/juce_data_structures.h>

#include <cstddef>

namespace esgrove::ms_control
{
/// The scope settings with a few options each.
struct ScopeChoices final {
    /// One display or the grid.
    plugin_shared::SettingsChoice layout;
    /// Side of the control cards that the scope stands on.
    plugin_shared::SettingsChoice placement;
    /// What the plot shows in the single layout.
    plugin_shared::SettingsChoice display;
    /// Particles or Solid layers.
    plugin_shared::SettingsChoice rendering;
    /// What colours the picture.
    plugin_shared::SettingsChoice colours;
    /// Separate dots or connected samples.
    plugin_shared::SettingsChoice trace;
    /// A few of the times the picture takes to fade, which Settings offers as a slider.
    plugin_shared::SettingsChoice persistence;
    /// Gain of the sample displays.
    plugin_shared::SettingsChoice gain;
    /// Span of the Mid/Side history.
    plugin_shared::SettingsChoice historySpan;
};

/// The scope settings that are on or off.
struct ScopeToggles final {
    /// Whether the scope is open.
    plugin_shared::SettingsToggle shown;
    /// Whether the picture is stopped.
    plugin_shared::SettingsToggle paused;
    /// Whether the scope shows its frame rate.
    plugin_shared::SettingsToggle frameRate;
};

/// Which options have an effect on at least one shown display. The other options affect every display.
struct UsedScopeOptions final {
    /// Trace, which the displays of single samples use.
    bool trace {false};
    /// Persistence, which every display but the history uses.
    bool persistence {false};
    /// Gain, which the displays of single samples use.
    bool gain {false};
    /// History span, which the history uses.
    bool historySpan {false};
};

[[nodiscard]] ScopeChoices scopeChoices();
[[nodiscard]] ScopeToggles scopeToggles();
[[nodiscard]] UsedScopeOptions usedScopeOptions(const ScopeViewSettings& settings);
[[nodiscard]] plugin_shared::SettingsChoice shownDisplayChoice(
    const juce::ValueTree& editorState,
    std::size_t quadrant
);
[[nodiscard]] juce::String scopeDisplayExplanation(ScopeDisplay display);
void cycleSettingsChoice(const plugin_shared::SettingsChoice& choice, juce::ValueTree& editorState, int step);
}  // namespace esgrove::ms_control
