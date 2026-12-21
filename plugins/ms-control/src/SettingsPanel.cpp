/// Implements MS Control's SettingsPanel: its processing choices, its sections from the shared settings pieces,
/// and their fixed layout.

#include "SettingsPanel.h"

#include "BuildInfo.h"
#include "Parameters.h"
#include "shared/ParameterSupport.h"
#include "shared/state/ParameterHistory.h"
#include "shared/ui/SettingsControls.h"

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
            .tooltip = "Linear-phase crossovers keep every band in phase with a latency of about 90 ms. "
                       "Minimum-phase crossovers have no latency and shift the phase around each crossover",
        },
        {
            .parameterId = plugin_shared::SLOPE_ID,
            .caption = "Slope",
            .title = "Crossover slope",
            .options = {"24 dB/oct", "48 dB/oct"},
            .tooltip = "Slope of the minimum-phase crossovers. Linear-phase crossovers always use one octave",
        },
    };
}
}  // namespace

/// Builds the sections and sizes the panel to hold them without scrolling.
SettingsPanel::SettingsPanel(
    juce::AudioProcessorValueTreeState& parameters,
    plugin_shared::ParameterHistory& history,
    juce::ValueTree& editorState
) :
    processingSettings(parameters, history, processingChoices()),
    interfaceSettings(editorState)
{
    plugin_shared::identifySettingsControl(*this, "settings-panel", "Settings");
    setFocusContainerType(juce::Component::FocusContainerType::keyboardFocusContainer);
    plugin_shared::configureBuildInfoLabel(
        buildInfoLabel, build_info::VERSION, build_info::BUILD_DATE, build_info::COMMIT
    );
    addAndMakeVisible(processingSettings);
    addAndMakeVisible(interfaceSettings);
    addAndMakeVisible(buildInfoLabel);
    setSize(
        plugin_shared::SETTINGS_PANEL_WIDTH,
        TOP_INSET + processingSettings.naturalHeight() + plugin_shared::SETTINGS_SECTION_TOP_GAP
            + plugin_shared::INTERFACE_SETTINGS_HEIGHT + plugin_shared::SETTINGS_FOOTER_GAP
            + plugin_shared::SETTINGS_BUILD_INFO_HEIGHT + plugin_shared::SETTINGS_MARGIN
    );
}

/// Shows whether the Pan law has an effect, which it has only with a stereo output.
void SettingsPanel::setPanLawActive(const bool active)
{
    processingSettings.setChoiceActive(PAN_LAW_ID, active);
}

/// Shows whether Slope has an effect, which it has only for minimum-phase crossovers between two or three bands.
void SettingsPanel::setSlopeActive(const bool active)
{
    processingSettings.setChoiceActive(plugin_shared::SLOPE_ID, active);
}

/// Stacks the Processing section, the Interface section, and the build information from the top.
void SettingsPanel::resized()
{
    auto area = getLocalBounds().reduced(plugin_shared::SETTINGS_MARGIN, 0);
    area.removeFromTop(TOP_INSET);
    processingSettings.setBounds(area.removeFromTop(processingSettings.naturalHeight()));
    area.removeFromTop(plugin_shared::SETTINGS_SECTION_TOP_GAP);
    interfaceSettings.setBounds(area.removeFromTop(plugin_shared::INTERFACE_SETTINGS_HEIGHT));
    area.removeFromTop(plugin_shared::SETTINGS_FOOTER_GAP);
    buildInfoLabel.setBounds(area.removeFromTop(plugin_shared::SETTINGS_BUILD_INFO_HEIGHT));
}
}  // namespace esgrove::ms_control
