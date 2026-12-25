/// Unit tests of the dark and light themes: the palette values shared with the Rust application and the plugins,
/// the saved theme preference and its selector, and the colours that the components take when the theme changes.

#include "gui/components/AudioSettingsComponent.h"
#include "gui/components/CustomLookAndFeel.h"
#include "gui/Theme.h"
#include "TestHelpers.h"
#include "TestSuites.h"

#include <array>
#include <cstddef>
#include <memory>

namespace audiobatch::tests
{
/// Exercises the themes without a window or the native appearance.
class ThemeTests final : public juce::UnitTest
{
public:
    /// Registers the suite for CTest discovery.
    ThemeTests() : juce::UnitTest("Themes", "AudioBatch") {}

    /// Checks the palettes, the preference, and the look-and-feel, and restores the dark theme.
    void runTest() override
    {
        testPalettes();
        testPreference();
        testSelector();
        testLookAndFeel();
        setActiveTheme(Theme::dark);
    }

private:
    /// Requires the look-and-feel to replace the colours of the other theme, for buttons, dialogs, and the window.
    void testLookAndFeel()
    {
        beginTest("The look-and-feel takes the colours of the active theme");
        setActiveTheme(Theme::dark);
        CustomLookAndFeel lookAndFeel;
        for (const auto theme : {Theme::light, Theme::dark}) {
            setActiveTheme(theme);
            lookAndFeel.applyActiveTheme();
            const auto& palette = paletteOf(theme);
            expect(&activePalette() == &palette);
            expect(lookAndFeel.findColour(juce::DialogWindow::backgroundColourId) == palette.panel);
            expect(lookAndFeel.findColour(juce::PopupMenu::backgroundColourId) == palette.panel);
            expect(lookAndFeel.findColour(juce::PopupMenu::textColourId) == palette.text);
            expect(lookAndFeel.findColour(juce::TextButton::buttonColourId) == palette.control);
            expect(lookAndFeel.findColour(juce::TextEditor::textColourId) == palette.text);
            expect(lookAndFeel.findColour(juce::Label::textColourId) == palette.text);
            expect(lookAndFeel.findColour(juce::TableHeaderComponent::backgroundColourId) == palette.tableHeader);
            expect(lookAndFeel.findColour(juce::TableHeaderComponent::textColourId) == palette.tableHeaderText);
        }
    }

    /// Compares the roles with the values that the Rust application and the plugins use.
    void testPalettes()
    {
        beginTest("The light palette has the colours of the plugins' light theme");
        const auto& light = paletteOf(Theme::light);
        expect(light.window == juce::Colour {0xffE4E7EC});
        expect(light.panel == juce::Colour {0xffF4F5F7});
        expect(light.field == juce::Colour {0xffFFFFFF});
        expect(light.control == juce::Colour {0xffCDD2DA});
        expect(light.muted == juce::Colour {0xff7A828D});
        expect(light.textSecondary == juce::Colour {0xff59616C});
        expect(light.text == juce::Colour {0xff2B2F36});
        expect(light.textStrong == juce::Colour {0xff15171A});
        expect(light.accent == juce::Colour {0xff2F6FB5});
        expect(light.success == juce::Colour {0xff2E8053});
        expect(light.alert == juce::Colour {0xffC25A30});
        expect(light.caution == juce::Colour {0xff97700F});

        beginTest("Everything over the spectrogram keeps the dark palette");
        for (const auto theme : {Theme::light, Theme::dark}) {
            setActiveTheme(theme);
            expect(&plotPalette() == &paletteOf(Theme::dark));
        }
    }

