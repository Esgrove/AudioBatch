/// Declares the pieces both plugins build their settings from:
/// the gear icon of the button that opens them, SettingsCallout, the bounded callout that holds the panel,
/// the row sizes and label styles of a settings panel, the build information footer,
/// and InterfaceSettings, the section with the theme, the editor scale, and the meter range.

#pragma once

#include "shared/ui/DesktopOverlay.h"
#include "shared/ui/RadioChoice.h"
#include "shared/ui/ThemePreference.h"

#include <juce_data_structures/juce_data_structures.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <cstdint>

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
void configureSettingsButton(juce::DrawableButton& button);
void configureSettingsLabel(juce::Label& label, const juce::String& text, SettingsLabelStyle style);
void identifySettingsControl(juce::Component& control, const juce::String& identifier, const juce::String& title);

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
    RadioChoice editorScaleChoice {{"100%", "125%", "150%", "200%"}};
    /// Selects the dark or the light theme of every editor of both plugins.
    RadioChoice themeChoice {{"Dark", "Light"}};
};
}  // namespace esgrove::plugin_shared
