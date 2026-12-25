/// Declares the dark and light themes of the application, their palettes of colour roles,
/// and the theme preference that follows the system or selects one theme.
/// The components read their colours from the palette of the active theme.

#pragma once

#include <JuceHeader.h>

#include <array>
#include <cstdint>

namespace audiobatch
{
/// Colour theme that the interface draws with.
enum class Theme : std::uint8_t { dark, light };

/// Saved choice of the theme. The system choice follows the appearance of macOS or Windows while the application runs.
enum class ThemePreference : std::uint8_t { system, dark, light };

/// Colours of one theme, named by their role, so the same role reads well in either theme.
/// They are opaque, except for the header of the dark results table, which is translucent over the window.
/// The Rust application uses the same values,
/// and the roles that ImageControl and MS Control share have the values of their themes.
struct Palette {
    /// Window and title bar background.
    juce::Colour window;
    /// Background of panels, menus, dialogs, and even table rows.
    juce::Colour panel;
    /// Background of value boxes, cards, the waveform, tooltips, and odd table rows.
    juce::Colour field;
    /// Surface of buttons, slider tracks, and outlines.
    juce::Colour control;
    /// Inactive text, scroll bars, and neutral fills.
    juce::Colour muted;
    /// Secondary text, captions, and icons.
    juce::Colour textSecondary;
    /// Ordinary text.
    juce::Colour text;
    /// Emphasised text, values, and slider thumbs.
    juce::Colour textStrong;
    /// Text on a selected, starting, stopping, or closing control.
    juce::Colour onAccent;
    /// Text on the primary action button, which the accent fills.
    juce::Colour onPrimary;
    /// Accent of the waveform, selection, and progress.
    juce::Colour accent;
    /// The button that starts playback.
    juce::Colour success;
    /// True-peak overloads, invalid input, and the hovered close button.
    juce::Colour alert;
    /// Sample-peak overloads.
    juce::Colour caution;
    /// Errors and the button that stops playback.
    juce::Colour danger;
    /// The loudness curve and the messages of failed files, which stand out from the accent.
    juce::Colour vivid;
    /// Base of the translucent lines, labels, and table text that contrast with the backgrounds.
    juce::Colour overlay;
    /// Outline that separates the loudness curve from the waveform under it.
    juce::Colour curveOutline;
    /// Fill of the bar that sets the normalization target.
    juce::Colour targetFill;
    /// Background of the header of the results table.
    juce::Colour tableHeader;
    /// Lines between and below the column titles.
    juce::Colour tableHeaderOutline;
    /// Column titles.
    juce::Colour tableHeaderText;
};

/// Theme preferences in the order of the menu and the settings selector.
constexpr std::array THEME_PREFERENCES {ThemePreference::system, ThemePreference::dark, ThemePreference::light};

[[nodiscard]] const Palette& activePalette() noexcept;
[[nodiscard]] const Palette& paletteOf(Theme theme) noexcept;
[[nodiscard]] const Palette& plotPalette() noexcept;

[[nodiscard]] juce::String themePreferenceLabel(ThemePreference preference);
[[nodiscard]] juce::String themePreferenceName(ThemePreference preference);

[[nodiscard]] Theme activeTheme() noexcept;
[[nodiscard]] Theme resolveTheme(ThemePreference preference, bool systemIsDark) noexcept;
[[nodiscard]] ThemePreference themePreferenceFromName(const juce::String& name);

void applyNativeAppearance(ThemePreference preference);
void setActiveTheme(Theme theme) noexcept;
}  // namespace audiobatch
