/// Implements writing the embedded user guide to a temporary file, opening it, and the button for it.

#include "plugin-shared/ui/UserGuide.h"

#include "plugin-shared/ui/SettingsControls.h"

#include <functional>
#include <optional>

namespace esgrove::plugin_shared
{
namespace
{
/// Returns the file name of a guide, such as "MS-Control-User-Guide-1.2.0.html".
juce::String guideFileName(const UserGuide& guide)
{
    return juce::File::createLegalFileName(guide.name.replaceCharacter(' ', '-') + "-User-Guide-" + guide.version)
        + ".html";
}

/// Writes the guide to the temporary directory and opens it with the application for HTML files, the default browser.
/// A failure shows the path, so the user can open or free it by hand.
void openUserGuide(const UserGuide& guide, juce::Component* owner)
{
    const auto directory = juce::File::getSpecialLocation(juce::File::tempDirectory);
    const auto file = writeUserGuide(guide, directory);
    if (file.has_value() && file->startAsProcess()) {
        return;
    }
    const auto path = directory.getChildFile(guideFileName(guide)).getFullPathName();
    juce::NativeMessageBox::showMessageBoxAsync(
        juce::MessageBoxIconType::WarningIcon,
        guide.name,
        (file.has_value() ? "Could not open the user guide:\n" : "Could not write the user guide:\n") + path,
        owner
    );
}
}  // namespace

/// Writes the page into a directory, replacing an earlier copy, and returns the file unless that failed.
std::optional<juce::File> writeUserGuide(const UserGuide& guide, const juce::File& directory)
{
    auto file = directory.getChildFile(guideFileName(guide));
    if (directory.createDirectory().failed() || !file.replaceWithData(guide.page.data(), guide.page.size())) {
        return std::nullopt;
    }
    return file;
}

/// Returns the action that opens a guide, or an empty function where the plugin cannot open it.
/// The owner is the parent of the message about a failure and may be destroyed before the action runs.
std::function<void()> userGuideOpener(const UserGuide& guide, juce::Component& owner)
{
    if constexpr (USER_GUIDE_AVAILABLE) {
        return [guide, safeOwner = juce::Component::SafePointer<juce::Component>(&owner)] {
            openUserGuide(guide, safeOwner.getComponent());
        };
    } else {
        juce::ignoreUnused(guide, owner);
        return {};
    }
}

/// Labels the button for the guide of a plugin.
UserGuideButton::UserGuideButton(const UserGuide& guide) : juce::TextButton("User guide")
{
    identifySettingsControl(*this, "openUserGuide", "Open the user guide");
    setTooltip("Open the user guide in the browser, with instructions, recommendations, and the calculations.");
    onClick = userGuideOpener(guide, *this);
}
}  // namespace esgrove::plugin_shared
