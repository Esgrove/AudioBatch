/// Declares the pieces both plugins build their settings from:
/// the gear icon of the button that opens them, SettingsCallout, the bounded callout that holds the panel,
/// the row sizes and label styles of a settings panel, the build information footer,
/// InterfaceSettings, the section with the theme, the editor scale, and the meter range,
/// and ProcessingSettings, a section of radio choices bound to processing parameters with undo.

#pragma once

#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/DesktopOverlay.h"
#include "plugin-shared/ui/HistoryAttachments.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "plugin-shared/ui/ThemePreference.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_data_structures/juce_data_structures.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <cstdint>
#include <memory>
#include <vector>

namespace esgrove::plugin_shared
{
/// Preferred width of a settings panel before its caller bounds the visible height, in pixels.
constexpr int SETTINGS_PANEL_WIDTH {420};
/// Inset of the settings rows from the panel's edges, in pixels.
constexpr int SETTINGS_MARGIN {12};
/// Height of one settings row, in pixels.
constexpr int SETTINGS_ROW_HEIGHT {28};
/// Height of a section heading, in pixels.
constexpr int SETTINGS_SECTION_HEIGHT {24};
/// Gap above a section heading that follows other rows, in pixels.
constexpr int SETTINGS_SECTION_TOP_GAP {12};
/// Gap between a section heading and its first row, in pixels.
constexpr int SETTINGS_SECTION_BOTTOM_GAP {8};
/// Width of the caption before a choice, which lines the choices of every section up, in pixels.
constexpr int SETTINGS_CHOICE_LABEL_WIDTH {112};
/// Gap above the footer rows of a settings panel, in pixels.
constexpr int SETTINGS_FOOTER_GAP {8};
/// Height of the build information footer, a single short line of secondary text, in pixels.
constexpr int SETTINGS_BUILD_INFO_HEIGHT {16};
/// Height of the Interface section, its heading and three choice rows, in pixels. It does not depend on the width.
constexpr int INTERFACE_SETTINGS_HEIGHT {
    SETTINGS_SECTION_HEIGHT + SETTINGS_SECTION_BOTTOM_GAP + SETTINGS_ROW_HEIGHT * 3
};

/// How a settings label reads: a section heading, a caption above a slider, or a caption before a choice in its row.
enum class SettingsLabelStyle : std::uint8_t {
    heading,
    sliderCaption,
    rowCaption,
};

void configureBuildInfoLabel(
    juce::Label& label,
    const juce::String& version,
    const juce::String& buildDate,
    const juce::String& commit
);
void configurePersistenceSlider(ControlSlider& slider);
void configureSettingsButton(juce::DrawableButton& button);
void configureSettingsChoice(juce::ComboBox& control, const SettingsChoice& choice, juce::ValueTree& editorState);
void configureSettingsChoice(RadioChoice& control, const SettingsChoice& choice, juce::ValueTree& editorState);
void configureSettingsLabel(juce::Label& label, const juce::String& text, SettingsLabelStyle style);
void configureSettingsSlider(
    ControlSlider& slider,
    const juce::NormalisableRange<double>& range,
    double defaultValue,
    const juce::String& suffix
);
void identifySettingsControl(juce::Component& control, const juce::String& identifier, const juce::String& title);
void revealSettingsControl(juce::Viewport& viewport, const juce::Component& control);
void setSettingsRowActive(juce::Label& label, juce::Component& control, bool active);

/// The callout that holds a plugin's settings panel below the button that opens it.
/// It keeps that button available as a release-driven close action while the callout is modal.
/// A desktop callout draws at the editor content's scale, so it matches the content inside a scaled plugin window.
/// The editor owns the callout and its content.
class SettingsCallout final : public juce::CallOutBox
{
public:
    SettingsCallout(
        juce::Component& content,
        juce::Component& target,
        juce::Component& editor,
        OverlayPlacement placement,
        const juce::String& identifier
    );

    [[nodiscard]] float getDesktopScaleFactor() const override;
    bool canModalEventBeSentToComponent(const juce::Component* target) override;

private:
    /// Editor-owned opener, which can disappear during plugin teardown.
    juce::Component::SafePointer<juce::Component> button;
    /// The editor content that owns this callout, whose scale a desktop callout follows.
    juce::Component::SafePointer<juce::Component> owner;
};

/// The Interface section of both plugins' settings: the theme that every editor of both plugins shares,
/// and the editor scale and the peak meter range of this instance.
/// The scale and the range bind to the editor state, outside sound snapshots, A/B, presets, and undo.
/// The caller owns the message-thread editor state for the lifetime of the section.
class InterfaceSettings final : public juce::Component, private juce::ValueTree::Listener, private ThemeListener
{
public:
    explicit InterfaceSettings(juce::ValueTree& editorState);

