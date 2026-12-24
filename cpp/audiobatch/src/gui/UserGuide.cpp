/// Writes the embedded user guide to a temporary file and opens it in the default browser.

#include "gui/UserGuide.h"

#include "BinaryData.h"
#include "utils/Log.h"
#include "utils/StringFormat.h"
#include "utils/version.h"

#include <cstddef>
#include <optional>

namespace audiobatch
{
namespace
{
/// Returns the file name of the guide, which has the version, so another version does not replace the file.
juce::String guideFileName()
{
    return utils::format("AudioBatch-User-Guide-{}.html", version::VERSION_NUMBER);
}
}  // namespace

/// Writes the page into a directory, replacing an earlier copy, and returns the file unless that failed.
std::optional<juce::File> writeUserGuide(const juce::File& directory)
{
    auto file = directory.getChildFile(guideFileName());
    if (directory.createDirectory().failed()
        || !file.replaceWithData(
            BinaryData::AudioBatchUserGuide_html, static_cast<std::size_t>(BinaryData::AudioBatchUserGuide_htmlSize)
        ))
    {
        return std::nullopt;
    }
    return file;
}

/// Opens the guide in the default browser. A failure shows the path, so the user can open or free the file by hand.
void openUserGuide(juce::Component* owner)
{
    const auto directory = juce::File::getSpecialLocation(juce::File::tempDirectory);
    const auto file = writeUserGuide(directory);
    if (file.has_value() && file->startAsProcess()) {
        return;
    }
    const auto message = utils::format(
        "Could not {} the user guide:\n{}",
        file.has_value() ? "open" : "write",
        directory.getChildFile(guideFileName()).getFullPathName()
    );
    utils::logError(message);
    juce::AlertWindow::showAsync(
        juce::MessageBoxOptions::makeOptionsOk(
            juce::MessageBoxIconType::WarningIcon, "User Guide", message, "OK", owner
        ),
        nullptr
    );
}
}  // namespace audiobatch
