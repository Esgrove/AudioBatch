/// Implements ScopeSettingsSection: its rows, their binding to the editor state, and the dimming of unused options.

#include "scope/ScopeSettingsSection.h"

#include "Parameters.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "plugin-shared/ui/SettingsControls.h"
#include "scope/ScopeChoices.h"

#include <juce_data_structures/juce_data_structures.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <array>
#include <utility>

namespace esgrove::ms_control
{
/// Creates the controls and shows the current settings.
ScopeSettingsSection::ScopeSettingsSection(juce::ValueTree& editorState) : state(editorState)
{
    plugin_shared::configureSettingsLabel(headingLabel, "Stereo scope", plugin_shared::SettingsLabelStyle::heading);
    addAndMakeVisible(headingLabel);
    addToggle(showButton, toggles.shown);
    addChoice(layoutLabel, layoutChoice, choices.layout);
    addChoice(placementLabel, placementChoice, choices.placement);
    addChoice(renderingLabel, renderingChoice, choices.rendering);
    addChoice(coloursLabel, coloursChoice, choices.colours);
    addChoice(traceLabel, traceChoice, choices.trace);
    addPersistence();
    addChoice(gainLabel, gainChoice, choices.gain);
    addChoice(historySpanLabel, historySpanChoice, choices.historySpan);
    addToggle(pauseButton, toggles.paused);
    addToggle(frameRateButton, toggles.frameRate);
    syncControls();
    state.addListener(this);
    setSize(plugin_shared::SETTINGS_PANEL_WIDTH, SCOPE_SETTINGS_HEIGHT);
}

/// Detaches the message-thread listener and the slider's callbacks before the controls are destroyed.
ScopeSettingsSection::~ScopeSettingsSection()
{
    state.removeListener(this);
    persistenceSlider.onValueChange = nullptr;
    persistenceSlider.valueFromTextFunction = nullptr;
}

/// Lays out one row for each setting in the order of the scope's context menu, after the toggle that opens the scope.
void ScopeSettingsSection::resized()
{
    auto area = getLocalBounds();
    headingLabel.setBounds(area.removeFromTop(plugin_shared::SETTINGS_SECTION_HEIGHT));
    area.removeFromTop(plugin_shared::SETTINGS_SECTION_BOTTOM_GAP);
    showButton.setBounds(area.removeFromTop(plugin_shared::SETTINGS_ROW_HEIGHT));
    for (const auto& [label, control] :
         std::array {
             std::pair<juce::Label*, juce::Component*> {&layoutLabel, &layoutChoice},
             std::pair<juce::Label*, juce::Component*> {&placementLabel, &placementChoice},
             std::pair<juce::Label*, juce::Component*> {&renderingLabel, &renderingChoice},
             std::pair<juce::Label*, juce::Component*> {&coloursLabel, &coloursChoice},
             std::pair<juce::Label*, juce::Component*> {&traceLabel, &traceChoice},
             std::pair<juce::Label*, juce::Component*> {&persistenceLabel, &persistenceSlider},
             std::pair<juce::Label*, juce::Component*> {&gainLabel, &gainChoice},
             std::pair<juce::Label*, juce::Component*> {&historySpanLabel, &historySpanChoice},
         })
    {
        auto row = area.removeFromTop(plugin_shared::SETTINGS_ROW_HEIGHT).reduced(0, 2);
        label->setBounds(row.removeFromLeft(plugin_shared::SETTINGS_CHOICE_LABEL_WIDTH));
        control->setBounds(row);
    }
    plugin_shared::alignRadioColumns({layoutChoice, renderingChoice, coloursChoice, traceChoice});
    pauseButton.setBounds(area.removeFromTop(plugin_shared::SETTINGS_ROW_HEIGHT));
    frameRateButton.setBounds(area.removeFromTop(plugin_shared::SETTINGS_ROW_HEIGHT));
}

/// Adds a row with a list of options.
void ScopeSettingsSection::addChoice(
    juce::Label& label,
    juce::ComboBox& control,
    const plugin_shared::SettingsChoice& choice
)
{
    plugin_shared::configureSettingsLabel(label, choice.caption, plugin_shared::SettingsLabelStyle::rowCaption);
    plugin_shared::configureSettingsChoice(control, choice, state);
    addAndMakeVisible(label);
    addAndMakeVisible(control);
}

/// Adds a row with all options side by side.
void ScopeSettingsSection::addChoice(
    juce::Label& label,
    plugin_shared::RadioChoice& control,
    const plugin_shared::SettingsChoice& choice
)
{
    plugin_shared::configureSettingsLabel(label, choice.caption, plugin_shared::SettingsLabelStyle::rowCaption);
    plugin_shared::configureSettingsChoice(control, choice, state);
    addAndMakeVisible(label);
    addAndMakeVisible(control);
}

/// Adds the row with the Persistence slider, which writes the setting it shows.
void ScopeSettingsSection::addPersistence()
{
    const auto& choice = choices.persistence;
    plugin_shared::configureSettingsLabel(
        persistenceLabel, choice.caption, plugin_shared::SettingsLabelStyle::rowCaption
    );
    plugin_shared::configurePersistenceSlider(persistenceSlider);
    plugin_shared::identifySettingsControl(persistenceSlider, choice.property, choice.title);
    persistenceSlider.setTooltip(choice.tooltip);
    persistenceSlider.onValueChange
        = [this] { state.setProperty(SCOPE_PERSISTENCE_PROPERTY, persistenceSlider.getValue(), nullptr); };
    addAndMakeVisible(persistenceLabel);
    addAndMakeVisible(persistenceSlider);
}

/// Adds a row with a switch.
void ScopeSettingsSection::addToggle(juce::ToggleButton& control, const plugin_shared::SettingsToggle& toggle)
{
    control.setButtonText(toggle.label);
    plugin_shared::identifySettingsControl(control, toggle.property, toggle.label);
    control.setTooltip(toggle.tooltip);
    control.setClickingTogglesState(true);
    control.onClick
        = [this, &control, &toggle] { plugin_shared::applySettingsToggle(toggle, state, control.getToggleState()); };
    addAndMakeVisible(control);
}

/// Shows the settings of the editor state, and dims the options that no shown display uses.
void ScopeSettingsSection::syncControls()
{
    const auto select = [this](juce::ComboBox& control, const plugin_shared::SettingsChoice& choice) {
        control.setSelectedId(static_cast<int>(choice.selectedIndex(state)) + 1, juce::dontSendNotification);
    };
    layoutChoice.setSelectedIndex(choices.layout.selectedIndex(state), juce::dontSendNotification);
    renderingChoice.setSelectedIndex(choices.rendering.selectedIndex(state), juce::dontSendNotification);
    coloursChoice.setSelectedIndex(choices.colours.selectedIndex(state), juce::dontSendNotification);
    traceChoice.setSelectedIndex(choices.trace.selectedIndex(state), juce::dontSendNotification);
    select(placementChoice, choices.placement);
    select(gainChoice, choices.gain);
    select(historySpanChoice, choices.historySpan);

    const auto settings = scopeViewSettings(state);
    persistenceSlider.setValue(settings.persistenceSeconds, juce::dontSendNotification);
    showButton.setToggleState(settings.shown, juce::dontSendNotification);
    pauseButton.setToggleState(settings.paused, juce::dontSendNotification);
    frameRateButton.setToggleState(settings.framesPerSecondShown, juce::dontSendNotification);

    const auto used = usedScopeOptions(settings);
    plugin_shared::setSettingsRowActive(traceLabel, traceChoice, used.trace);
    plugin_shared::setSettingsRowActive(persistenceLabel, persistenceSlider, used.persistence);
    plugin_shared::setSettingsRowActive(gainLabel, gainChoice, used.gain);
    plugin_shared::setSettingsRowActive(historySpanLabel, historySpanChoice, used.historySpan);
}

/// Follows a change of a scope setting from the scope, its context menu, or a host restore.
void ScopeSettingsSection::valueTreePropertyChanged(juce::ValueTree& /*tree*/, const juce::Identifier& property)
{
    if (std::ranges::any_of(
            SCOPE_PROPERTIES,
            [&property](const char* scopeProperty) { return property == juce::Identifier(scopeProperty); }
        ))
    {
        syncControls();
    }
}
}  // namespace esgrove::ms_control
