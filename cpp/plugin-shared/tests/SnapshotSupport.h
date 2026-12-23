/// Declares the snapshot mode of the test executables:
/// the `--snapshots <directory>` option with its `--size` and `--scale` selections,
/// runSnapshotMode, which each TestMain calls before the tests,
/// and writeSnapshot, which saves a real component as a PNG.
/// The pictures are for looking at a design by eye while changing it.
/// They are not tests, and no test reads or compares them.

#pragma once

#include "plugin-shared/ui/EditorScale.h"
#include <fmt/base.h>
#include <string_view>

#include <juce_core/juce_core.h>
#include <juce_data_structures/juce_data_structures.h>
#include <juce_graphics/juce_graphics.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <array>
#include <concepts>
#include <cstddef>
#include <cstdio>
#include <iterator>
#include <optional>
#include <span>
#include <utility>
#include <vector>

namespace esgrove::plugin_shared::test
{
/// A named content size that `--size` selects, in logical pixels before the editor scale.
struct SnapshotSizePreset {
    /// Name on the command line and in the file names.
    std::string_view name;
    /// Requested content width, or 0 for the editor's default size.
    int width {0};
    /// Requested content height, or 0 for the editor's default size.
    int height {0};
};

/// A content size to take the pictures at, in logical pixels before the editor scale.
/// Each editor clamps it to its own limits, so a size outside them gives the nearest size the editor allows.
struct SnapshotSize {
    /// Name in the file names: a preset name, or the size as `<width>x<height>`.
    juce::String name;
    /// Requested content width, or 0 for the editor's default size.
    int width {0};
    /// Requested content height, or 0 for the editor's default size.
    int height {0};
};

/// What a snapshot run writes, and where.
struct SnapshotOptions {
    /// Directory of the pictures, which exists when the writer runs.
    juce::File directory;
    /// Content sizes to write every editor picture at.
    std::vector<SnapshotSize> sizes;
    /// Editor scales in percent to write every picture at.
    std::vector<int> scales;
};

/// Option of the test executables that writes the snapshots into the directory named after it instead of running tests.
constexpr std::string_view SNAPSHOTS_OPTION {"--snapshots"};
/// Option that selects the content sizes of a snapshot run.
constexpr std::string_view SNAPSHOT_SIZE_OPTION {"--size"};
/// Option that selects the editor scales of a snapshot run.
constexpr std::string_view SNAPSHOT_SCALE_OPTION {"--scale"};
/// Selects every preset size, or every editor scale.
constexpr std::string_view SNAPSHOT_ALL {"all"};
/// Size of a run without `--size`, the editor's default size.
constexpr std::string_view DEFAULT_SNAPSHOT_SIZE {"medium"};
/// Scale of a run without `--scale`, the editor's default scale.
constexpr std::string_view DEFAULT_SNAPSHOT_SCALE {"100"};
/// The preset sizes: the smallest size the editor allows, its default size, and a Full HD window.
/// The small size asks for one pixel, which every editor raises to its minimum.
constexpr std::array SNAPSHOT_SIZE_PRESETS {
    SnapshotSizePreset {.name = "small", .width = 1, .height = 1},
    SnapshotSizePreset {.name = "medium", .width = 0, .height = 0},
    SnapshotSizePreset {.name = "large", .width = 1920, .height = 1080},
};
/// Longest content side a custom size may ask for, in logical pixels.
constexpr int MAX_SNAPSHOT_LENGTH {8192};
/// Exit code of a snapshot run with invalid arguments, as for other usage errors.
constexpr int SNAPSHOT_USAGE_ERROR {2};

/// Prints how to run the snapshot mode to the standard error stream.
inline void printSnapshotUsage()
{
    fmt::print(
        stderr,
        "Usage: --snapshots <directory> [--size <sizes>] [--scale <scales>]\n"
        "  --size   small, medium, large, <width>x<height>, or all, separated by commas (default medium)\n"
        "  --scale  100, 125, 150, 200, or all, separated by commas (default 100)\n"
    );
}

/// Parses a positive length of a custom size, at most MAX_SNAPSHOT_LENGTH, or returns nothing.
inline std::optional<int> snapshotLength(const juce::String& text)
{
    if (text.isEmpty() || text.length() > 4 || !text.containsOnly("0123456789")) {
        return std::nullopt;
    }
    const int length = text.getIntValue();
    return length > 0 && length <= MAX_SNAPSHOT_LENGTH ? std::optional<int>(length) : std::nullopt;
}

/// Parses the comma-separated sizes of `--size`, or returns nothing when one of them is not a size.
inline std::optional<std::vector<SnapshotSize>> snapshotSizes(const std::string_view text)
{
    std::vector<SnapshotSize> sizes;
    const auto add = [&sizes](const SnapshotSizePreset& preset) {
        sizes.push_back({
            .name = juce::String(preset.name.data(), preset.name.size()),
            .width = preset.width,
            .height = preset.height,
        });
    };
    for (const auto& token : juce::StringArray::fromTokens(juce::String(text.data(), text.size()), ",", "")) {
        const auto name = token.toStdString();
        if (name == SNAPSHOT_ALL) {
            std::ranges::for_each(SNAPSHOT_SIZE_PRESETS, add);
            continue;
        }
        const auto preset = static_cast<std::size_t>(std::ranges::distance(
            SNAPSHOT_SIZE_PRESETS.begin(), std::ranges::find(SNAPSHOT_SIZE_PRESETS, name, &SnapshotSizePreset::name)
        ));
        if (preset < SNAPSHOT_SIZE_PRESETS.size()) {
            add(SNAPSHOT_SIZE_PRESETS.at(preset));
            continue;
        }
        const auto width = snapshotLength(token.upToFirstOccurrenceOf("x", false, false));
        const auto height = snapshotLength(token.fromFirstOccurrenceOf("x", false, false));
        if (!width.has_value() || !height.has_value()) {
            return std::nullopt;
        }
        sizes.push_back({.name = token, .width = *width, .height = *height});
    }
    return sizes.empty() ? std::nullopt : std::optional(sizes);
}

/// Parses the comma-separated editor scales of `--scale`, or returns nothing when one of them is not a scale choice.
inline std::optional<std::vector<int>> snapshotScales(const std::string_view text)
{
    std::vector<int> scales;
    for (const auto& token : juce::StringArray::fromTokens(juce::String(text.data(), text.size()), ",", "")) {
        if (token.toStdString() == SNAPSHOT_ALL) {
            scales.insert(scales.end(), EDITOR_SCALES.begin(), EDITOR_SCALES.end());
            continue;
        }
        const auto percent = snapshotLength(token);
        if (!percent.has_value() || !std::ranges::contains(EDITOR_SCALES, *percent)) {
            return std::nullopt;
        }
        scales.push_back(*percent);
    }
    return scales.empty() ? std::nullopt : std::optional(scales);
}

/// Stores a content size and an editor scale in an editor state, as a saved project would hold them,
/// so the next editor created for the state opens with them and clamps the size to its limits.
/// A size of 0 removes the saved size, which gives the editor's default size.
inline void requestSnapshotLayout(
    juce::ValueTree& editorState,
    const SnapshotSize& size,
    const int scalePercent,
    const juce::Identifier& widthProperty,
    const juce::Identifier& heightProperty
)
{
    editorState.setProperty(EDITOR_SCALE_PROPERTY, scalePercent, nullptr);
    if (size.width > 0 && size.height > 0) {
        editorState.setProperty(widthProperty, size.width, nullptr);
        editorState.setProperty(heightProperty, size.height, nullptr);
    } else {
        editorState.removeProperty(widthProperty, nullptr);
        editorState.removeProperty(heightProperty, nullptr);
    }
}

/// Saves the component as `<name>.png` in the directory, replacing an older picture, and prints the path.
/// The component is painted as it stands, so the caller sizes it and applies its theme first.
/// An editor already draws at its editor scale, and the image scale magnifies a component that has none of its own.
/// The particles are not captured, because their renderer draws outside the component painting.
/// Returns false when the file cannot be written.
inline bool writeSnapshot(
    juce::Component& component,
    const juce::File& directory,
    const juce::String& name,
    const float imageScale = 1.0F
)
{
    const auto image = component.createComponentSnapshot(component.getLocalBounds(), true, imageScale);
    const auto file = directory.getChildFile(name + ".png");
    file.deleteFile();
    juce::FileOutputStream stream(file);
    if (!stream.openedOk() || !juce::PNGImageFormat().writeImageToStream(image, stream)) {
        fmt::print(stderr, "Failed to write {}\n", file.getFullPathName().toStdString());
        return false;
    }
    fmt::print("{} ({}x{})\n", file.getFullPathName().toStdString(), image.getWidth(), image.getHeight());
    return true;
}

/// Runs the snapshot mode when the arguments name it, and returns its exit code.
/// Returns nothing without `--snapshots`, so the caller goes on to run the tests.
/// The writer receives the options with the created directory and returns whether every picture was written.
/// A relative directory is taken from the working directory.
template<std::predicate<const SnapshotOptions&> Writer>
std::optional<int> runSnapshotMode(const std::span<char* const> arguments, const Writer& writer)
{
    std::optional<std::string_view> directory;
    std::string_view sizes = DEFAULT_SNAPSHOT_SIZE;
    std::string_view scales = DEFAULT_SNAPSHOT_SCALE;
    bool requested = false;
    bool complete = true;
    for (std::size_t index = 1; index < arguments.size(); ++index) {
        const std::string_view argument(arguments[index]);
        const bool snapshots = argument == SNAPSHOTS_OPTION;
        requested = requested || snapshots;
        if (!snapshots && argument != SNAPSHOT_SIZE_OPTION && argument != SNAPSHOT_SCALE_OPTION) {
            continue;
        }
        if (index + 1 >= arguments.size()) {
            complete = false;
            break;
        }
        ++index;
        const std::string_view value(arguments[index]);
        if (snapshots) {
            directory = value;
        } else if (argument == SNAPSHOT_SIZE_OPTION) {
            sizes = value;
        } else {
            scales = value;
        }
    }
    if (!requested) {
        return std::nullopt;
    }
    auto parsedSizes = snapshotSizes(sizes);
    auto parsedScales = snapshotScales(scales);
    if (!complete || !directory.has_value() || !parsedSizes.has_value() || !parsedScales.has_value()) {
        printSnapshotUsage();
        return SNAPSHOT_USAGE_ERROR;
    }
    const SnapshotOptions options {
        .directory = juce::File::getCurrentWorkingDirectory().getChildFile(
            juce::String::fromUTF8(directory->data(), static_cast<int>(directory->size()))
        ),
        .sizes = std::move(*parsedSizes),
        .scales = std::move(*parsedScales),
    };
    if (const auto created = options.directory.createDirectory(); created.failed()) {
        fmt::print(stderr, "{}\n", created.getErrorMessage().toStdString());
        return 1;
    }
    return writer(options) ? 0 : 1;
}
}  // namespace esgrove::plugin_shared::test