    /// Checks the saved names, the fallback, and which preferences follow the system.
    void testPreference()
    {
        beginTest("Preferences have stable names and unknown names follow the system");
        constexpr std::array names {"system", "dark", "light"};
        constexpr std::array labels {"System", "Dark", "Light"};
        expect(AudioPreviewPreferences().theme == ThemePreference::system);
        for (std::size_t index = 0; index < THEME_PREFERENCES.size(); ++index) {
            const auto preference = THEME_PREFERENCES[index];
            expectEquals(themePreferenceName(preference), juce::String(names[index]));
            expectEquals(themePreferenceLabel(preference), juce::String(labels[index]));
            expect(themePreferenceFromName(names[index]) == preference);
        }
        for (const auto* invalid : {"", "Light", "sepia", "1"}) {
            expect(themePreferenceFromName(invalid) == ThemePreference::system);
        }

        beginTest("Only the system preference follows the system appearance");
        for (const auto systemIsDark : {false, true}) {
            expect(resolveTheme(ThemePreference::system, systemIsDark) == (systemIsDark ? Theme::dark : Theme::light));
            expect(resolveTheme(ThemePreference::dark, systemIsDark) == Theme::dark);
            expect(resolveTheme(ThemePreference::light, systemIsDark) == Theme::light);
        }

        beginTest("The saved theme survives a restart, and an unknown one keeps the other preferences");
        const TemporaryDirectory temporary;
        juce::PropertiesFile::Options options;
        options.storageFormat = juce::PropertiesFile::storeAsXML;
        const auto file = temporary.getChildFile("theme-settings.xml");
        for (const auto preference : THEME_PREFERENCES) {
            {
                juce::PropertiesFile settings(file, options);
                expect(saveAudioPreviewPreferences(
                    settings, AudioPreviewPreferences {.continuePlayback = true, .theme = preference}
                ));
            }
            juce::PropertiesFile settings(file, options);
            expect(loadAudioPreviewPreferences(settings).theme == preference);
            settings.setValue("theme", "sepia");
            const auto restored = loadAudioPreviewPreferences(settings);
            expect(restored.theme == ThemePreference::system);
            expect(restored.continuePlayback);
        }
    }

    /// Checks that the settings selector shows the saved theme silently
    /// and reports a choice with the other preferences.
    void testSelector()
    {
        beginTest("The settings selector shows the saved theme and reports every choice");
        juce::AudioDeviceManager manager;
        AudioSettingsComponent panel(manager);
        juce::ComboBox* selector = nullptr;
        const auto& content = *dynamic_cast<juce::Viewport&>(*panel.getChildComponent(0)).getViewedComponent();
        for (auto* child : content.getChildren()) {
            if (auto* combo = dynamic_cast<juce::ComboBox*>(child); combo != nullptr && combo->getName() == "Theme") {
                selector = combo;
            }
        }
        expect(selector != nullptr);
        if (selector == nullptr) {
            return;
        }
        AudioPreviewPreferences canonical {.showAlbumArtwork = false};
        int callbacks = 0;
        panel.setPreferencesChangedCallback([&](const AudioPreviewPreferences& changed) {
            ++callbacks;
            canonical = changed;
        });
        for (std::size_t index = 0; index < THEME_PREFERENCES.size(); ++index) {
            canonical.theme = THEME_PREFERENCES[index];
            panel.setPreferences(canonical);
            expectEquals(callbacks, static_cast<int>(index));
            expectEquals(selector->getText(), themePreferenceLabel(canonical.theme));
            const auto selectedIndex = (index + 1) % THEME_PREFERENCES.size();
            // Invoke synchronously because the lightweight runner has no message dispatch loop.
            selector->setSelectedItemIndex(static_cast<int>(selectedIndex), juce::dontSendNotification);
            selector->onChange();
            expectEquals(callbacks, static_cast<int>(index) + 1);
            expect(canonical.theme == THEME_PREFERENCES[selectedIndex]);
            expect(!canonical.showAlbumArtwork);
        }
    }
};

/// Creates the theme suite without static test construction.
std::unique_ptr<juce::UnitTest> createThemeTests()
{
    return std::make_unique<ThemeTests>();
}
}  // namespace audiobatch::tests
