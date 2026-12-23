/// Implements the active theme of a loaded plugin and the names that save a theme.

#include "plugin-shared/ui/Theme.h"

#include <juce_core/juce_core.h>

#include <atomic>

namespace esgrove::plugin_shared
{
namespace
{
/// Theme every editor of this loaded plugin draws with.
/// Editors change it on the message thread, and the render thread of the particles reads it for the plot surround.
std::atomic<Theme>& activeThemeStorage() noexcept
{
    static std::atomic<Theme> theme {Theme::dark};
    return theme;
}
}  // namespace

/// Returns the colours of the active theme. Safe to call from any thread.
const Palette& activePalette() noexcept
{
    return paletteOf(activeTheme());
}

/// Returns the colours of one theme.
const Palette& paletteOf(const Theme theme) noexcept
{
    switch (theme) {
        case Theme::dark:
            return DARK_PALETTE;
        case Theme::light:
            return LIGHT_PALETTE;
    }
    return DARK_PALETTE;
}

/// Returns the name that saves a theme.
juce::String themeName(const Theme theme)
{
    switch (theme) {
        case Theme::dark:
            return DARK_THEME_NAME;
        case Theme::light:
            return LIGHT_THEME_NAME;
    }
    return DARK_THEME_NAME;
}

/// Returns the theme every editor of this loaded plugin draws with. Safe to call from any thread.
Theme activeTheme() noexcept
{
    return activeThemeStorage().load(std::memory_order_relaxed);
}

/// Returns the theme a saved name selects, and dark for a missing or unknown name.
Theme themeFromName(const juce::String& name)
{
    return name == LIGHT_THEME_NAME ? Theme::light : Theme::dark;
}

/// Selects the theme for every editor of this loaded plugin.
/// Colours a component already holds change only when its editor applies the theme again.
void setActiveTheme(const Theme theme) noexcept
{
    activeThemeStorage().store(theme, std::memory_order_relaxed);
}
}  // namespace esgrove::plugin_shared
