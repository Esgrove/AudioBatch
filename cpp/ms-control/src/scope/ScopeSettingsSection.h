/// Declares ScopeSettingsSection, the Stereo scope section of MS Control's Settings.

#pragma once

#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "plugin-shared/ui/SettingsControls.h"
#include "scope/ScopeChoices.h"

#include <juce_data_structures/juce_data_structures.h>
#include <juce_gui_basics/juce_gui_basics.h>

namespace esgrove::ms_control
{
/// Rows of the section below its heading: seven choices, one slider, and three toggles.
constexpr int SCOPE_SETTINGS_ROWS {11};
/// Height of the section, its heading and rows, in pixels. It does not depend on the width.
constexpr int SCOPE_SETTINGS_HEIGHT {
    plugin_shared::SETTINGS_SECTION_HEIGHT + plugin_shared::SETTINGS_SECTION_BOTTOM_GAP
        + plugin_shared::SETTINGS_ROW_HEIGHT * SCOPE_SETTINGS_ROWS,
};

/// The scope settings that the scope's context menu also offers, apart from the display.
/// Every control writes the editor state and follows it, outside sound snapshots, A/B, presets, and undo.
/// An option without an effect on any shown display is dimmed and stays editable.
/// The caller owns the message-thread editor state for the lifetime of the section.
class ScopeSettingsSection final : public juce::Component, private juce::ValueTree::Listener
{
public:
    explicit ScopeSettingsSection(juce::ValueTree& editorState);

    ~ScopeSettingsSection() override;

    ScopeSettingsSection(const ScopeSettingsSection&) = delete;
    ScopeSettingsSection(ScopeSettingsSection&&) = delete;
    ScopeSettingsSection& operator=(const ScopeSettingsSection&) = delete;
    ScopeSettingsSection& operator=(ScopeSettingsSection&&) = delete;

    void resized() override;

private:
    void addChoice(juce::Label& label, juce::ComboBox& control, const plugin_shared::SettingsChoice& choice);
    void addChoice(
        juce::Label& label,
        plugin_shared::RadioChoice& control,
        const plugin_shared::SettingsChoice& choice
    );
    void addPersistence();
    void addToggle(juce::ToggleButton& control, const plugin_shared::SettingsToggle& toggle);
    void syncControls();

    void valueTreePropertyChanged(juce::ValueTree& tree, const juce::Identifier& property) override;

    /// Processor-owned message-thread settings tree, which outlives the section and its controls.
    juce::ValueTree& state;
    /// The settings with a few options, which the choices below offer.
    const ScopeChoices choices {scopeChoices()};
    /// The settings that are on or off, which the toggles below offer.
    const ScopeToggles toggles {scopeToggles()};

    /// Section heading.
    juce::Label headingLabel;
    /// Colours choice caption.
    juce::Label coloursLabel;
    /// Gain choice caption.
    juce::Label gainLabel;
    /// History span choice caption.
    juce::Label historySpanLabel;
    /// Layout choice caption.
    juce::Label layoutLabel;
    /// Persistence choice caption.
    juce::Label persistenceLabel;
    /// Placement choice caption.
    juce::Label placementLabel;
    /// Rendering choice caption.
    juce::Label renderingLabel;
    /// Trace choice caption.
    juce::Label traceLabel;

    /// Selects the gain of the sample displays.
    juce::ComboBox gainChoice;
    /// Selects the span of the Mid/Side history.
    juce::ComboBox historySpanChoice;
    /// Selects the side of the controls that the scope stands on.
    juce::ComboBox placementChoice;

    /// Sets how long the picture takes to fade.
    plugin_shared::ControlSlider persistenceSlider;

    /// Opens and closes the scope.
    juce::ToggleButton showButton;
    /// Stops the picture.
    juce::ToggleButton pauseButton;
    /// Shows the frame rate in the scope.
    juce::ToggleButton frameRateButton;

    /// Selects what colours the picture.
    plugin_shared::RadioChoice coloursChoice {plugin_shared::settingsOptionLabels(choices.colours)};
    /// Selects one display or the grid.
    plugin_shared::RadioChoice layoutChoice {plugin_shared::settingsOptionLabels(choices.layout)};
    /// Selects particles or solid layers.
    plugin_shared::RadioChoice renderingChoice {plugin_shared::settingsOptionLabels(choices.rendering)};
    /// Selects dots or connected samples.
    plugin_shared::RadioChoice traceChoice {plugin_shared::settingsOptionLabels(choices.trace)};
};
}  // namespace esgrove::ms_control
