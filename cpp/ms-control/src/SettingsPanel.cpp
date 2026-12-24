/// Implements MS Control's SettingsPanel: its processing choices, its sections from the shared settings pieces,
/// and their layout in a scrolling view.

#include "SettingsPanel.h"

#include "BuildInfo.h"
#include "MSControlGuide.h"
#include "Parameters.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/ui/Explanations.h"
#include "plugin-shared/ui/SettingsControls.h"
#include "plugin-shared/ui/UserGuide.h"
#include "scope/ScopeSettingsSection.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_data_structures/juce_data_structures.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <vector>

namespace esgrove::ms_control
{
namespace
{
/// Space above the first section, in pixels.
constexpr int TOP_INSET {4};
/// Height of the user guide button with the gap above it, or nothing where the plugin cannot open its guide.
constexpr int USER_GUIDE_HEIGHT {
    plugin_shared::USER_GUIDE_AVAILABLE ? plugin_shared::SETTINGS_FOOTER_GAP + plugin_shared::SETTINGS_ROW_HEIGHT : 0,
};
}  // namespace

/// Returns the choices of the Processing section: the Pan law, then the Phase and Slope of the crossovers.
std::vector<plugin_shared::ProcessingChoice> processingChoices()
{
    return {
        {
            .parameterId = PAN_LAW_ID,
            .caption = "Pan law",
            .title = "Pan law",
            .options = {"Transfer", "Balance"},
            .tooltip = "Transfer moves signal into the receiving channel. Balance only attenuates the other channel",
        },
        {
            .parameterId = plugin_shared::PHASE_ID,
            .caption = "Phase",
            .title = "Crossover phase",
            .options = {"Linear", "Minimum"},
            .tooltip = plugin_shared::explanation::CROSSOVER_PHASE,
        },
        {
            .parameterId = plugin_shared::SLOPE_ID,
            .caption = "Slope",
            .title = "Crossover slope",
            .options = {"24 dB/oct", "48 dB/oct"},
            .tooltip = plugin_shared::explanation::CROSSOVER_SLOPE,
        },
    };
}

/// Builds the sections and sizes the panel to its natural height, which its owner can then reduce.
SettingsPanel::SettingsPanel(
    juce::AudioProcessorValueTreeState& parameters,
    plugin_shared::ParameterHistory& history,
    juce::ValueTree& editorState
) :
    processingSettings(parameters, history, processingChoices()),
    scopeSettings(editorState),
    interfaceSettings(editorState),
    userGuideButton(userGuide()),
    buildInfoButton(JucePlugin_Name, build_info::VERSION, build_info::BUILD_DATE, build_info::COMMIT)
{
    plugin_shared::identifySettingsControl(*this, "settings-panel", "Settings");
    setFocusContainerType(juce::Component::FocusContainerType::keyboardFocusContainer);
    plugin_shared::identifySettingsControl(viewport, "settings-viewport", "Scrollable settings");
    viewport.setViewedComponent(&content, false);
    viewport.setScrollBarsShown(true, false);
    viewport.setScrollOnDragMode(juce::Viewport::ScrollOnDragMode::never);
    addAndMakeVisible(viewport);
    content.addAndMakeVisible(processingSettings);
    content.addAndMakeVisible(scopeSettings);
    content.addAndMakeVisible(interfaceSettings);
    content.addChildComponent(userGuideButton);
    userGuideButton.setVisible(plugin_shared::USER_GUIDE_AVAILABLE);
    content.addAndMakeVisible(buildInfoButton);
    juce::Desktop::getInstance().addFocusChangeListener(this);
    setSize(plugin_shared::SETTINGS_PANEL_WIDTH, getNaturalHeight());
}

/// Detaches the message-thread listener before the content is destroyed.
SettingsPanel::~SettingsPanel()
{
    juce::Desktop::getInstance().removeFocusChangeListener(this);
}

/// Returns the height that shows every section without scrolling.
int SettingsPanel::getNaturalHeight() const
{
    return TOP_INSET + processingSettings.naturalHeight() + plugin_shared::SETTINGS_SECTION_TOP_GAP
        + SCOPE_SETTINGS_HEIGHT + plugin_shared::SETTINGS_SECTION_TOP_GAP + plugin_shared::INTERFACE_SETTINGS_HEIGHT
        + USER_GUIDE_HEIGHT + plugin_shared::SETTINGS_FOOTER_GAP + plugin_shared::SETTINGS_BUILD_INFO_HEIGHT
        + plugin_shared::SETTINGS_MARGIN;
}

/// Shows whether the Pan law has an effect, which it has only with a stereo output.
void SettingsPanel::setPanLawActive(const bool active)
{
    processingSettings.setChoiceActive(PAN_LAW_ID, active);
}

/// Scrolls the panel to a position in pixels, or as near to it as the content allows.
void SettingsPanel::setScrollPosition(const int position)
{
    viewport.setViewPosition(0, position);
}

/// Shows whether Slope has an effect, which it has only for minimum-phase crossovers.
void SettingsPanel::setSlopeActive(const bool active)
{
    processingSettings.setChoiceActive(plugin_shared::SLOPE_ID, active);
}

/// Stacks the sections and the build information in the content, beside the scroll bar when there is one.
void SettingsPanel::resized()
{
    viewport.setBounds(getLocalBounds());
    // The height decides whether the scroll bar takes a part of the width.
    content.setSize(getWidth(), getNaturalHeight());
    content.setSize(viewport.getViewWidth(), getNaturalHeight());
    auto area = content.getLocalBounds().reduced(plugin_shared::SETTINGS_MARGIN, 0);
    area.removeFromTop(TOP_INSET);
    processingSettings.setBounds(area.removeFromTop(processingSettings.naturalHeight()));
    area.removeFromTop(plugin_shared::SETTINGS_SECTION_TOP_GAP);
    scopeSettings.setBounds(area.removeFromTop(SCOPE_SETTINGS_HEIGHT));
    area.removeFromTop(plugin_shared::SETTINGS_SECTION_TOP_GAP);
    interfaceSettings.setBounds(area.removeFromTop(plugin_shared::INTERFACE_SETTINGS_HEIGHT));
    if constexpr (plugin_shared::USER_GUIDE_AVAILABLE) {
        area.removeFromTop(plugin_shared::SETTINGS_FOOTER_GAP);
        userGuideButton.setBounds(area.removeFromTop(plugin_shared::SETTINGS_ROW_HEIGHT));
    }
    area.removeFromTop(plugin_shared::SETTINGS_FOOTER_GAP);
    buildInfoButton.setBounds(area.removeFromTop(plugin_shared::SETTINGS_BUILD_INFO_HEIGHT));
}

/// Scrolls to the control that takes the keyboard focus.
void SettingsPanel::globalFocusChanged(juce::Component* focusedComponent)
{
    if (focusedComponent != nullptr && content.isParentOf(focusedComponent)) {
        plugin_shared::revealSettingsControl(viewport, *focusedComponent);
    }
}
}  // namespace esgrove::ms_control
