/// AudioBatchComponent member functions for choosing what to analyze:
/// the folder chooser, the folders and files that the list is built from, drag and drop, and starting a rescan.

#include "analysis/AudioAnalysis.h"
#include "gui/AudioBatchComponent.h"
#include "gui/AudioBatchComponentState.h"
#include "gui/BackgroundWorkController.h"
#include "utils/AudioFormatUtils.h"
#include "utils/FileUtils.h"
#include "utils/Log.h"
#include "utils/StringFormat.h"

#include <memory>

namespace audiobatch
{
/// Accepts any external drag that contains at least one file.
bool AudioBatchComponent::isInterestedInFileDrag(const juce::StringArray& files)
{
    return !files.isEmpty();
}

/// Adds dropped files to the list, or replaces the list when folders are among the dropped paths.
/// Holding Shift while dropping folders adds them to the list instead.
void AudioBatchComponent::filesDropped(const juce::StringArray& files, int /*x*/, int /*y*/)
{
    handleDroppedPaths(files);
}

/// Adds selected audio files through the ordinary path-opening workflow.
void AudioBatchComponent::addFiles()
{
    directoryChooser = std::make_unique<juce::FileChooser>(
        "Add Audio Files",
        utils::getDefaultBrowseDirectory(),
        utils::threadLocalFormatManager().getWildcardForAllFormats(),
        true
    );
    directoryChooser->launchAsync(
        static_cast<int>(
            static_cast<unsigned int>(juce::FileBrowserComponent::openMode)
            | static_cast<unsigned int>(juce::FileBrowserComponent::canSelectFiles)
            | static_cast<unsigned int>(juce::FileBrowserComponent::canSelectMultipleItems)
        ),
        [safeThis = SafePointer(this)](const juce::FileChooser& chooser) {
            if (safeThis == nullptr) {
                return;
            }
            juce::StringArray paths;
            for (const auto& file : chooser.getResults()) {
                paths.add(file.getFullPathName());
            }
            if (!paths.isEmpty()) {
                safeThis->openPaths(paths, false);
            }
            safeThis->directoryChooser.reset();
        }
    );
}

/// Opens the folder chooser and replaces the current root folders with the chosen folder.
void AudioBatchComponent::chooseRootFolder()
{
    launchFolderChooser(false);
}

/// Opens the folder chooser and appends the chosen folder to the current root folders,
/// analyzing its files without clearing the results that are already in the table.
void AudioBatchComponent::addRootFolder()
{
    launchFolderChooser(true);
}

/// Opens the asynchronous folder chooser.
/// The chosen folder either replaces the root folders or is appended to them.
void AudioBatchComponent::launchFolderChooser(const bool appendToRoots)
{
    // The last folder is an empty file when the list has none.
    const auto lastRoot = listRoots.getFolders().getLast();
    const auto startDirectory = lastRoot.isDirectory() ? lastRoot : utils::getDefaultBrowseDirectory();
    directoryChooser = std::make_unique<juce::FileChooser>(
        appendToRoots ? "Add Audio Folder" : "Choose Audio Folder",
        startDirectory,
        utils::threadLocalFormatManager().getWildcardForAllFormats(),
        true
    );

    directoryChooser->launchAsync(
        static_cast<int>(
            static_cast<unsigned int>(juce::FileBrowserComponent::openMode)
            | static_cast<unsigned int>(juce::FileBrowserComponent::canSelectDirectories)
        ),
        [safeThis = SafePointer(this), appendToRoots](const juce::FileChooser& chooser) {
            if (safeThis == nullptr) {
                return;
            }

            if (const auto selectedFolder = chooser.getResult(); selectedFolder.isDirectory()) {
                utils::logInfo(
                    "{} directory: {}", appendToRoots ? "Added" : "Opened", selectedFolder.getFullPathName().quoted()
                );

                if (appendToRoots) {
                    safeThis->addRoots({selectedFolder});
                } else {
                    safeThis->setRoots({selectedFolder});
                }
            }

            safeThis->directoryChooser.reset();
        }
    );
}

/// Replaces the list with the given folders and files and scans them, clearing the current results.
/// Refuses before changing the roots while files are being rewritten,
/// since startAnalysis would refuse the scan and leave roots that were never scanned.
void AudioBatchComponent::setRoots(const juce::Array<juce::File>& paths)
{
    if (const auto blockedReason = getFileOperationBlockedReason(backgroundWork.getWork()); blockedReason.isNotEmpty())
    {
        statusBar.setStatusText(blockedReason);
        return;
    }

    listRoots.replace(paths);
    updateCurrentRootLabel();
    startAnalysis(listRoots.getExisting(), true, false, AnalysisRows::replace);
}

/// Adds folders and files to the list and analyzes them without clearing the current results.
/// Refuses before changing the roots while files are being rewritten, like setRoots.
void AudioBatchComponent::addRoots(const juce::Array<juce::File>& paths)
{
    if (const auto blockedReason = getFileOperationBlockedReason(backgroundWork.getWork()); blockedReason.isNotEmpty())
    {
        statusBar.setStatusText(blockedReason);
        return;
    }

    const auto pathsToScan = listRoots.add(paths);

    if (pathsToScan.isEmpty()) {
        statusBar.setStatusText("Folder is already included");
        return;
    }

    updateCurrentRootLabel();
    // Rows already in the table and cached files are skipped quickly,
    // and an analysis run that is still in progress gets restarted with all of its files included.
    startAnalysis(pathsToScan, true, false, AnalysisRows::add);
}

/// Shows the folders of the list on the left of the status bar:
/// the full path for a single folder, or the first path and the number of others for several,
/// with every folder listed in the tooltip.
void AudioBatchComponent::updateCurrentRootLabel()
{
    const auto& folders = listRoots.getFolders();
    if (folders.isEmpty()) {
        statusBar.setPath({}, {});
        return;
    }

    const auto firstPath = folders.getFirst().getFullPathName();
    const auto labelText
        = folders.size() == 1 ? firstPath : utils::format("{} (+{} more)", firstPath, folders.size() - 1);

    juce::StringArray folderPaths;
    for (const auto& folder : folders) {
        folderPaths.add(folder.getFullPathName());
    }

    statusBar.setPath(labelText, folderPaths.joinIntoString("\n"));
}

/// Scans the folders and individually added files of the list again,
/// analyzing only new and changed files and keeping the rows of the others, so a rescan is quick.
/// Re-analyze Selected is the action that ignores the cache.
/// Does nothing when no folder or file of the list exists, so a disconnected drive does not empty the list.
void AudioBatchComponent::rescanCurrentRoot()
{
    if (const auto existingRoots = listRoots.getExisting(); !existingRoots.isEmpty()) {
        startAnalysis(existingRoots, true, false, AnalysisRows::sync);
    }
}

/// Opens dropped paths, adding dropped folders to the list when Shift is held.
void AudioBatchComponent::handleDroppedPaths(const juce::StringArray& paths)
{
    // The drop callback carries no modifier state, so read the live keyboard state instead.
    openPaths(paths, juce::ModifierKeys::getCurrentModifiersRealtime().isShiftDown());
}

/// Adds files to the list, or replaces the list when folders are among the paths.
/// Folders are added to the list as well when appendToRoots is true.
/// Paths that do not exist and files of unsupported types are logged and skipped.
void AudioBatchComponent::openPaths(const juce::StringArray& paths, const bool appendToRoots)
{
    juce::Array<juce::File> supported;
    bool replacesList = false;
    int fileCount = 0;

    for (const auto& path : paths) {
        const juce::File file(path);

        if (file.isDirectory()) {
            utils::logInfo("Opening directory{}: {}", appendToRoots ? " to add" : "", path.quoted());
            supported.addIfNotAlreadyThere(file);
            replacesList = !appendToRoots;
        } else if (!file.existsAsFile()) {
            utils::logWarn("Path not found: {}", path.quoted());
        } else if (!isSupportedAudioFile(file)) {
            utils::logWarn("Unsupported file type: {}", path.quoted());
        } else if (supported.addIfNotAlreadyThere(file)) {
            ++fileCount;
        }
    }

    if (supported.isEmpty()) {
        statusBar.setStatusText("No supported files to open");
        return;
    }

    if (fileCount > 0) {
        utils::logInfo("Opening {} files", fileCount);
    }

    if (replacesList) {
        setRoots(supported);
    } else {
        addRoots(supported);
    }
}

/// Lets rows dragged out of the application drop as file copies into other applications,
/// never as moves, so the originals stay in place.
bool AudioBatchComponent::shouldDropFilesWhenDraggedExternally(
    const juce::DragAndDropTarget::SourceDetails& sourceDetails,
    juce::StringArray& files,
    bool& canMoveFiles
)
{
    files = juce::StringArray::fromLines(sourceDetails.description.toString());
    files.removeEmptyStrings();
    files.removeDuplicates(false);

    for (int index = files.size(); --index >= 0;) {
        if (!juce::File(files[index]).existsAsFile()) {
            files.remove(index);
        }
    }

    canMoveFiles = false;
    return !files.isEmpty();
}
}  // namespace audiobatch
