/// Implementation of FileListRoots.
/// Covers which added paths need a scan, how a folder absorbs the roots inside it,
/// how long a removed file stays out, and how an individually added file follows its converted output.

#include "gui/FileListRoots.h"

#include "utils/Log.h"

#include <algorithm>
#include <set>

namespace audiobatch
{
/// Adds folders and files, and returns the paths to scan for them, which are empty when nothing new was added.
/// A folder that already is a root or is inside one is skipped, and a new folder absorbs the roots inside it.
/// A new folder returns every root, so a scan that is still running can be replaced without losing its files.
/// A file inside a listed folder does not become a root, but is still scanned,
/// since it can be newer than the last scan of the folder, or was removed from the list.
/// Adding a file brings it back after a removal, while adding its folder does not.
juce::Array<juce::File> FileListRoots::add(const juce::Array<juce::File>& paths)
{
    juce::Array<juce::File> addedFiles;
    bool foldersChanged = false;

    for (const auto& path : paths) {
        const auto covered = covers(path);
        removedPaths.erase(path.getFullPathName());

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

/// Returns the full paths of the files that a scan has to leave out.
const std::set<juce::String>& FileListRoots::getRemovedPaths() const noexcept
{
    return removedPaths;
}

/// True when the list has neither folders nor individually added files.
bool FileListRoots::empty() const noexcept
{
    return files.isEmpty() && folders.isEmpty();
}

/// Forgets every folder and file, and which files were removed.
void FileListRoots::clear()
{
    files.clear();
    folders.clear();
    removedPaths.clear();
}

/// Lets an individually added file follow the output that replaced it, which has a new path after a conversion.
/// A file that is listed through its folder needs no change, since the next scan of the folder finds the output.
/// The output is listed in place of its source, so it is no longer left out when a file at its path was removed.
void FileListRoots::moveFile(const juce::File& source, const juce::File& output)
{
    removedPaths.erase(output.getFullPathName());

    if (source != output && files.contains(source)) {
        files.removeAllInstancesOf(source);
        files.addIfNotAlreadyThere(output);
    }
}

/// Keeps the files with the given full paths out of later scans.
void FileListRoots::removeFiles(const juce::StringArray& fullPaths)
{
    removedPaths.insert(fullPaths.begin(), fullPaths.end());
    files.removeIf([&fullPaths](const juce::File& file) { return fullPaths.contains(file.getFullPathName()); });
}

/// Starts a new list with the given folders and files, which brings removed files back.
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
