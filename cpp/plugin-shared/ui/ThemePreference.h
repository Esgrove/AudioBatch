/// Declares ThemePreference, the theme
/// that every instance of both plugins shares through one small file in the user's folder,
/// its text format, and ThemeListener, which the editors implement to follow it.

#pragma once

#include "plugin-shared/ui/Theme.h"
#include <string_view>

#include <juce_core/juce_core.h>
#include <juce_events/juce_events.h>

namespace esgrove::plugin_shared
{
/// Largest preference file that is read, in bytes. A larger file counts as unreadable and selects the dark theme.
constexpr int MAX_THEME_PREFERENCE_BYTES {4096};

/// Follows the theme preference. An editor applies the active theme when it is told the theme changed.
class ThemeListener
{
public:
    ThemeListener() = default;

    virtual ~ThemeListener() = default;

    ThemeListener(const ThemeListener&) = delete;
    ThemeListener(ThemeListener&&) = delete;
    ThemeListener& operator=(const ThemeListener&) = delete;
    ThemeListener& operator=(ThemeListener&&) = delete;

    /// Called on the message thread after the active theme changed.
    virtual void themeChanged() = 0;
};

/// The theme preference of the user, which is not part of any host state, preset, or undo history.
/// It lives in one file that ImageControl and MS Control both read,
/// so choosing a theme in one editor changes every editor of both plugins.
/// Each editor holds the preference of its loaded plugin through a juce::SharedResourcePointer.
/// Editors of the same loaded plugin change at once through their listeners.
/// The other plugin and other processes follow within about a second,
/// because the preference reads the file again at intervals while an editor listens.
/// A missing, unreadable, or malformed file selects the dark theme.
/// All of it runs on the message thread.
class ThemePreference final : private juce::Timer
{
public:
    ThemePreference();
    explicit ThemePreference(juce::File preferenceFile);

    ~ThemePreference() override;

    ThemePreference(const ThemePreference&) = delete;
    ThemePreference(ThemePreference&&) = delete;
    ThemePreference& operator=(const ThemePreference&) = delete;
    ThemePreference& operator=(ThemePreference&&) = delete;

    [[nodiscard]] static juce::File defaultFile();
    static void setSharedFile(const juce::File& file);

    juce::Result select(Theme theme);
    void addListener(ThemeListener& listener);
    void refresh();
    void removeListener(ThemeListener& listener);

private:
    void apply(Theme theme);

    void timerCallback() override;

    /// The preference file, or no file for a preference that only lives in this process.
    juce::File file;
    /// The editors that follow the preference. They remove themselves before they are destroyed.
    juce::ListenerList<ThemeListener> listeners;
    /// Whether the file holds the theme, which stops once a write failed,
    /// so the chosen theme stays for this process instead of reverting to the file's.
    bool persistent {true};
};

[[nodiscard]] juce::String themePreferenceText(Theme theme);
[[nodiscard]] Theme themeFromPreferenceText(std::string_view text) noexcept;
}  // namespace esgrove::plugin_shared
