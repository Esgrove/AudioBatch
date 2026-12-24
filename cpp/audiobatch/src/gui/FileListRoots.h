/// The folders and files that the results list is built from.
/// Declares FileListRoots, which every scan of the main view reads its inputs from.
/// The rows that the scans find are in ResultsModel.

#pragma once

#include <JuceHeader.h>

namespace audiobatch
{
/// The folders and the individually added files of the list, in the order they were added.
/// No root is inside a listed folder, so a scan never collects a file twice.
class FileListRoots
{
public:
    [[nodiscard]] juce::Array<juce::File> add(const juce::Array<juce::File>& paths);
    [[nodiscard]] juce::Array<juce::File> getExisting() const;
    [[nodiscard]] const juce::Array<juce::File>& getFolders() const noexcept;

    [[nodiscard]] bool empty() const noexcept;

    void clear();
    void moveFile(const juce::File& source, const juce::File& output);
    void removeFiles(const juce::StringArray& fullPaths);
    void replace(const juce::Array<juce::File>& paths);

private:
    [[nodiscard]] bool covers(const juce::File& path) const;

    /// Files that were added on their own and are not inside a listed folder.
    juce::Array<juce::File> files;
    /// Folders that are scanned with their subfolders.
    juce::Array<juce::File> folders;
};
}  // namespace audiobatch
