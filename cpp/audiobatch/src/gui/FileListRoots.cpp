/// Implementation of FileListRoots.
/// Covers which added paths need a scan, how a folder absorbs the roots inside it,
/// and how an individually added file follows its converted output.

#include "gui/FileListRoots.h"

#include "utils/Log.h"

#include <algorithm>

namespace audiobatch
{
/// Adds folders and files, and returns the paths to scan for them, which are empty when nothing new was added.
/// A folder that already is a root or is inside one is skipped, and a new folder absorbs the roots inside it.
/// A new folder returns every root, so a scan that is still running can be replaced without losing its files.
/// A file inside a listed folder does not become a root, but is still scanned,
/// since it can be newer than the last scan of the folder.
juce::Array<juce::File> FileListRoots::add(const juce::Array<juce::File>& paths)
{
    juce::Array<juce::File> addedFiles;
    bool foldersChanged = false;

    for (const auto& path : paths) {
        const auto covered = covers(path);

        if (!path.isDirectory()) {
            if (!covered) {
                files.addIfNotAlreadyThere(path);
            }
            addedFiles.addIfNotAlreadyThere(path);
            continue;
        }

        if (covered) {
            utils::logInfo("Folder is already included in the roots: {}", path.getFullPathName().quoted());
            continue;
        }

        const auto isInside = [&path](const juce::File& root) { return root.isAChildOf(path); };
        files.removeIf(isInside);
        folders.removeIf(isInside);
        folders.add(path);
        foldersChanged = true;
    }

    return foldersChanged ? getExisting() : addedFiles;
}

/// Returns the roots that are still on disk, folders first, as the inputs of a recursive scan.
juce::Array<juce::File> FileListRoots::getExisting() const
{
    juce::Array<juce::File> existing;
    for (const auto& folder : folders) {
        if (folder.isDirectory()) {
            existing.add(folder);
        }
    }
    for (const auto& file : files) {
        if (file.existsAsFile()) {
            existing.add(file);
        }
    }
    return existing;
}

/// Returns the folders, including those that are no longer on disk.
const juce::Array<juce::File>& FileListRoots::getFolders() const noexcept
{
    return folders;
}

/// True when the list has neither folders nor individually added files.
bool FileListRoots::empty() const noexcept
{
    return files.isEmpty() && folders.isEmpty();
}

/// Forgets every folder and file.
void FileListRoots::clear()
{
    files.clear();
    folders.clear();
}

/// Lets an individually added file follow the output that replaced it, which has a new path after a conversion.
/// A file that is listed through its folder needs no change, since the next scan of the folder finds the output.
void FileListRoots::moveFile(const juce::File& source, const juce::File& output)
{
    if (source != output && files.contains(source)) {
        files.removeAllInstancesOf(source);
        files.addIfNotAlreadyThere(output);
    }
}

/// Forgets the individually added files among the given full paths.
void FileListRoots::removeFiles(const juce::StringArray& fullPaths)
{
    files.removeIf([&fullPaths](const juce::File& file) { return fullPaths.contains(file.getFullPathName()); });
}

/// Replaces every root with the given folders and files.
void FileListRoots::replace(const juce::Array<juce::File>& paths)
{
    clear();
    static_cast<void>(add(paths));
}

/// True when the path is a listed folder or is inside one.
bool FileListRoots::covers(const juce::File& path) const
{
    return std::ranges::any_of(folders, [&path](const juce::File& folder) {
        return path == folder || path.isAChildOf(folder);
    });
}
}  // namespace audiobatch
