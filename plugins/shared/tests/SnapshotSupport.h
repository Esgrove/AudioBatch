/// Declares the snapshot mode of the test executables:
/// the `--snapshots <directory>` option, runSnapshotMode, which each TestMain calls before the tests,
/// and writeSnapshot, which saves a real component as a PNG.
/// The pictures are for looking at a design by eye while changing it.
/// They are not tests, and no test reads or compares them.

#pragma once

#include <fmt/base.h>
#include <string_view>

#include <juce_core/juce_core.h>
#include <juce_graphics/juce_graphics.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <concepts>
#include <cstddef>
#include <cstdio>
#include <optional>
#include <span>

namespace esgrove::plugin_shared::test
{
/// Option of the test executables that writes the snapshots into the directory named after it instead of running tests.
constexpr std::string_view SNAPSHOTS_OPTION {"--snapshots"};
/// Image pixels per component pixel, so small text and thin strokes can be inspected.
constexpr float SNAPSHOT_SCALE {2.0F};
/// Exit code of a snapshot run without a directory, as for other usage errors.
constexpr int SNAPSHOT_USAGE_ERROR {2};

/// Saves the component as `<name>.png` in the directory, replacing an older picture, and prints the path.
/// The component is painted as it stands, so the caller sizes it and applies its theme first.
/// An OpenGL view is not captured, because its context draws outside the component painting.
/// Returns false when the file cannot be written.
inline bool writeSnapshot(juce::Component& component, const juce::File& directory, const juce::String& name)
{
    const auto image = component.createComponentSnapshot(component.getLocalBounds(), true, SNAPSHOT_SCALE);
    const auto file = directory.getChildFile(name + ".png");
    file.deleteFile();
    juce::FileOutputStream stream(file);
    if (!stream.openedOk() || !juce::PNGImageFormat().writeImageToStream(image, stream)) {
        fmt::print(stderr, "Failed to write {}\n", file.getFullPathName().toStdString());
        return false;
    }
    fmt::print("{}\n", file.getFullPathName().toStdString());
    return true;
}

/// Runs the snapshot mode when the arguments name it, and returns its exit code.
/// Returns nothing without the option, so the caller goes on to run the tests.
/// The writer receives the created directory and returns whether every picture was written.
/// A relative directory is taken from the working directory.
template<std::predicate<const juce::File&> Writer>
std::optional<int> runSnapshotMode(const std::span<char* const> arguments, const Writer& writer)
{
    for (std::size_t index = 1; index < arguments.size(); ++index) {
        if (std::string_view(arguments[index]) != SNAPSHOTS_OPTION) {
            continue;
        }
        if (index + 1 >= arguments.size()) {
            fmt::print(stderr, "Usage: {} <directory>\n", SNAPSHOTS_OPTION);
            return SNAPSHOT_USAGE_ERROR;
        }
        const auto directory
            = juce::File::getCurrentWorkingDirectory().getChildFile(juce::CharPointer_UTF8(arguments[index + 1]));
        if (const auto created = directory.createDirectory(); created.failed()) {
            fmt::print(stderr, "{}\n", created.getErrorMessage().toStdString());
            return 1;
        }
        return writer(directory) ? 0 : 1;
    }
    return std::nullopt;
}
}  // namespace esgrove::plugin_shared::test
