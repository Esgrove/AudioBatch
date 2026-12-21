/// Tests the settings pieces both plugins share, in ImageControl's Settings panel and editor:
/// the Interface section with the theme, the editor scale, and the meter range,
/// the gear button that opens the settings, and the callout that holds them.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "shared/tests/ThemeTestSupport.h"
#include "shared/ui/MeterRange.h"
#include "shared/ui/RadioChoice.h"
#include "shared/ui/SettingsControls.h"
#include "shared/ui/Theme.h"
#include "tests/CompactBandTestSupport.h"
#include "tests/ControlLayoutTestSupport.h"
#include "tests/MeterDisplayTestSupport.h"
#include "ui/SettingsPanel.h"

#include <gtest/gtest.h>

#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <cstddef>

namespace esgrove::image_control::test
{
/// The Interface section sits between the display toggles and the footer buttons,
/// with a heading and one row each for the theme, the editor scale, and the meter range.
TEST(SettingsControls, InterfaceSectionHoldsThemeScaleAndMeterRangeInRows)
{
    ImageControlProcessor processor;
    const SettingsPanel panel(processor.getEditorState());
    const auto* heading = settingsControl<juce::Label>(panel, "interfaceSection");
    auto* theme = settingsControl<plugin_shared::RadioChoice>(panel, "theme");
    auto* scale = settingsControl<plugin_shared::RadioChoice>(panel, EDITOR_SCALE_PROPERTY);
    const auto* bottom = settingsControl<juce::ComboBox>(panel, plugin_shared::METER_MIN_DB_PROPERTY);
    const auto* top = settingsControl<juce::ComboBox>(panel, plugin_shared::METER_MAX_DB_PROPERTY);
    const auto* frameRate = settingsControl<juce::ToggleButton>(panel, SHOW_FPS_PROPERTY);
    const auto* reset = settingsControl<juce::TextButton>(panel, "resetDisplayAppearance");
    ASSERT_NE(heading, nullptr);
    ASSERT_NE(theme, nullptr);
    ASSERT_NE(scale, nullptr);
    ASSERT_NE(bottom, nullptr);
    ASSERT_NE(top, nullptr);
    ASSERT_NE(frameRate, nullptr);
    ASSERT_NE(reset, nullptr);
    const auto* section = dynamic_cast<plugin_shared::InterfaceSettings*>(heading->getParentComponent());
    ASSERT_NE(section, nullptr);
    EXPECT_EQ(heading->getText(), "Interface");
    EXPECT_FLOAT_EQ(heading->getFont().getHeight(), 18.0F);
    EXPECT_TRUE(heading->getFont().isBold());
    EXPECT_EQ(theme->getTitle(), "Theme");
    EXPECT_EQ(scale->getTitle(), "Editor scale");
    EXPECT_EQ(section->getHeight(), plugin_shared::INTERFACE_SETTINGS_HEIGHT);

    // The rows follow the heading in order, inside the section, without overlapping.
    const std::array<const juce::Component*, 4> rows {heading, theme, scale, bottom};
    for (std::size_t row = 0; row < rows.size(); ++row) {
        EXPECT_EQ(rows.at(row)->getParentComponent(), section);
        EXPECT_TRUE(section->getLocalBounds().contains(rows.at(row)->getBounds()));
        if (row > 0) {
            EXPECT_GE(rows.at(row)->getY(), rows.at(row - 1)->getBottom());
        }
    }
    EXPECT_EQ(top->getParentComponent(), section);
    EXPECT_EQ(top->getY(), bottom->getY());
    EXPECT_GT(top->getX(), bottom->getRight());
    EXPECT_LE(top->getRight(), section->getWidth());

    // Every option shows its whole text, and the theme options line up with the first scale options.
    for (const auto* choice : {theme, scale}) {
        for (std::size_t option = 0; option < choice->optionCount(); ++option) {
            EXPECT_GE(choice->option(option).getWidth(), choice->naturalOptionWidth(option))
                << choice->option(option).getButtonText();
        }
        EXPECT_LE(choice->option(choice->optionCount() - 1).getRight(), choice->getWidth());
    }
    ASSERT_GE(scale->optionCount(), theme->optionCount());
    EXPECT_EQ(theme->getX(), scale->getX());
    for (std::size_t option = 0; option < theme->optionCount(); ++option) {
        EXPECT_EQ(theme->option(option).getX(), scale->option(option).getX()) << option;
    }

    // The section stands below the last display toggle and above the footer buttons, with a section gap above.
    EXPECT_GE(section->getY() - frameRate->getBottom(), 12);
    EXPECT_GE(reset->getY(), section->getBottom());
    EXPECT_GT(panel.getNaturalHeight(), section->getBottom());
}

/// The Settings button gets a gear with a separate image under the pointer,
/// drawn again when the theme changes, on a button without a background of its own.
TEST(SettingsControls, GearButtonHasAHoverImageAndIsDrawnAgainForATheme)
{
    const plugin_shared::test::ScopedTheme restore(plugin_shared::Theme::dark);
    juce::DrawableButton button("Settings", juce::DrawableButton::ImageFitted);
    EXPECT_EQ(button.getNormalImage(), nullptr);
    plugin_shared::configureSettingsButton(button);
    ASSERT_NE(button.getNormalImage(), nullptr);
    ASSERT_NE(button.getOverImage(), nullptr);
    EXPECT_NE(button.getNormalImage(), button.getOverImage());
    EXPECT_TRUE(button.findColour(juce::DrawableButton::backgroundColourId).isTransparent());
    EXPECT_TRUE(button.findColour(juce::DrawableButton::backgroundOnColourId).isTransparent());
    for (const auto theme : {plugin_shared::Theme::dark, plugin_shared::Theme::light}) {
        // The resting gear stays readable against the header, and the hovered one stands out more.
        const auto& palette = plugin_shared::paletteOf(theme);
        const double resting = plugin_shared::test::contrastRatio(palette.textSecondary, palette.window);
        EXPECT_GE(resting, 3.0);
        EXPECT_GT(plugin_shared::test::contrastRatio(palette.textStrong, palette.window), resting);
    }
}

/// The editor opens its Settings panel in the shared callout, which shows the Interface section.
TEST(SettingsControls, EditorOpensTheSharedCalloutWithTheInterfaceSection)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess(editor).disableDisplayCallbacks();
    editor.addToDesktop(0);
    editor.setVisible(true);
    auto* settings = dynamic_cast<juce::DrawableButton*>(editingControl(editor, "display-settings"));
    ASSERT_NE(settings, nullptr);
    EXPECT_NE(settings->getNormalImage(), nullptr);
    EXPECT_NE(settings->getOverImage(), nullptr);
    settings->onClick();
    auto* callout = settingsCallout(editor);
    ASSERT_NE(callout, nullptr);
    EXPECT_NE(dynamic_cast<plugin_shared::SettingsCallout*>(callout), nullptr);
    // Only the button that opened the callout keeps receiving events while it is modal.
    EXPECT_TRUE(callout->canModalEventBeSentToComponent(settings));
    EXPECT_FALSE(callout->canModalEventBeSentToComponent(&editor));
    const auto* heading = editingControl(*callout, "interfaceSection");
    ASSERT_NE(heading, nullptr);
    EXPECT_NE(dynamic_cast<plugin_shared::InterfaceSettings*>(heading->getParentComponent()), nullptr);
}
}  // namespace esgrove::image_control::test
