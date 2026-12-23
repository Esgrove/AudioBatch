/// Implements ThemePreference: reading and writing the shared preference file, its text format,
/// and telling the editors of this loaded plugin when the theme changed.

#include "plugin-shared/ui/ThemePreference.h"

#include "plugin-shared/ui/Theme.h"
#include <string_view>

#include <juce_core/juce_core.h>

#include <array>
#include <cstddef>
#include <optional>
#include <utility>

namespace esgrove::plugin_shared
{
namespace
{
/// Folder and name of the preference file below the user's application data folder.
constexpr auto PREFERENCE_FILE_PATH {"esgrove/PluginPreferences.txt"};
/// Key of the line that holds the theme name.
constexpr std::string_view THEME_KEY {"theme"};
/// Characters ignored around a key and a value.
constexpr std::string_view BLANKS {" \t\r"};
/// How often the file is read again while an editor listens, in milliseconds,
/// which bounds how long another plugin or process takes to follow a change.
constexpr int THEME_POLL_MILLISECONDS {1000};

/// Returns a text without the blanks at its ends.
constexpr std::string_view trimmed(const std::string_view text) noexcept
{
    const auto first = text.find_first_not_of(BLANKS);
    if (first == std::string_view::npos) {
        return {};
    }
    return text.substr(first, text.find_last_not_of(BLANKS) - first + 1);
}

/// Holds the file that replaces the default one for the shared preference of a test process.
std::optional<juce::File>& sharedFileOverride()
{
    static std::optional<juce::File> file;
    return file;
}

/// Reads the theme a preference file holds.
/// A missing, oversized, or unreadable file selects the dark theme.
Theme readTheme(const juce::File& file)
{
    if (!file.existsAsFile() || file.getSize() > MAX_THEME_PREFERENCE_BYTES) {
        return Theme::dark;
    }
    juce::FileInputStream stream(file);
    if (!stream.openedOk()) {
        return Theme::dark;
    }
    std::array<char, MAX_THEME_PREFERENCE_BYTES> bytes {};
    const int count = stream.read(bytes.data(), MAX_THEME_PREFERENCE_BYTES);
    if (count <= 0) {
        return Theme::dark;
    }
    return themeFromPreferenceText(std::string_view(bytes.data(), static_cast<std::size_t>(count)));
}
}  // namespace

/// Opens the shared preference of this loaded plugin: the default file, or the one a test process set.
/// juce::SharedResourcePointer creates it for the first editor and destroys it after the last.
ThemePreference::ThemePreference() : ThemePreference(sharedFileOverride().value_or(defaultFile())) {}

/// Opens a preference file and selects its theme as the active one. No file keeps the active theme.
ThemePreference::ThemePreference(juce::File preferenceFile) : file(std::move(preferenceFile))
{
    refresh();
}

/// Stops reading the file. The active theme stays as it is.
ThemePreference::~ThemePreference()
{
    stopTimer();
}

/// Returns the preference file in native user storage, next to the plugins' preset libraries.
/// A sandboxed plugin gets the file of its own container.
juce::File ThemePreference::defaultFile()
{
#if JUCE_MAC
    return juce::File::getSpecialLocation(juce::File::userHomeDirectory)
        .getChildFile("Library/Application Support")
        .getChildFile(PREFERENCE_FILE_PATH);
#else
    return juce::File::getSpecialLocation(juce::File::userApplicationDataDirectory).getChildFile(PREFERENCE_FILE_PATH);
#endif
}

/// Replaces the file of every shared preference created afterwards.
/// Test processes call it before they create an editor, with no file,
/// so editors under test neither read nor write the user's preference.
void ThemePreference::setSharedFile(const juce::File& file)
{
    sharedFileOverride() = file;
}

/// Selects a theme for every editor of both plugins: it becomes the active theme, the listeners are told,
/// and the file is replaced as a whole, so another reader sees the earlier or the new theme.
/// When the file cannot be written the theme still applies to this loaded plugin, and the failure is returned.
juce::Result ThemePreference::select(const Theme theme)
{
    auto result = juce::Result::ok();
    if (file != juce::File()) {
        const auto directory = file.getParentDirectory();
        if (const auto created = directory.createDirectory(); created.failed()) {
            result = created;
        } else if (!file.replaceWithText(themePreferenceText(theme), false, false, "\n")) {
            result = juce::Result::fail("Could not write " + file.getFullPathName());
        }
        persistent = result.wasOk();
    }
    apply(theme);
    return result;
}

/// Adds an editor that follows the preference, and starts reading the file again at intervals.
/// The listener must remove itself before it is destroyed.
void ThemePreference::addListener(ThemeListener& listener)
{
    listeners.add(&listener);
    if (!isTimerRunning()) {
        startTimer(THEME_POLL_MILLISECONDS);
    }
}

/// Reads the file again and applies its theme when it differs from the active one,
/// which is how a change made by the other plugin or another process arrives.
/// A preference without a file, or one whose file could not be written, keeps the active theme.
void ThemePreference::refresh()
{
    if (file != juce::File() && persistent) {
        apply(readTheme(file));
    }
}

/// Removes an editor, and stops reading the file once no editor listens.
void ThemePreference::removeListener(ThemeListener& listener)
{
    listeners.remove(&listener);
    if (listeners.isEmpty()) {
        stopTimer();
    }
}

/// Makes a theme the active one and tells the listeners, unless it already is.
void ThemePreference::apply(const Theme theme)
{
    if (theme == activeTheme()) {
        return;
    }
    setActiveTheme(theme);
    listeners.call([](ThemeListener& listener) { listener.themeChanged(); });
}

/// Follows changes other plugins and processes wrote to the file.
void ThemePreference::timerCallback()
{
    refresh();
}

/// Returns the text of a preference file that holds a theme: one "theme=" line with the theme's name.
juce::String themePreferenceText(const Theme theme)
{
    return juce::String(THEME_KEY.data(), THEME_KEY.size()) + "=" + themeName(theme) + "\n";
}

/// Returns the theme the text of a preference file selects: the value of its first "theme=" line.
/// Blanks around the key and the value are ignored, and other lines are skipped.
/// Text without such a line, or with an unknown name, selects the dark theme.
/// It reads the bytes as they are, so any input is safe, including text that is not valid UTF-8.
Theme themeFromPreferenceText(std::string_view text) noexcept
{
    while (!text.empty()) {
        const auto lineEnd = text.find('\n');
        const auto line = text.substr(0, lineEnd);
        text = lineEnd == std::string_view::npos ? std::string_view {} : text.substr(lineEnd + 1);
        const auto separator = line.find('=');
        if (separator == std::string_view::npos || trimmed(line.substr(0, separator)) != THEME_KEY) {
            continue;
        }
        return trimmed(line.substr(separator + 1)) == LIGHT_THEME_NAME ? Theme::light : Theme::dark;
    }
    return Theme::dark;
}
}  // namespace esgrove::plugin_shared
