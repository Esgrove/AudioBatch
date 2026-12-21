/// Tests the dark and light themes: the contrast of their palettes, the names that save them,
/// the themed colours of the shared look and feel, and how the ImageControl editor follows a theme change.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "shared/tests/ThemeTestSupport.h"
#include "shared/ui/ControlSlider.h"
#include "shared/ui/PeakMeter.h"
#include "shared/ui/PluginLookAndFeel.h"
#include "shared/ui/Theme.h"
#include "tests/MeterDisplayTestSupport.h"

#include <gtest/gtest.h>

#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <vector>

namespace esgrove::image_control::test
{
using plugin_shared::ColourRole;
using plugin_shared::Theme;
using plugin_shared::test::contrastRatio;
using plugin_shared::test::ScopedTheme;

namespace
{
/// Both themes, for the checks every theme must pass.
constexpr std::array THEMES {Theme::dark, Theme::light};
/// Smallest WCAG contrast of body text against its background.
constexpr double TEXT_CONTRAST {4.5};
/// Smallest WCAG contrast of graphical marks and large or bold labels against their background.
constexpr double MARK_CONTRAST {3.0};

/// Returns every component under a root, each parent before its children in their order. The root owns the results.
std::vector<juce::Component*> descendants(const juce::Component& root)
{
    std::vector<juce::Component*> found;
    std::vector<juce::Component*> pending;
    for (int index = root.getNumChildComponents() - 1; index >= 0; --index) {
        pending.push_back(root.getChildComponent(index));
    }
    while (!pending.empty()) {
        auto* component = pending.back();
        pending.pop_back();
        found.push_back(component);
        for (int index = component->getNumChildComponents() - 1; index >= 0; --index) {
            pending.push_back(component->getChildComponent(index));
        }
    }
    return found;
}

/// Returns the first descendant of a type, or null. The root owns the result.
template<typename Control>
Control* descendantOfType(const juce::Component& root)
{
    for (auto* component : descendants(root)) {
        if (auto* match = dynamic_cast<Control*>(component)) {
            return match;
        }
    }
    return nullptr;
}

/// Returns the text button with a caption anywhere under a root, or null. The root owns the result.
juce::TextButton* textButton(const juce::Component& root, const juce::String& caption)
{
    for (auto* component : descendants(root)) {
        if (auto* button = dynamic_cast<juce::TextButton*>(component);
            button != nullptr && button->getButtonText() == caption)
        {
            return button;
        }
    }
    return nullptr;
}

/// Returns the colour a theme gives a role.
juce::Colour colourIn(const Theme theme, const ColourRole role)
{
    return juce::Colour(plugin_shared::paletteColour(plugin_shared::paletteOf(theme), role));
}
}  // namespace

/// Every text role stays readable on every surface text is drawn on, in both themes.
TEST(Theme, TextKeepsItsContrastOnEverySurface)
{
    for (const Theme theme : THEMES) {
        const auto& palette = plugin_shared::paletteOf(theme);
        for (const auto surface : {palette.window, palette.panel, palette.field}) {
            for (const auto text : {palette.textSecondary, palette.text, palette.textStrong}) {
                EXPECT_GE(contrastRatio(text, surface), TEXT_CONTRAST)
                    << plugin_shared::themeName(theme) << " " << juce::String::toHexString(static_cast<int>(text))
                    << " on " << juce::String::toHexString(static_cast<int>(surface));
            }
        }
    }
}

/// Meter bars, warnings, ticks, and resting icons stand out from the backgrounds they are drawn on.
TEST(Theme, AccentsAndMutedMarksStandOutFromTheBackgrounds)
{
    for (const Theme theme : THEMES) {
        const auto& palette = plugin_shared::paletteOf(theme);
        for (const auto surface : {palette.window, palette.panel}) {
            for (const auto mark : {palette.accent, palette.side, palette.alert, palette.caution, palette.muted}) {
                EXPECT_GE(contrastRatio(mark, surface), MARK_CONTRAST)
                    << plugin_shared::themeName(theme) << " " << juce::String::toHexString(static_cast<int>(mark))
                    << " on " << juce::String::toHexString(static_cast<int>(surface));
            }
        }
    }
}

/// The Delta label, drawn in the window colour on the caution colour, stays readable in both themes,
/// and the light theme keeps the labels of its filled buttons readable too.
TEST(Theme, LabelsOnFilledButtonsStayReadable)
{
    for (const Theme theme : THEMES) {
        const auto& palette = plugin_shared::paletteOf(theme);
        EXPECT_GE(contrastRatio(palette.window, palette.caution), MARK_CONTRAST) << plugin_shared::themeName(theme);
    }
    const auto& light = plugin_shared::LIGHT_PALETTE;
    EXPECT_GE(contrastRatio(light.onAccent, light.accent), MARK_CONTRAST);
    EXPECT_GE(contrastRatio(light.onAccent, light.alert), MARK_CONTRAST);
}

/// A saved name selects its theme, and a missing or unknown name selects dark.
TEST(Theme, NamesRoundTripAndUnknownNamesSelectDark)
{
    for (const Theme theme : THEMES) {
        EXPECT_EQ(plugin_shared::themeFromName(plugin_shared::themeName(theme)), theme);
    }
    EXPECT_EQ(plugin_shared::themeFromName({}), Theme::dark);
    EXPECT_EQ(plugin_shared::themeFromName("Light"), Theme::dark);
    EXPECT_EQ(plugin_shared::themeFromName("solarized"), Theme::dark);
}

/// A colour given a role follows the active theme when its tree is refreshed, and the look and feel does too.
TEST(Theme, ThemedColoursFollowTheActiveTheme)
{
    plugin_shared::PluginLookAndFeel look;
    juce::Component root;
    juce::Label label;
    root.setLookAndFeel(&look);
    root.addAndMakeVisible(label);
    plugin_shared::setThemedColour(label, juce::Label::textColourId, ColourRole::textSecondary);
    EXPECT_EQ(label.findColour(juce::Label::textColourId), colourIn(Theme::dark, ColourRole::textSecondary));
    {
        const ScopedTheme light(Theme::light);
        look.applyTheme();
        plugin_shared::refreshTheme(root);
        EXPECT_EQ(label.findColour(juce::Label::textColourId), colourIn(Theme::light, ColourRole::textSecondary));
        EXPECT_EQ(
            look.findColour(juce::ResizableWindow::backgroundColourId), colourIn(Theme::light, ColourRole::window)
        );
        EXPECT_EQ(look.findColour(juce::TextButton::textColourOnId), colourIn(Theme::light, ColourRole::onAccent));
    }
    look.applyTheme();
    plugin_shared::refreshTheme(root);
    EXPECT_EQ(label.findColour(juce::Label::textColourId), colourIn(Theme::dark, ColourRole::textSecondary));
    EXPECT_EQ(look.findColour(juce::ResizableWindow::backgroundColourId), colourIn(Theme::dark, ColourRole::window));
    root.setLookAndFeel(nullptr);
}

/// The editor draws its backgrounds, labels, filled buttons, slider value boxes, and meters in the theme it applies,
/// and returns to the dark colours with the dark theme.
TEST(Theme, EditorFollowsAThemeChange)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    auto* bypass = textButton(editor.getContent(), "Bypass");
    auto* slider = descendantOfType<plugin_shared::ControlSlider>(editor.getContent());
    auto* meter = descendantOfType<plugin_shared::PeakMeter>(editor.getContent());
    ASSERT_NE(bypass, nullptr);
    ASSERT_NE(slider, nullptr);
    ASSERT_NE(meter, nullptr);

    const auto expectTheme = [&](const Theme theme) {
        EXPECT_EQ(editor.findColour(juce::ResizableWindow::backgroundColourId), colourIn(theme, ColourRole::window));
        EXPECT_EQ(bypass->findColour(juce::TextButton::buttonOnColourId), colourIn(theme, ColourRole::alert));
        EXPECT_EQ(meter->colour(), colourIn(theme, ColourRole::accent));
        const auto* valueBox = descendantOfType<juce::Label>(*slider);
        ASSERT_NE(valueBox, nullptr);
        EXPECT_EQ(valueBox->findColour(juce::Label::textColourId), colourIn(theme, ColourRole::textStrong));
    };
    expectTheme(Theme::dark);
    {
        const ScopedTheme light(Theme::light);
        editor.applyTheme();
        expectTheme(Theme::light);
    }
    editor.applyTheme();
    expectTheme(Theme::dark);
}
}  // namespace esgrove::image_control::test