    ~InterfaceSettings() override;

    InterfaceSettings(const InterfaceSettings&) = delete;
    InterfaceSettings(InterfaceSettings&&) = delete;
    InterfaceSettings& operator=(const InterfaceSettings&) = delete;
    InterfaceSettings& operator=(InterfaceSettings&&) = delete;

    void resized() override;

private:
    void syncChoices();

    void valueTreePropertyChanged(juce::ValueTree& tree, const juce::Identifier& property) override;

    void themeChanged() override;

    /// Processor-owned message-thread settings tree, which outlives the section and its bound controls.
    juce::ValueTree& state;
    /// The theme, the editor scale, and the meter range, which the controls below offer.
    const InterfaceChoices choices {interfaceChoices()};
    /// The theme preference of this loaded plugin, which the Theme choice selects and follows.
    juce::SharedResourcePointer<ThemePreference> themePreference;

    /// Section heading.
    juce::Label headingLabel;
    /// Editor scale choice caption.
    juce::Label editorScaleLabel;
    /// Meter range choices caption.
    juce::Label meterRangeLabel;
    /// Word between the two meter range choices.
    juce::Label meterRangeToLabel;
    /// Theme choice caption.
    juce::Label themeLabel;

    /// Selects the level at the top of the peak meters.
    juce::ComboBox meterMaxChoice;
    /// Selects the level at the bottom of the peak meters.
    juce::ComboBox meterMinChoice;

    /// Selects the editor scale, one choice per entry of EDITOR_SCALES.
    RadioChoice editorScaleChoice {settingsOptionLabels(choices.editorScale)};
    /// Selects the dark or the light theme of every editor of both plugins.
    RadioChoice themeChoice {settingsOptionLabels(choices.theme)};
};

/// One radio choice of a ProcessingSettings section and the choice parameter it edits.
struct ProcessingChoice {
    /// Id of the choice parameter, which is also the stable component id of the choice.
    juce::String parameterId;
    /// Caption before the options.
    juce::String caption;
    /// Complete accessible name of the choice.
    juce::String title;
    /// Option names in the order of the parameter's choices.
    juce::StringArray options;
    /// Tooltip of the options.
    juce::String tooltip;
};

/// One row of a ProcessingSettings section: a caption, its radio choice, and the binding to its parameter.
struct ProcessingRow {
    /// Creates the choice with its options. The section captions, identifies, and binds it.
    explicit ProcessingRow(const juce::StringArray& options) : choice(options) {}

    /// Caption before the options.
    juce::Label label;
    /// The options of the parameter.
    RadioChoice choice;
    /// Binds the choice to its parameter with undo, destroyed before the choice.
    std::unique_ptr<HistoryChoiceAttachment> attachment;
};

/// The Processing section of a plugin's settings: a heading and one row for each of the given choices,
/// which edit processing parameters that are set once rather than played, such as the phase of the crossovers.
/// A selection is a sound edit like any other: it enters the local undo history, A/B, and presets,
/// and host automation moves the choice without entering the history.
/// The APVTS and the processor-owned history outlive the section.
class ProcessingSettings final : public juce::Component
{
public:
    ProcessingSettings(
        juce::AudioProcessorValueTreeState& parameters,
        ParameterHistory& history,
        const std::vector<ProcessingChoice>& choices
    );

    ~ProcessingSettings() override;

    ProcessingSettings(const ProcessingSettings&) = delete;
    ProcessingSettings(ProcessingSettings&&) = delete;
    ProcessingSettings& operator=(const ProcessingSettings&) = delete;
    ProcessingSettings& operator=(ProcessingSettings&&) = delete;

    [[nodiscard]] int naturalHeight() const noexcept;
    void setChoiceActive(const juce::String& parameterId, bool active);

    void resized() override;

private:
    /// Section heading.
    juce::Label headingLabel;
    /// The rows in the order of the given choices. Each row keeps its address, which its binding refers to.
    std::vector<std::unique_ptr<ProcessingRow>> rows;
};
}  // namespace esgrove::plugin_shared
