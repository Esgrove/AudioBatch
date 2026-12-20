/// Declares ImageControlLookAndFeel, the look and feel of the ImageControl editor,
/// and the palette it shares with the AudioBatch application:
/// the same greys, accent colours, and embedded Roboto fonts.

#pragma once

#include <juce_gui_basics/juce_gui_basics.h>

#include <memory>

namespace esgrove::image_control
{
/// Opaque ARGB values of the palette, the same as AudioBatch's palette.
namespace palette
{
constexpr juce::uint32 BLUE {0xff76A8DA};
constexpr juce::uint32 GREEN {0xff69B786};
constexpr juce::uint32 GREY_DARK {0xff121315};
constexpr juce::uint32 GREY_LIGHT {0xffDCE0E5};
constexpr juce::uint32 GREY_MEDIUM {0xff30343C};
constexpr juce::uint32 GREY_MEDIUM_DARK {0xff202329};
constexpr juce::uint32 GREY_MIDDLE {0xff686F79};
constexpr juce::uint32 GREY_MIDDLE_LIGHT {0xffAAB0B9};
constexpr juce::uint32 GREY_SEMI_DARK {0xff1A1C20};
constexpr juce::uint32 GREY_SUPER_LIGHT {0xffF3F5F7};
constexpr juce::uint32 ORANGE {0xffDD8B65};
constexpr juce::uint32 YELLOW {0xffCEAF6C};
}  // namespace palette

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

[[nodiscard]] bool focusFollowsPointerPress(const juce::Component& component);
[[nodiscard]] juce::Font monoFont(float height);
[[nodiscard]] juce::Font semiboldMonoFont(float height);
[[nodiscard]] juce::Font semiboldTextFont(float height);
[[nodiscard]] juce::Font textFont(float height);

/// The editor's look and feel: AudioBatch's dark colour scheme and control colours,
/// Roboto for text, and Roboto Mono for the value boxes of sliders so numbers line up.
class ImageControlLookAndFeel final : public juce::LookAndFeel_V4, private juce::FocusChangeListener
{
public:
    ImageControlLookAndFeel();

    ~ImageControlLookAndFeel() override;

    ImageControlLookAndFeel(const ImageControlLookAndFeel&) = delete;
    ImageControlLookAndFeel(ImageControlLookAndFeel&&) = delete;
    ImageControlLookAndFeel& operator=(const ImageControlLookAndFeel&) = delete;
    ImageControlLookAndFeel& operator=(ImageControlLookAndFeel&&) = delete;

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
}  // namespace esgrove::image_control
