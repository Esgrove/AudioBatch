/// Declares PluginLookAndFeel, the look and feel of the ImageControl and MS Control editors,
/// which draws with the colours of the active theme of plugin-shared/ui/Theme.h
/// and the fonts they share with the AudioBatch application.

#pragma once

#include "plugin-shared/ui/Theme.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <memory>

namespace esgrove::plugin_shared
{
/// Shared rounding in logical units, independent of display scale and component hit bounds.
namespace corner_radius
{
/// Band panels, spectrogram surround, alerts, and tooltip bubbles.
constexpr float PANEL {8.0F};
/// One mask radius shared by the CPU plot cutout and the GPU composite.
constexpr float PLOT {6.0F};
/// Compact values, selectors, and keyboard focus outlines.
constexpr float CONTROL {4.0F};
/// Ordinary and connected text buttons, kept below a pill's half-height.
constexpr float BUTTON {7.0F};
/// Settings callout outline, including its native arrow join.
constexpr float CALLOUT {10.0F};
}  // namespace corner_radius

/// Name of the component property that marks a control drawing its own keyboard focus indicator,
/// so the look and feel neither opts it into the shared focus outline nor draws one for it.
constexpr auto OWN_FOCUS_INDICATOR_PROPERTY {"ownFocusIndicator"};

[[nodiscard]] juce::Colour themeColour(ColourRole role);
[[nodiscard]] bool focusFollowsPointerPress(const juce::Component& component);
[[nodiscard]] juce::Font monoFont(float height);
[[nodiscard]] juce::Font semiboldMonoFont(float height);
[[nodiscard]] juce::Font semiboldTextFont(float height);
[[nodiscard]] juce::Font textFont(float height);
void refreshTheme(juce::Component& root);
void setThemedColour(juce::Component& component, int colourId, ColourRole role);

/// The editors' look and feel: the colour scheme and control colours of the active theme,
/// Roboto for text, and Roboto Mono for the value boxes of sliders so numbers line up.
class PluginLookAndFeel final : public juce::LookAndFeel_V4, private juce::FocusChangeListener
{
public:
    PluginLookAndFeel();

    ~PluginLookAndFeel() override;

    PluginLookAndFeel(const PluginLookAndFeel&) = delete;
    PluginLookAndFeel(PluginLookAndFeel&&) = delete;
    PluginLookAndFeel& operator=(const PluginLookAndFeel&) = delete;
    PluginLookAndFeel& operator=(PluginLookAndFeel&&) = delete;

    void applyTheme();

    [[nodiscard]] std::unique_ptr<juce::FocusOutline> createFocusOutlineForComponent(
        juce::Component& component
    ) override;
    [[nodiscard]] juce::Label* createSliderTextBox(juce::Slider& slider) override;
    [[nodiscard]] juce::Font getLabelFont(juce::Label& label) override;
    [[nodiscard]] juce::Font getTextButtonFont(juce::TextButton& button, int buttonHeight) override;

    [[nodiscard]] juce::Font getAlertWindowFont() override;
    [[nodiscard]] juce::Font getAlertWindowMessageFont() override;
    [[nodiscard]] juce::Font getAlertWindowTitleFont() override;
    [[nodiscard]] int getAlertWindowButtonHeight() override;
    [[nodiscard]] float getCallOutBoxCornerSize(const juce::CallOutBox& box) override;
    void drawAlertBox(
        juce::Graphics& graphics,
        juce::AlertWindow& alert,
        const juce::Rectangle<int>& textArea,
        juce::TextLayout& textLayout
    ) override;
    void drawCallOutBoxBackground(
        juce::CallOutBox& box,
        juce::Graphics& graphics,
        const juce::Path& path,
        juce::Image& cachedImage
    ) override;
    void drawButtonBackground(
        juce::Graphics& graphics,
        juce::Button& button,
        const juce::Colour& background,
        bool highlighted,
        bool down
    ) override;
    void drawComboBox(
        juce::Graphics& graphics,
        int width,
        int height,
        bool down,
        int buttonX,
        int buttonY,
        int buttonWidth,
        int buttonHeight,
        juce::ComboBox& box
    ) override;

private:
    void globalFocusChanged(juce::Component* focusedComponent) override;
};
}  // namespace esgrove::plugin_shared
