/// Tests the dark and light themes: the contrast of their palettes, the names that save them,
/// the themed colours of the shared look and feel, the shared preference file and its text format,
/// and how the ImageControl editor and its Settings panel follow and select the theme.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/tests/ThemeTestSupport.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/PeakMeter.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/Theme.h"
#include "plugin-shared/ui/ThemePreference.h"
#include "tests/CompactBandTestSupport.h"
#include "tests/MeterDisplayTestSupport.h"

#include <gtest/gtest.h>

#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <rapidcheck.h>
#include <string>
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

/// Counts the theme changes a preference announces.
class CountingThemeListener final : public plugin_shared::ThemeListener
{
public:
    /// Counts one change.
    void themeChanged() override
    {
        ++changes;
    }

    /// Number of changes heard.
    int changes {0};
};

/// Gives each preference test a scratch folder of its own, never the user's preference file,
/// and restores the dark theme the other tests expect.
class ThemePreferenceTest : public testing::Test
{
public:
    /// Unique scratch folder.
    juce::File directory {
        juce::File::getSpecialLocation(juce::File::tempDirectory)
            .getChildFile("ImageControl-Theme-" + juce::Uuid().toString()),
    };
    /// Preference file in a folder that does not exist yet, as on a first run.
    juce::File file {directory.getChildFile("esgrove/PluginPreferences.txt")};

protected:
    /// Restores the dark theme and removes only this fixture's folder.
    void TearDown() override
    {
        plugin_shared::setActiveTheme(Theme::dark);
        EXPECT_TRUE(directory.deleteRecursively());
    }
};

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

/// A selected theme is written to the preference file, and another loaded plugin reads it when it opens.
TEST_F(ThemePreferenceTest, SelectedThemeIsWrittenAndReadByAnotherPreference)
{
    plugin_shared::ThemePreference first(file);
    EXPECT_EQ(plugin_shared::activeTheme(), Theme::dark);
    EXPECT_FALSE(file.exists());
    EXPECT_TRUE(first.select(Theme::light).wasOk());
    EXPECT_EQ(plugin_shared::activeTheme(), Theme::light);
    EXPECT_EQ(file.loadFileAsString(), "theme=light\n");

    // Another loaded plugin has an active theme of its own until it reads the file.
    plugin_shared::setActiveTheme(Theme::dark);
    const plugin_shared::ThemePreference second(file);
    EXPECT_EQ(plugin_shared::activeTheme(), Theme::light);
}

/// Listeners hear each change once, nothing while the theme stays, and a change another process wrote to the file.
TEST_F(ThemePreferenceTest, ListenersHearEachChangeOnce)
{
    plugin_shared::ThemePreference preference(file);
    CountingThemeListener listener;
    preference.addListener(listener);
    EXPECT_TRUE(preference.select(Theme::light).wasOk());
    EXPECT_EQ(listener.changes, 1);
    EXPECT_TRUE(preference.select(Theme::light).wasOk());
    preference.refresh();
    EXPECT_EQ(listener.changes, 1);

    ASSERT_TRUE(file.replaceWithText(plugin_shared::themePreferenceText(Theme::dark)));
    preference.refresh();
    EXPECT_EQ(listener.changes, 2);
    EXPECT_EQ(plugin_shared::activeTheme(), Theme::dark);

    preference.removeListener(listener);
    EXPECT_TRUE(preference.select(Theme::light).wasOk());
    EXPECT_EQ(listener.changes, 2);
}

/// A missing, empty, malformed, or oversized file, and a folder in the file's place, select the dark theme.
TEST_F(ThemePreferenceTest, UnusableFilesSelectDark)
{
    ASSERT_TRUE(file.getParentDirectory().createDirectory().wasOk());
    const juce::String oversized = plugin_shared::themePreferenceText(Theme::light)
        + juce::String::repeatedString("x", plugin_shared::MAX_THEME_PREFERENCE_BYTES);
    for (const auto& content :
         {
             juce::String(),
             juce::String("light"),
             juce::String("theme=solarized\n"),
             juce::String("Theme=light\n"),
             oversized,
         })
    {
        ASSERT_TRUE(file.replaceWithText(content));
        plugin_shared::setActiveTheme(Theme::light);
        const plugin_shared::ThemePreference preference(file);
        EXPECT_EQ(plugin_shared::activeTheme(), Theme::dark) << content.substring(0, 32);
    }
    ASSERT_TRUE(file.deleteFile());
    for (const bool folder : {false, true}) {
        if (folder) {
            ASSERT_TRUE(file.createDirectory().wasOk());
        }
        plugin_shared::setActiveTheme(Theme::light);
        const plugin_shared::ThemePreference preference(file);
        EXPECT_EQ(plugin_shared::activeTheme(), Theme::dark);
    }
}

/// When the file cannot be written, the chosen theme still applies and a later read does not undo it.
TEST_F(ThemePreferenceTest, FailedWriteKeepsTheChosenTheme)
{
    ASSERT_TRUE(directory.createDirectory().wasOk());
    const auto blocker = directory.getChildFile("blocker");
    ASSERT_TRUE(blocker.replaceWithText("not a folder"));
    plugin_shared::ThemePreference preference(blocker.getChildFile("PluginPreferences.txt"));
    EXPECT_TRUE(preference.select(Theme::light).failed());
    EXPECT_EQ(plugin_shared::activeTheme(), Theme::light);
    preference.refresh();
    EXPECT_EQ(plugin_shared::activeTheme(), Theme::light);
}

