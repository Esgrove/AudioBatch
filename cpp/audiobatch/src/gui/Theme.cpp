/// Implements the palettes, the active theme, and the saved names and labels of the theme preference.
/// ThemeAppearance.mm applies the preference to the native windows on macOS.

#include "gui/Theme.h"

namespace audiobatch
{
namespace
{
/// Returns the theme that every component draws with, which only the message thread reads and changes.
Theme& activeThemeStorage() noexcept
{
    static Theme theme {Theme::dark};
    return theme;
}
}  // namespace

/// Returns the colours of the active theme.
const Palette& activePalette() noexcept
{
    return paletteOf(activeTheme());
}

/// Returns the colours of one theme.
/// The palettes are created on first use, because juce::Colour has no constexpr constructor.
const Palette& paletteOf(const Theme theme) noexcept
{
    static const Palette DARK {
        .window = juce::Colour {0xff121315},
        .panel = juce::Colour {0xff1A1C20},
        .field = juce::Colour {0xff202329},
        .control = juce::Colour {0xff30343C},
        .muted = juce::Colour {0xff686F79},
        .textSecondary = juce::Colour {0xffAAB0B9},
        .text = juce::Colour {0xffDCE0E5},
        .textStrong = juce::Colour {0xffF3F5F7},
        .onAccent = juce::Colour {0xffF3F5F7},
        .onPrimary = juce::Colour {0xff121315},
        .accent = juce::Colour {0xff76A8DA},
        .success = juce::Colour {0xff69B786},
        .alert = juce::Colour {0xffDD8B65},
        .caution = juce::Colour {0xffCEAF6C},
        .danger = juce::Colour {0xffD66565},
        .vivid = juce::Colour {0xffFF4500},
        .overlay = juce::Colour {0xffFFFFFF},
        .curveOutline = juce::Colour {0xff000000},
        .targetFill = juce::Colour {0xff686F79},
        .tableHeader = juce::Colours::white.withAlpha(0.6f),
        .tableHeaderOutline = juce::Colours::black.withAlpha(0.5f),
        .tableHeaderText = juce::Colour {0xff000000},
    };
    static const Palette LIGHT {
        .window = juce::Colour {0xffE4E7EC},
        .panel = juce::Colour {0xffF4F5F7},
        .field = juce::Colour {0xffFFFFFF},
        .control = juce::Colour {0xffCDD2DA},
        .muted = juce::Colour {0xff7A828D},
        .textSecondary = juce::Colour {0xff59616C},
        .text = juce::Colour {0xff2B2F36},
        .textStrong = juce::Colour {0xff15171A},
        .onAccent = juce::Colour {0xffFFFFFF},
        .onPrimary = juce::Colour {0xffFFFFFF},
        .accent = juce::Colour {0xff2F6FB5},
        .success = juce::Colour {0xff2E8053},
        .alert = juce::Colour {0xffC25A30},
        .caution = juce::Colour {0xff97700F},
        .danger = juce::Colour {0xffB83A3A},
        .vivid = juce::Colour {0xffD03800},
        .overlay = juce::Colour {0xff15171A},
        .curveOutline = juce::Colour {0xffFFFFFF},
        .targetFill = juce::Colour {0xffCDD2DA},
        .tableHeader = juce::Colour {0xffF4F5F7},
        .tableHeaderOutline = juce::Colour {0xffCDD2DA},
        .tableHeaderText = juce::Colour {0xff15171A},
    };
    return theme == Theme::light ? LIGHT : DARK;
}

/// Returns the colours of everything drawn over the spectrogram, which stays dark in every theme.
const Palette& plotPalette() noexcept
{
    return paletteOf(Theme::dark);
}

/// Returns the label that the menu and the settings selector show for a preference.
juce::String themePreferenceLabel(const ThemePreference preference)
{
    switch (preference) {
        case ThemePreference::system:
            return "System";
        case ThemePreference::dark:
            return "Dark";
        case ThemePreference::light:
            return "Light";
    }
    return {};
}

/// Returns the stable name that saves a preference.
juce::String themePreferenceName(const ThemePreference preference)
{
    switch (preference) {
        case ThemePreference::system:
            return "system";
        case ThemePreference::dark:
            return "dark";
        case ThemePreference::light:
            return "light";
    }
    return {};
}

/// Returns the theme every component draws with.
Theme activeTheme() noexcept
{
    return activeThemeStorage();
}

/// Returns the theme a preference selects under the given system appearance.
Theme resolveTheme(const ThemePreference preference, const bool systemIsDark) noexcept
{
    switch (preference) {
        case ThemePreference::system:
            return systemIsDark ? Theme::dark : Theme::light;
        case ThemePreference::dark:
            return Theme::dark;
        case ThemePreference::light:
            return Theme::light;
    }
    return Theme::dark;
}

/// Returns the preference a saved name selects, and the system preference for a missing or unknown name.
ThemePreference themePreferenceFromName(const juce::String& name)
{
    for (const auto preference : THEME_PREFERENCES) {
        if (name == themePreferenceName(preference)) {
            return preference;
        }
    }
    return ThemePreference::system;
}

#if !JUCE_MAC
/// Does nothing on Windows, where the application draws the title bars of its own windows.
void applyNativeAppearance(const ThemePreference preference)
{
    juce::ignoreUnused(preference);
}
#endif

/// Selects the theme for every component.
/// Colours that components and the look-and-feel already hold change only when they apply the palette again.
void setActiveTheme(const Theme theme) noexcept
{
    activeThemeStorage() = theme;
}
}  // namespace audiobatch
