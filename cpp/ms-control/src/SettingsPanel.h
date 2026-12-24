/// Declares SettingsPanel, the content of MS Control's Settings callout:
/// the processing choices that are set once rather than played, the stereo scope,
/// the interface settings of both plugins, the user guide, and the build information.

#pragma once

#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/ui/BuildInfoButton.h"
#include "plugin-shared/ui/SettingsControls.h"
#include "plugin-shared/ui/UserGuide.h"
#include "scope/ScopeSettingsSection.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_data_structures/juce_data_structures.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <vector>

namespace esgrove::ms_control
{
[[nodiscard]] std::vector<plugin_shared::ProcessingChoice> processingChoices();

/// MS Control's settings.
/// The Processing section holds the Pan law and the crossover Phase and Slope, which edit their parameters with undo.
/// The Stereo scope section holds the options of the scope's context menu except its display.
/// The Interface section holds the theme, the editor scale, and the meter range.
/// The panel scrolls when its owner gives it less than its natural height,
/// and keeps the control with the keyboard focus in view.
/// The APVTS, the processor-owned history, and the message-thread editor state outlive the panel.
class SettingsPanel final : public juce::Component, private juce::FocusChangeListener
{
public:
    SettingsPanel(
        juce::AudioProcessorValueTreeState& parameters,
        plugin_shared::ParameterHistory& history,
        juce::ValueTree& editorState
    );

    ~SettingsPanel() override;

    SettingsPanel(const SettingsPanel&) = delete;
    SettingsPanel(SettingsPanel&&) = delete;
    SettingsPanel& operator=(const SettingsPanel&) = delete;
    SettingsPanel& operator=(SettingsPanel&&) = delete;

    [[nodiscard]] int getNaturalHeight() const;

    void setPanLawActive(bool active);
    void setScrollPosition(int position);
    void setSlopeActive(bool active);

    void resized() override;

private:
    void globalFocusChanged(juce::Component* focusedComponent) override;

    /// Holds the sections. It must outlive the viewport, which refers to it.
    juce::Component content;
    /// Scrolls the content.
    juce::Viewport viewport;
    /// Pan law and the crossover Phase and Slope.
    plugin_shared::ProcessingSettings processingSettings;
    /// Options of the stereo scope.
    ScopeSettingsSection scopeSettings;
    /// Theme, editor scale, and meter range.
    plugin_shared::InterfaceSettings interfaceSettings;
    /// Opens the user guide in the browser.
    plugin_shared::UserGuideButton userGuideButton;
    /// Version, build date, and commit at the bottom of the panel.
    plugin_shared::BuildInfoButton buildInfoButton;
};
}  // namespace esgrove::ms_control
