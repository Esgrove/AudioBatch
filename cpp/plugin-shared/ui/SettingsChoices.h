/// Declares how the plugins describe each editor setting once, for the Settings panels and any other view of it:
/// SettingsChoice, a setting with a few options, SettingsToggle, an on or off setting,
/// and InterfaceChoices, the theme, editor scale, and meter range that both plugins offer.
/// None of them is a sound parameter. A choice that edits a parameter is a ProcessingChoice.

#pragma once

#include <juce_core/juce_core.h>
#include <juce_data_structures/juce_data_structures.h>

#include <cstddef>
#include <functional>
#include <span>
#include <vector>

namespace esgrove::plugin_shared
{
/// One option of a SettingsChoice.
struct SettingsOption {
    /// Text of the option.
    juce::String label;
    /// Value the option stores.
    juce::var value;
};

/// One editor setting with a few options.
/// selectedIndex reads it and applySettingsChoice writes it, both on the message thread.
struct SettingsChoice {
    /// Editor state property of the setting, which is also the stable component id of its control.
    /// The theme lives in the shared preference instead, so its property is only the id.
    juce::String property;
    /// Caption before the options.
    juce::String caption;
    /// Complete accessible name of the setting.
    juce::String title;
    /// Tooltip of the options.
    juce::String tooltip;
    /// The options in the order they are offered.
    std::vector<SettingsOption> options;
    /// Returns the index of the selected option for an editor state.
    /// A missing or unknown stored value selects the option of the setting's fallback.
    std::function<std::size_t(const juce::ValueTree&)> selectedIndex;
    /// Stores an option's value for a setting that takes more than a plain property write.
    /// Empty for a setting that writes its property.
    std::function<void(juce::ValueTree&, const juce::var&)> store;
};

/// One editor setting that is on or off, stored as a boolean property.
struct SettingsToggle {
    /// Editor state property of the setting, which is also the stable component id of its control.
    juce::String property;
    /// Text of the toggle, which is also its accessible name.
    juce::String label;
    /// Tooltip of the toggle.
    juce::String tooltip;
};

/// The editor settings both plugins offer in their Interface section.
struct InterfaceChoices {
    /// Dark or light theme of every editor of both plugins.
    SettingsChoice theme;
    /// Editor scale of this instance.
    SettingsChoice editorScale;
    /// Level at the bottom of the peak meters of this instance.
    SettingsChoice meterBottom;
    /// Level at the top of the peak meters of this instance.
    SettingsChoice meterTop;
};

[[nodiscard]] InterfaceChoices interfaceChoices();
[[nodiscard]] std::vector<SettingsOption> numberOptions(std::span<const double> values, const juce::String& unit);
[[nodiscard]] SettingsChoice presetValueChoice(
    const char* property,
    const juce::String& title,
    std::span<const double> values,
    const juce::String& unit,
    double defaultValue
);
[[nodiscard]] juce::StringArray settingsOptionLabels(const SettingsChoice& choice);
[[nodiscard]] bool settingsToggleState(const SettingsToggle& toggle, const juce::ValueTree& editorState);
void applySettingsChoice(const SettingsChoice& choice, juce::ValueTree& editorState, std::size_t index);
void applySettingsToggle(const SettingsToggle& toggle, juce::ValueTree& editorState, bool enabled);
}  // namespace esgrove::plugin_shared
