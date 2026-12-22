/// Declares SettingsPanel, the content of MS Control's Settings callout:
/// the processing choices that are set once rather than played, the interface settings both plugins share,
/// and the build information.

#pragma once

#include "shared/state/ParameterHistory.h"
#include "shared/ui/SettingsControls.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_data_structures/juce_data_structures.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <vector>

namespace esgrove::ms_control
{
[[nodiscard]] std::vector<plugin_shared::ProcessingChoice> processingChoices();

/// MS Control's settings.
/// The Processing section holds the Pan law and the crossover Phase and Slope, which edit their parameters with undo.
/// The Interface section holds the theme, the editor scale, and the meter range.
/// The panel has a fixed size, its natural one.
/// The APVTS, the processor-owned history, and the message-thread editor state outlive the panel.
class SettingsPanel final : public juce::Component
{
public:
    SettingsPanel(
        juce::AudioProcessorValueTreeState& parameters,
        plugin_shared::ParameterHistory& history,
        juce::ValueTree& editorState
    );

    void setPanLawActive(bool active);
    void setSlopeActive(bool active);

    void resized() override;

private:
    /// Pan law and the crossover Phase and Slope.
    plugin_shared::ProcessingSettings processingSettings;
    /// Theme, editor scale, and meter range.
    plugin_shared::InterfaceSettings interfaceSettings;
    /// Version, build date, and commit at the bottom of the panel.
    juce::Label buildInfoLabel;
};
}  // namespace esgrove::ms_control
