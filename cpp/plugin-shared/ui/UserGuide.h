/// Declares the user guide of a plugin: UserGuide, the HTML page that is embedded in the plugin,
/// the functions that write and open it, and UserGuideButton, the way to it from the settings of both plugins.

#pragma once

#include <string_view>

#include <juce_events/juce_events.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <functional>
#include <optional>

namespace esgrove::plugin_shared
{
/// Whether the plugin can open its guide.
/// The sandbox of an AUv3 keeps other applications from reading a file that the plugin writes.
#if JucePlugin_Build_AUv3
constexpr bool USER_GUIDE_AVAILABLE {false};
#else
constexpr bool USER_GUIDE_AVAILABLE {true};
#endif

/// The embedded guide of one plugin. The page is static data, so a copy of this stays valid.
struct UserGuide {
    /// Name of the plugin, which starts the name of the written file.
    juce::String name;
    /// Version of the plugin, so another version does not replace the file.
    juce::String version;
    /// UTF-8 text of the page, which needs no other files.
    std::string_view page;
};

[[nodiscard]] std::optional<juce::File> writeUserGuide(const UserGuide& guide, const juce::File& directory);
[[nodiscard]] std::function<void()> userGuideOpener(const UserGuide& guide, juce::Component& owner);

/// A button that opens the guide of the plugin.
class UserGuideButton final : public juce::TextButton
{
public:
    explicit UserGuideButton(const UserGuide& guide);
};
}  // namespace esgrove::plugin_shared
