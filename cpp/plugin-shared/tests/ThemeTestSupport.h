/// Shares ScopedTheme and the WCAG contrast ratio between the theme tests of both plugins.

#pragma once

#include "plugin-shared/ui/Theme.h"

#include <juce_core/juce_core.h>

#include <algorithm>
#include <cmath>

namespace esgrove::plugin_shared::test
{
/// Selects a theme for one test and restores the dark theme when the test ends,
/// so the active theme of the test process never leaks into another test.
class ScopedTheme final
{
public:
    /// Selects the theme. The editor under test still applies it through its applyTheme.
    explicit ScopedTheme(const Theme theme)
    {
        setActiveTheme(theme);
    }

    /// Restores the dark theme every other test expects.
    ~ScopedTheme()
    {
        setActiveTheme(Theme::dark);
    }

    ScopedTheme(const ScopedTheme&) = delete;
    ScopedTheme(ScopedTheme&&) = delete;
    ScopedTheme& operator=(const ScopedTheme&) = delete;
    ScopedTheme& operator=(ScopedTheme&&) = delete;
};

/// Returns the WCAG 2 relative luminance of an opaque ARGB colour, from 0 for black to 1 for white.
inline double relativeLuminance(const juce::uint32 argb)
{
    const auto linear = [](const juce::uint32 channel) {
        const double value = static_cast<double>(channel & 0xffU) / 255.0;
        return value <= 0.039'28 ? value / 12.92 : std::pow((value + 0.055) / 1.055, 2.4);
    };
    return 0.2126 * linear(argb >> 16U) + 0.7152 * linear(argb >> 8U) + 0.0722 * linear(argb);
}

/// Returns the WCAG 2 contrast ratio of two opaque ARGB colours, from 1 for equal colours to 21 for black on white.
inline double contrastRatio(const juce::uint32 first, const juce::uint32 second)
{
    const double lighter = std::max(relativeLuminance(first), relativeLuminance(second));
    const double darker = std::min(relativeLuminance(first), relativeLuminance(second));
    return (lighter + 0.05) / (darker + 0.05);
}
}  // namespace esgrove::plugin_shared::test
