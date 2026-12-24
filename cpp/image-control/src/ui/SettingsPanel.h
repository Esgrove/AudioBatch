/// Declares SettingsPanel, the bounded, scrollable settings panel.
/// Its Processing section edits the crossover phase and slope parameters with undo.
/// Every other control binds only to editor settings and never changes sound parameters or presets.

#pragma once

#include "plugin-shared/ui/BuildInfoButton.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/SettingsControls.h"
#include "plugin-shared/ui/UserGuide.h"
#include "ui/KeyboardShortcutsPanel.h"
#include "ui/SettingsChoices.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <optional>

namespace esgrove::plugin_shared
{
class ParameterHistory;
}  // namespace esgrove::plugin_shared

namespace esgrove::image_control
{
/// Groups the crossover processing choices, appearance, stereo display mapping, correlation, display behavior,
/// and the interface settings. The APVTS and the processor-owned history outlive the panel.
/// The caller owns the message-thread editor state for the lifetime of the panel.
class SettingsPanel final : public juce::Component, private juce::FocusChangeListener, private juce::ValueTree::Listener
{
public:
    SettingsPanel(
        juce::AudioProcessorValueTreeState& parameters,
        plugin_shared::ParameterHistory& history,
        juce::ValueTree& editorState,
        std::optional<int> maximumHeight = std::nullopt
    );

    ~SettingsPanel() override;

    SettingsPanel(const SettingsPanel&) = delete;
    SettingsPanel(SettingsPanel&&) = delete;
    SettingsPanel& operator=(const SettingsPanel&) = delete;
    SettingsPanel& operator=(SettingsPanel&&) = delete;

    [[nodiscard]] int getNaturalHeight() const;

    void resetDisplayAppearance();
    void setSlopeActive(bool active);
    void showKeyboardShortcuts();
    void showPreferences();

    bool keyPressed(const juce::KeyPress& key) override;
    void paint(juce::Graphics& graphics) override;
    void resized() override;

private:
    void layoutPreferences(int width);
    void syncChoices();

    void globalFocusChanged(juce::Component* focusedComponent) override;
    void valueTreePropertyChanged(juce::ValueTree& tree, const juce::Identifier& property) override;

    /// Processor-owned message-thread settings tree, which outlives the panel and its bound controls.
    juce::ValueTree& state;
    /// The display settings with a few options, which the choices below offer.
    const DisplayChoices choices {displayChoices()};
    /// Content must outlive the non-owning viewport, and controls detach before both are destroyed.
    juce::Component content;
    /// Scrollable viewport containing the preference controls.
    juce::Viewport viewport;
    /// Phase and slope of the crossovers, bound to their parameters with undo. A child of the content.
    plugin_shared::ProcessingSettings processingSettings;
    /// Theme, editor scale, and meter range, which MS Control's settings show too. A child of the content.
    plugin_shared::InterfaceSettings interfaceSettings;

    /// Appearance section heading.
    juce::Label appearanceLabel;
    /// Footer with the plugin version, build date, and commit.
    plugin_shared::BuildInfoButton buildInfoButton;
    /// Colour choice caption.
    juce::Label colourLabel;
    /// Contrast slider caption.
    juce::Label contrastLabel;
    /// Correlation section heading.
    juce::Label correlationLabel;
    /// Display behavior section heading.
    juce::Label displayLabel;
    /// Frequency-scale choice caption.
    juce::Label frequencyLabel;
    /// History span choice caption.
    juce::Label historySpanLabel;
    /// History traces choice caption.
    juce::Label historyTracesLabel;
    /// Position profile range choice caption.
    juce::Label positionProfileRangeLabel;
    /// Pan-edge slider caption.
    juce::Label panEdgeLabel;
    /// Pan-midpoint slider caption.
    juce::Label panMidpointLabel;
    /// Shared persistence slider caption.
    juce::Label persistenceLabel;
    /// Rendering-mode choice caption.
    juce::Label renderingLabel;
    /// Stereo-position section heading.
    juce::Label stereoPositionLabel;
    /// Selects the span of the history graphs.
    juce::ComboBox historySpanChoice;
    /// Selects the level range of the position profile.
    juce::ComboBox positionProfileRangeChoice;

    /// Selects frequency or phase-coherence colours.
    plugin_shared::RadioChoice colourChoice {plugin_shared::settingsOptionLabels(choices.colour)};
    /// Selects logarithmic or mel frequency spacing.
    plugin_shared::RadioChoice frequencyChoice {plugin_shared::settingsOptionLabels(choices.frequencyScale)};
    /// Selects whether the history graphs plot correlation, measured width, or both.
    plugin_shared::RadioChoice historyTracesChoice {plugin_shared::settingsOptionLabels(choices.historyTraces)};
    /// Selects particles or solid-layer rendering.
    plugin_shared::RadioChoice renderingChoice {plugin_shared::settingsOptionLabels(choices.rendering)};

    /// Spectrogram contrast slider.
    plugin_shared::ControlSlider contrastSlider;
    /// Stereo display edge slider.
    plugin_shared::ControlSlider panEdgeSlider;
    /// Stereo display midpoint slider.
    plugin_shared::ControlSlider panMidpointSlider;
    /// Shared particle-fade and correlation persistence slider.
    plugin_shared::ControlSlider persistenceSlider;

    /// Opens the nested keyboard and pointer shortcuts view.
    juce::TextButton keyboardShortcutsButton {"Keyboard shortcuts"};
    /// Opens the user guide in the browser.
    plugin_shared::UserGuideButton userGuideButton;
    /// Resets visual appearance properties to their defaults.
    juce::TextButton resetAppearanceButton {"Reset display appearance"};

    /// Stops spectrogram analysis and rendering without bypassing audio.
    juce::ToggleButton bypassRenderingButton;
    /// Hides the spectrogram section.
    juce::ToggleButton hideSpectrogramButton;
    /// Expands the spectrogram plot and draws axes inside it.
    juce::ToggleButton maximizeSpectrogramButton;
    /// Shows or hides the position profile beside the spectrogram.
    juce::ToggleButton positionProfileButton;
    /// Shows or hides the per-band correlation row.
    juce::ToggleButton showBandCorrelationButton;
    /// Opens the full-band panel or collapses it to its rail.
    juce::ToggleButton showFullBandPanelButton;
    /// Shows the history lane of the open full-band panel when it fits.
    juce::ToggleButton showFullBandHistoryButton;
    /// Shows or hides the diagnostic frame-rate readout.
    juce::ToggleButton showFpsButton;
    /// Shows or hides the per-band correlation and width history lanes.
    juce::ToggleButton showStereoHistoryButton;
    /// Selects smoothed or live correlation readout numbers.
    juce::ToggleButton smoothCorrelationReadoutButton;

    /// Nested reference replaces preferences within the same callout, without another window or modal layer.
    KeyboardShortcutsPanel shortcutsPanel;
    /// Returns from the nested shortcuts view to the preference controls.
    juce::TextButton backButton {"Back to Settings"};
    /// Whether the nested shortcuts view is currently shown instead of preferences.
    bool showingShortcuts {false};
};
}  // namespace esgrove::image_control
