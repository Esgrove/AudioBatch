/// Declares Theme and Palette, the dark and light colour roles of the ImageControl and MS Control editors,
/// and the active theme that every editor of one loaded plugin draws with.

#pragma once

#include <juce_core/juce_core.h>

namespace esgrove::plugin_shared
{
/// Colour theme of the editors. Saved by name, and states without a valid name use dark.
enum class Theme {
    dark,
    light,
};

/// Opaque ARGB colours of one theme, named by their role, so the same role reads well in either theme.
/// The dark values are the palette the editors share with the AudioBatch application.
struct Palette final {
    /// Window background behind every panel.
    juce::uint32 window;
    /// Background of panels, band strips, callouts, and alerts.
    juce::uint32 panel;
    /// Background of value boxes, graphs, and tooltip bubbles.
    juce::uint32 field;
    /// Surface of buttons, slider and meter tracks, and outlines.
    juce::uint32 control;
    /// Ticks, grips, and unselected indicators.
    juce::uint32 muted;
    /// Secondary text: section headings, scale numbers, readouts, and resting icons.
    juce::uint32 textSecondary;
    /// Ordinary text.
    juce::uint32 text;
    /// Emphasised text, titles, slider thumbs, and hovered icons.
    juce::uint32 textStrong;
    /// Text on a control filled with the accent or the alert colour.
    juce::uint32 onAccent;
    /// Accent of selected controls, slider fills, and the Mid meter.
    juce::uint32 accent;
    /// The Side meter.
    juce::uint32 side;
    /// Levels over 0 dBFS, negative correlation, and Bypass.
    juce::uint32 alert;
    /// Warnings, crossover lines, soloed bands, and Delta.
    juce::uint32 caution;
};

/// Names one colour of a palette.
/// A component keeps a role instead of a colour where it must follow the active theme.
enum class ColourRole {
    window,
    panel,
    field,
    control,
    muted,
    textSecondary,
    text,
    textStrong,
    onAccent,
    accent,
    side,
    alert,
    caution,
};

/// Returns the colour a palette gives a role, as opaque ARGB.
[[nodiscard]] constexpr juce::uint32 paletteColour(const Palette& palette, const ColourRole role) noexcept
{
    switch (role) {
        case ColourRole::window:
            return palette.window;
        case ColourRole::panel:
            return palette.panel;
        case ColourRole::field:
            return palette.field;
        case ColourRole::control:
            return palette.control;
        case ColourRole::muted:
            return palette.muted;
        case ColourRole::textSecondary:
            return palette.textSecondary;
        case ColourRole::text:
            return palette.text;
        case ColourRole::textStrong:
            return palette.textStrong;
        case ColourRole::onAccent:
            return palette.onAccent;
        case ColourRole::accent:
            return palette.accent;
        case ColourRole::side:
            return palette.side;
        case ColourRole::alert:
            return palette.alert;
        case ColourRole::caution:
            return palette.caution;
    }
    return palette.text;
}

/// The dark theme, the same greys and accents as the AudioBatch application.
constexpr Palette DARK_PALETTE {
    .window = 0xff121315,
    .panel = 0xff1A1C20,
    .field = 0xff202329,
    .control = 0xff30343C,
    .muted = 0xff686F79,
    .textSecondary = 0xffAAB0B9,
    .text = 0xffDCE0E5,
    .textStrong = 0xffF3F5F7,
    .onAccent = 0xffF3F5F7,
    .accent = 0xff76A8DA,
    .side = 0xff69B786,
    .alert = 0xffDD8B65,
    .caution = 0xffCEAF6C,
};

/// The light theme: the same roles on light greys, with accents darkened to keep their contrast.
constexpr Palette LIGHT_PALETTE {
    .window = 0xffE4E7EC,
    .panel = 0xffF4F5F7,
    .field = 0xffFFFFFF,
    .control = 0xffCDD2DA,
    .muted = 0xff7A828D,
    .textSecondary = 0xff59616C,
    .text = 0xff2B2F36,
    .textStrong = 0xff15171A,
    .onAccent = 0xffFFFFFF,
    .accent = 0xff2F6FB5,
    .side = 0xff2E8053,
    .alert = 0xffC25A30,
    .caution = 0xff97700F,
};

/// Colours of everything drawn over the spectrogram plot, which stays dark in every theme,
/// because its particles add light to a near-black background.
constexpr Palette PLOT_PALETTE {DARK_PALETTE};
/// Near-black background of a particle plot in every theme, which the renderer
/// and components that paint a plot themselves share.
constexpr juce::uint32 PLOT_BACKGROUND {0xff050608};

/// Name that saves the dark theme.
constexpr auto DARK_THEME_NAME {"dark"};
/// Name that saves the light theme.
constexpr auto LIGHT_THEME_NAME {"light"};

[[nodiscard]] const Palette& activePalette() noexcept;
[[nodiscard]] const Palette& paletteOf(Theme theme) noexcept;
[[nodiscard]] juce::String themeName(Theme theme);
[[nodiscard]] Theme activeTheme() noexcept;
[[nodiscard]] Theme themeFromName(const juce::String& name);
void setActiveTheme(Theme theme) noexcept;
}  // namespace esgrove::plugin_shared