/// The first theme line decides, with blanks around its key and value ignored and other lines skipped.
TEST(ThemePreferenceFormat, ReadsTheFirstThemeLine)
{
    for (const Theme theme : THEMES) {
        const auto text = plugin_shared::themePreferenceText(theme).toStdString();
        EXPECT_EQ(plugin_shared::themeFromPreferenceText(text), theme);
    }
    for (const char* text :
         {"theme=light", " theme = light \r\n", "# note\nother=1\n\ttheme\t=\tlight\n", "theme=light\ntheme=dark\n"})
    {
        EXPECT_EQ(plugin_shared::themeFromPreferenceText(text), Theme::light) << text;
    }
    for (const char* text :
         {"", "\n\n", "theme=", "theme=Light", "xtheme=light", "theme light", "theme=dark\ntheme=light\n", "=light"})
    {
        EXPECT_EQ(plugin_shared::themeFromPreferenceText(text), Theme::dark) << text;
    }
}

/// Any bytes select one of the themes, and a written theme survives any lines without the key before it
/// and any bytes after it.
TEST(ThemePreferenceProperties, AnyBytesSelectAThemeAndWrittenThemesSurviveOtherLines)
{
    EXPECT_TRUE(rc::check([] {
        const auto bytes = *rc::gen::container<std::string>(rc::gen::arbitrary<char>());
        const Theme parsed = plugin_shared::themeFromPreferenceText(bytes);
        RC_ASSERT(parsed == Theme::dark || parsed == Theme::light);
    }));
    EXPECT_TRUE(rc::check([] {
        const Theme theme = *rc::gen::element(Theme::dark, Theme::light);
        const auto otherLine = rc::gen::container<std::string>(
            rc::gen::suchThat(rc::gen::arbitrary<char>(), [](const char byte) { return byte != '=' && byte != '\n'; })
        );
        std::string text;
        for (const auto& line : *rc::gen::container<std::vector<std::string>>(otherLine)) {
            text += line + '\n';
        }
        text += plugin_shared::themePreferenceText(theme).toStdString();
        text += *rc::gen::container<std::string>(rc::gen::arbitrary<char>());
        RC_ASSERT(plugin_shared::themeFromPreferenceText(text) == theme);
    }));
}

/// Every editor of the loaded plugin follows the shared preference at once, in both directions.
TEST(Theme, EditorsFollowTheSharedPreference)
{
    const ScopedTheme restore(Theme::dark);
    const juce::SharedResourcePointer<plugin_shared::ThemePreference> preference;
    ImageControlProcessor firstProcessor;
    ImageControlProcessor secondProcessor;
    ImageControlEditor first(firstProcessor);
    ImageControlEditor second(secondProcessor);
    for (auto* editor : {&first, &second}) {
        MeterDisplayTestAccess(*editor).disableDisplayCallbacks();
    }
    for (const Theme theme : {Theme::light, Theme::dark}) {
        EXPECT_TRUE(preference->select(theme).wasOk());
        for (const auto* editor : {&first, &second}) {
            EXPECT_EQ(
                editor->findColour(juce::ResizableWindow::backgroundColourId), colourIn(theme, ColourRole::window)
            );
        }
    }
}

/// The Theme choice of the Settings panel selects the theme for the editor and for the open panel itself,
/// and shows a theme selected elsewhere.
TEST(Theme, SettingsChoiceSelectsAndShowsTheTheme)
{
    const ScopedTheme restore(Theme::dark);
    const juce::SharedResourcePointer<plugin_shared::ThemePreference> preference;
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess(editor).disableDisplayCallbacks();
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* settings = dynamic_cast<juce::Button*>(editingControl(editor, "display-settings"));
    ASSERT_NE(settings, nullptr);
    settings->onClick();
    auto* callout = settingsCallout(editor);
    ASSERT_NE(callout, nullptr);
    auto* choice = dynamic_cast<plugin_shared::RadioChoice*>(editingControl(*callout, "theme"));
    const auto* heading = dynamic_cast<juce::Label*>(editingControl(*callout, "displayAppearanceSection"));
    ASSERT_NE(choice, nullptr);
    ASSERT_NE(heading, nullptr);
    EXPECT_EQ(choice->selectedIndex(), 0U);

    choice->setSelectedIndex(1, juce::sendNotificationSync);
    EXPECT_EQ(plugin_shared::activeTheme(), Theme::light);
    EXPECT_EQ(editor.findColour(juce::ResizableWindow::backgroundColourId), colourIn(Theme::light, ColourRole::window));
    EXPECT_EQ(heading->findColour(juce::Label::textColourId), colourIn(Theme::light, ColourRole::textSecondary));

    EXPECT_TRUE(preference->select(Theme::dark).wasOk());
    EXPECT_EQ(choice->selectedIndex(), 0U);
    EXPECT_EQ(heading->findColour(juce::Label::textColourId), colourIn(Theme::dark, ColourRole::textSecondary));
}
}  // namespace esgrove::image_control::test
