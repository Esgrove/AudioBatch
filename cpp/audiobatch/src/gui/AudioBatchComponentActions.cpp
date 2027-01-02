/// AudioBatchComponent member functions for user actions on the results list:
/// keyboard shortcuts, the file context menu, revealing files, moving them to the trash,
/// and removing, clearing, or re-analyzing rows.

#include "analysis/AudioAnalysisTypes.h"
#include "gui/AudioBatchComponent.h"
#include "gui/AudioBatchComponentConstants.h"
#include "gui/AudioBatchComponentState.h"
#include "gui/components/AudioInfoPanel.h"
#include "gui/FileActivity.h"
#include "normalization/AudioNormalization.h"
#include "utils/FileUtils.h"
#include "utils/GuiUtils.h"
#include "utils/Log.h"
#include "utils/StringFormat.h"
#include <unordered_set>

#include <algorithm>
#include <optional>
#include <utility>

namespace audiobatch
{
/// Forwards key presses from the results table to the shared list and preview shortcuts.
bool AudioBatchComponent::keyPressed(const juce::KeyPress& key, juce::Component* /*originator*/)
{
    return keyPressed(key);
}

/// Shares list navigation and cue jumps between the table and waveform without moving keyboard focus.
/// Also handles the application shortcuts for trash, remove, reveal, play/stop, and rescan.
/// Command or Ctrl with Backspace moves the selection to the trash,
/// as does Ctrl with Delete on Windows. Shift skips the confirmation.
/// Delete or Backspace without those modifiers removes it from the list.
bool AudioBatchComponent::keyPressed(const juce::KeyPress& key)
{
    const auto modifiers = key.getModifiers();
    if (key.isKeyCode(juce::KeyPress::upKey) || key.isKeyCode(juce::KeyPress::downKey)) {
        return resultsTable.keyPressed(key);
    }

    if (previewWorkspace.thumbnail.keyPressed(key)) {
        return true;
    }

#if JUCE_WINDOWS
    const auto isTrashKey
        = key.getKeyCode() == juce::KeyPress::backspaceKey || key.getKeyCode() == juce::KeyPress::deleteKey;
#else
    const auto isTrashKey = key.getKeyCode() == juce::KeyPress::backspaceKey;
#endif

    if (isTrashKey && (modifiers.isCommandDown() || modifiers.isCtrlDown()) && !modifiers.isAltDown()) {
        moveSelectedRecordsToTrash(!modifiers.isShiftDown());
        return true;
    }

    if ((key.getKeyCode() == juce::KeyPress::deleteKey || key.getKeyCode() == juce::KeyPress::backspaceKey)
        && !modifiers.isCommandDown() && !modifiers.isCtrlDown() && !modifiers.isAltDown())
    {
        removeSelectedRecords();
        return true;
    }

    if (key == juce::KeyPress('r', juce::ModifierKeys::commandModifier, 0)) {
        revealSelectedRecord();
        return true;
    }

    if (key == juce::KeyPress('a', juce::ModifierKeys::commandModifier, 0)) {
        selectAllRecords();
        return true;
    }
    if (key == juce::KeyPress::escapeKey) {
        stopPlayback();
        return true;
    }

    if (key == juce::KeyPress::spaceKey) {
        previewPlayer.togglePlayback();
        return true;
    }

    if (key == juce::KeyPress::F5Key) {
        rescanCurrentRoot();
        return true;
    }

    return false;
}

/// Selects every listed row through the table's ordinary selection notifications.
void AudioBatchComponent::selectAllRecords()
{
    if (!analysisResults.empty()) {
        resultsTable.selectRangeOfRows(0, analysisResults.size() - 1);
    }
}

/// Stops playback and resets pending cue intent and source position.
void AudioBatchComponent::stopPlayback()
{
    previewPlayer.stop();
    previewPlayer.setPosition(0.0);
}

/// Clears explicit gain edits for every selected file through the shared gain owner.
void AudioBatchComponent::clearSelectedCustomGain()
{
    previewWorkspace.gainSlider.setValue(0.0, juce::dontSendNotification);
    applyCustomGainToSelection(std::nullopt);
}

/// Opens the selected parent directories using the same bounded policy as the context menu.
void AudioBatchComponent::openSelectedParentFolders()
{
    reportFolderLimit(utils::openParentDirectories(getSelectedListedFiles()));
}

/// Builds the columns submenu from the retained header's actual order and visibility.
juce::PopupMenu AudioBatchComponent::createColumnsMenu(const int firstItemId) const
{
    juce::PopupMenu menu;
    const auto& header = resultsTable.getHeader();
    for (int index = 0; index < header.getNumColumns(false); ++index) {
        const auto columnId = header.getColumnIdOfIndex(index, false);
        menu.addItem(firstItemId + columnId, header.getColumnName(columnId), true, header.isColumnVisible(columnId));
    }
    return menu;
}

/// Toggles a known column id without confusing it with plugin or device menu ids.
void AudioBatchComponent::handleColumnsMenuItem(const int itemId, const int firstItemId)
{
    if (const auto column = tableColumnFromId(itemId - firstItemId)) {
        const auto columnId = toColumnId(column);
        auto& header = resultsTable.getHeader();
        header.setColumnVisible(columnId, !header.isColumnVisible(columnId));
    }
}

/// Lists output devices without opening an audio stream, retaining the menu's device-name snapshot.
juce::PopupMenu AudioBatchComponent::createOutputDeviceMenu(const int firstItemId)
{
    juce::PopupMenu menu;
    outputMenuDevices.clear();
    outputMenuTypes.clear();
    if (!configuration.allowAudioHardware) {
        return menu;
    }
    auto& manager = previewPlayer.getDeviceManager();
    for (auto* type : manager.getAvailableDeviceTypes()) {
        type->scanForDevices();
        for (const auto& name : type->getDeviceNames(false)) {
            outputMenuDevices.add(name);
            outputMenuTypes.add(type->getTypeName());
        }
    }
    const auto current = manager.getAudioDeviceSetup().outputDeviceName;
    for (int index = 0; index < outputMenuDevices.size(); ++index) {
        menu.addItem(
            firstItemId + index,
            outputMenuDevices[index],
            true,
            current == outputMenuDevices[index] && manager.getCurrentAudioDeviceType() == outputMenuTypes[index]
        );
    }
    return menu;
}

/// Applies a selected output device through JUCE's setup validation and normal persistence callback.
void AudioBatchComponent::handleOutputDeviceMenuItem(const int itemId, const int firstItemId)
{
    const auto index = itemId - firstItemId;
    if (!juce::isPositiveAndBelow(index, outputMenuDevices.size())) {
        return;
    }
    auto& manager = previewPlayer.getDeviceManager();
    manager.setCurrentAudioDeviceType(outputMenuTypes[index], true);
    auto setup = manager.getAudioDeviceSetup();
    setup.inputChannels.clear();
    setup.useDefaultInputChannels = false;
    setup.outputChannels.setRange(0, 2, true);
    setup.useDefaultOutputChannels = false;
    setup.outputDeviceName = outputMenuDevices[index];
    if (const auto error = manager.setAudioDeviceSetup(setup, true); error.isNotEmpty()) {
        statusBar.setStatusText(error);
    }
}

/// Removes every file and folder from the list without touching the files on disk, so a rescan finds nothing.
/// Stops any running analysis, normalization, or processing first,
/// since their results would add rows back. Files a run already committed stay on disk.
void AudioBatchComponent::clearAllRecords()
{
    if (analysisResults.empty() && listRoots.empty() && backgroundWork.isIdle()) {
        return;
    }

    // Discard results immediately, but keep writers excluded until their terminal callback.
    backgroundWork.stopAllWork();
    enrichment.clear();

    listRoots.clear();
    updateCurrentRootLabel();
    analysisResults.clear();
    invalidNameCount = 0;
    fileActivity.clearAllActive();
    fileActivity.clearAllMessages();
    clearCurrentAudioPreview();
    previewWorkspace.audioInfo.clear();

    resultsTable.deselectAllRows();
    resultsTable.updateContent();
    updateResultsTableColumnWidths();
    resultsTable.repaint();
    statusBar.setStatusText("No files");
    updateProcessButtonState();
}

/// Cancels the running analysis, normalization, or processing pass, from the Cancel button or the menu.
/// Files that a pass has not committed yet keep their rows as they were.
void AudioBatchComponent::cancelCurrentWork()
{
    const bool wasAnalyzing = backgroundWork.isAnalysisInProgress();
    if (!backgroundWork.cancelCurrentWork()) {
        return;
    }

    if (wasAnalyzing) {
        // A cancelled analysis ends at once without a completion, so its waiting rows are settled here.
        utils::logInfo("Analysis cancelled");
        reconcilePendingAnalysisResults();
        resumePreviewEnrichment();
        updateStatusLabel();
        statusBar.setStatusText("Analysis cancelled");
        return;
    }

    updateStatusLabel();
}

/// Returns true while an analysis, normalization, or processing pass is running.
bool AudioBatchComponent::isBackgroundWorkRunning() const noexcept
{
    return !backgroundWork.isIdle();
}

/// Returns the normalization target as display text, for the menu items that name it.
juce::String AudioBatchComponent::describeNormalizationTarget() const
{
    return previewWorkspace.normalizationTargetControl.describeTarget();
}

/// Removes the currently selected files from the table without touching the files on disk.
/// Files that are being normalized or processed stay in the table.
void AudioBatchComponent::removeSelectedRecords()
{
    auto selectedPaths = getSelectedRecordPaths();
    // A file being rewritten keeps its row, which the running operation updates with its output.
    for (int index = selectedPaths.size(); --index >= 0;) {
        if (isFileBeingRewritten(selectedPaths[index])) {
            selectedPaths.remove(index);
        }
    }

    if (selectedPaths.isEmpty()) {
        return;
    }

    const auto selectedRows = resultsTable.getSelectedRows();
    const int fallbackRow = selectedRows.isEmpty() ? 0 : selectedRows[0];

    listRoots.removeFiles(selectedPaths);
    removeRecordsByPath(selectedPaths, fallbackRow);
}

/// Forces re-analysis of the currently selected files, bypassing the analysis cache.
/// Refused while analysis, normalization, or plugin processing is running.
void AudioBatchComponent::reanalyzeSelectedRecords()
{
    if (!backgroundWork.isIdle()) {
        return;
    }

    const auto selectedFiles = getSelectedRecordFiles();

    if (selectedFiles.isEmpty()) {
        return;
    }

    startAnalysis(selectedFiles, false, true, AnalysisRows::add);
}

/// Shows which file types can be normalized in the current build.
void AudioBatchComponent::showSupportedNormalizationFormats()
{
    juce::AlertWindow::showAsync(
        juce::MessageBoxOptions::makeOptionsOk(
            juce::MessageBoxIconType::InfoIcon, "Normalization Format Support", getFormatSupportSummary(), "OK", this
        ),
        nullptr
    );
}

/// Selects the clicked row and opens the per-file action menu.
void AudioBatchComponent::handleFileContextMenuRequested(const int row, const juce::MouseEvent& event)
{
    if (!analysisResults.containsRow(row)) {
        return;
    }

    if (!resultsTable.isRowSelected(row)) {
        resultsTable.selectRow(row, true, true);
    }

    showFileContextMenu(row, event.getScreenPosition());
}

/// Builds the per-file action menu for the given files of the selection.
/// Every item acts on the whole selection, so its enabled state follows the selection, not the clicked row.
/// Separate from showing the menu, so tests can check the items without opening a popup window.
juce::PopupMenu AudioBatchComponent::createFileContextMenu(const juce::Array<juce::File>& selectedFiles) const
{
    const auto anyFileExists = std::ranges::any_of(selectedFiles, [](const juce::File& file) { return file.exists(); });
    const auto anyParentDirectory = std::ranges::any_of(selectedFiles, [](const juce::File& file) {
        return file.getParentDirectory().isDirectory();
    });
    juce::PopupMenu menu;
    const auto addItem = [&menu](const FileMenuItemId item, const juce::String& text, const bool isEnabled) {
        menu.addItem(std::to_underlying(item), text, isEnabled);
    };
    addItem(FileMenuItemId::revealFile, utils::revealInFileManagerLabel(), anyFileExists);
    addItem(FileMenuItemId::openParentDirectory, "Open Parent Folder", anyParentDirectory);
    menu.addSeparator();
    addItem(FileMenuItemId::reanalyze, "Re-analyze Selected", backgroundWork.isIdle());
    addItem(
        FileMenuItemId::normalize,
        utils::format("Normalize to {}", previewWorkspace.normalizationTargetControl.describeTarget()),
        canNormalizeSelection()
    );
    addItem(FileMenuItemId::normalizeSupport, "Normalization Format Support...", true);
    menu.addSeparator();
    addItem(FileMenuItemId::process, "Process With Plugin Chain", canProcessSelection());
    // Every selected row counts, since a gain can be cleared from a row that cannot be normalized.
    const auto selectedRows = resultsTable.getSelectedRows();
    bool anyHasGain {false};
    for (int index = 0; index < selectedRows.size() && !anyHasGain; ++index) {
        const auto rowNumber = selectedRows[index];
        anyHasGain = analysisResults.containsRow(rowNumber) && analysisResults[rowNumber].customGain.has_value();
    }
    addItem(FileMenuItemId::clearCustomGain, "Clear Per-file Gain", anyHasGain);
    menu.addSeparator();
    addItem(FileMenuItemId::removeFromList, "Remove from List", true);
    addItem(FileMenuItemId::moveToTrash, "Move to Trash", anyFileExists);
    return menu;
}

/// Shows the context menu for the given row at the supplied screen position.
void AudioBatchComponent::showFileContextMenu(const int row, const juce::Point<int> screenPosition)
{
    if (!analysisResults.containsRow(row)) {
        return;
    }

    // Every item acts on the selection, which handleFileContextMenuRequested has made include the clicked row.
    // Missing files stay in, so their parent folders can still be opened.
    auto selectedFiles = getSelectedListedFiles();
    if (selectedFiles.isEmpty()) {
        selectedFiles.add(analysisResults[row].file);
    }
    auto menu = createFileContextMenu(selectedFiles);

    const auto safeThis = SafePointer(this);
    menu.showMenuAsync(
        juce::PopupMenu::Options()
            .withTargetScreenArea(juce::Rectangle(screenPosition.x, screenPosition.y, 1, 1))
            .withParentComponent(this),
        // The files are captured instead of the rows,
        // because results arriving while the menu is open re-sort the table.
        [safeThis, files = std::move(selectedFiles)](const int result) {
            const auto item = fileMenuItemFromId(result);
            if (safeThis == nullptr || !item.has_value()) {
                return;
            }

            switch (*item) {
                case FileMenuItemId::revealFile:
                    safeThis->reportFolderLimit(utils::revealFilesInFileManager(files));
                    break;
                case FileMenuItemId::openParentDirectory:
                    safeThis->reportFolderLimit(utils::openParentDirectories(files));
                    break;
                case FileMenuItemId::normalize:
                    safeThis->normalizeSelectedRecords();
                    break;
                case FileMenuItemId::normalizeSupport:
                    safeThis->showSupportedNormalizationFormats();
                    break;
                case FileMenuItemId::moveToTrash:
                    safeThis->moveSelectedRecordsToTrash(true);
                    break;
                case FileMenuItemId::removeFromList:
                    safeThis->removeSelectedRecords();
                    break;
                case FileMenuItemId::reanalyze:
                    safeThis->reanalyzeSelectedRecords();
                    break;
                case FileMenuItemId::process:
                    safeThis->processSelectedRecords();
                    break;
                case FileMenuItemId::clearCustomGain:
                    safeThis->clearSelectedCustomGain();
                    break;
            }
        }
    );
}

/// Reveals the files of the selected rows in the platform file manager, one window per parent folder.
/// Does nothing when no row is selected.
void AudioBatchComponent::revealSelectedRecord()
{
    if (const auto selectedFiles = getSelectedListedFiles(); !selectedFiles.isEmpty()) {
        reportFolderLimit(utils::revealFilesInFileManager(selectedFiles));
    }
}

/// Shows in the status bar when revealing or opening folders stopped at utils::maximumRevealFolders.
void AudioBatchComponent::reportFolderLimit(const int skippedFolders)
{
    if (skippedFolders > 0) {
        statusBar.setStatusText(
            utils::format(
                "Opened the first {} folders, {} more {} left out",
                utils::MAXIMUM_REVEAL_FOLDERS,
                skippedFolders,
                skippedFolders == 1 ? "folder" : "folders"
            )
        );
    }
}

/// Moves the selected files to the OS trash, optionally asking for confirmation first.
/// The rows of the files that were trashed are removed from the table.
/// Files that are being normalized or processed are skipped,
/// because the running operation would write its output back to the same path.
void AudioBatchComponent::moveSelectedRecordsToTrash(const bool promptForConfirmation)
{
    const auto selectedRows = resultsTable.getSelectedRows();

    if (selectedRows.isEmpty()) {
        return;
    }

    juce::Array<juce::File> filesToTrash;
    juce::StringArray removedPaths;

    for (int index = 0; index < selectedRows.size(); ++index) {
        const auto rowNumber = selectedRows[index];

        if (!analysisResults.containsRow(rowNumber)) {
            continue;
        }

        const auto& record = analysisResults[rowNumber];

        // The running operation would write its output back to the path of a file being rewritten.
        if (!record.file.exists() || isFileBeingRewritten(record.fullPath)) {
            continue;
        }

        filesToTrash.add(record.file);
        removedPaths.add(record.fullPath);
    }

    if (filesToTrash.isEmpty()) {
        return;
    }

    const auto fileCount = filesToTrash.size();
    const auto message = fileCount == 1 ? utils::format("Move\n\n{}\n\nto the system trash?", filesToTrash.getFirst())
                                        : utils::format("Move {} selected files to the system trash?", fileCount);

    if (!promptForConfirmation) {
        runMoveToTrash(filesToTrash, removedPaths, selectedRows[0]);
        return;
    }

    const auto safeThis = SafePointer(this);
    juce::AlertWindow::showAsync(
        juce::MessageBoxOptions {}
            .withIconType(juce::MessageBoxIconType::WarningIcon)
            .withTitle("Move to Trash")
            .withMessage(message)
            .withButton(juce::MessageBoxButtonOptions {"Move to Trash", utils::DIALOG_RESULT_OK}.withPreferredAction())
            .withButton(
                juce::MessageBoxButtonOptions {"Cancel", utils::DIALOG_RESULT_CANCEL}.withRole(
                    juce::MessageBoxButtonRole::cancel
                )
            )
            .withAssociatedComponent(this),
        [safeThis, filesToTrash, removedPaths, fallbackRow = selectedRows[0]](const int result) {
            if (safeThis == nullptr || result != utils::DIALOG_RESULT_OK) {
                return;
            }
            safeThis->runMoveToTrash(filesToTrash, removedPaths, fallbackRow);
        }
    );
}

/// Executes the trash operation and reports any failures back to the user.
void AudioBatchComponent::runMoveToTrash(
    const juce::Array<juce::File>& filesToTrash,
    const juce::StringArray& removedPaths,
    const int fallbackRow
)
{
    juce::StringArray failedPaths;
    juce::StringArray successfullyRemovedPaths;

    for (int index = 0; index < filesToTrash.size(); ++index) {
        const auto& file = filesToTrash.getReference(index);
        const auto isPreviewFile = file == preview.getFile();

        if (isPreviewFile) {
            releasePreviewPlayback();
        }

        if (utils::moveToTrash(file) == utils::TrashResult::failed) {
            failedPaths.add(file.getFullPathName());
            if (isPreviewFile) {
                showAudioFile(file);
            }
            continue;
        }

        if (isPreviewFile) {
            clearCurrentAudioPreview();
        }

        if (juce::isPositiveAndBelow(index, removedPaths.size())) {
            successfullyRemovedPaths.add(removedPaths[index]);
        }
    }

    listRoots.removeFiles(successfullyRemovedPaths);
    removeRecordsByPath(successfullyRemovedPaths, fallbackRow);

    if (!failedPaths.isEmpty()) {
        for (const auto& failedPath : failedPaths) {
            utils::logError("Move to trash failed for {}", failedPath.quoted());
        }

        juce::AlertWindow::showAsync(
            juce::MessageBoxOptions::makeOptionsOk(
                juce::MessageBoxIconType::WarningIcon,
                "Move to Trash Failed",
                failedPaths.size() == 1
                    ? utils::format("Could not move this file to the system trash:\n\n{}", failedPaths[0])
                    : utils::format("Could not move {} files to the system trash.", failedPaths.size()),
                "OK",
                this
            ),
            nullptr
        );
    }
}

/// Removes the rows of trashed, removed, and missing files from the table,
/// and keeps selection and preview state coherent.
/// Clears the preview when its row is among them, whether or not its file still exists.
/// Clears the activity labels and messages of the removed files,
/// and while analysis runs, makes sure their results do not add the rows back.
void AudioBatchComponent::removeRecordsByPath(const juce::StringArray& removedPaths, const int fallbackRow)
{
    if (removedPaths.isEmpty()) {
        return;
    }

    const std::unordered_set<juce::String> removedPathSet(removedPaths.begin(), removedPaths.end());
    juce::StringArray remainingSelectedPaths;
    for (const auto& path : getSelectedRecordPaths()) {
        if (!removedPathSet.contains(path)) {
            remainingSelectedPaths.add(path);
        }
    }

    // The previewed row may be removed because its file is gone from the disk, so the file need not exist.
    const auto currentFileRemoved = removedPathSet.contains(preview.getFile().getFullPathName());

    int removedPendingCount = 0;

    for (const auto& removedPath : removedPaths) {
        const auto activity = fileActivity.getActivity(removedPath);
        const auto row = analysisResults.findRow(removedPath);
        const auto pending = activity == FileActivity::waiting || activity == FileActivity::analyzing
            || (row.has_value() && analysisResults[*row].status == AudioAnalysisStatus::pending);

        if (pending) {
            ++removedPendingCount;
        }

        fileActivity.clearActive(removedPath);
        fileActivity.clearMessage(removedPath);
    }

    enrichment.remove(removedPaths);
    analysisResults.removePaths(removedPaths);
    backgroundWork.forgetRemovedPaths(removedPaths, removedPendingCount);

    if (currentFileRemoved) {
        clearCurrentAudioPreview();
    }

    // The old row numbers point at different files now, and updateContent would report them as the selection.
    resultsTable.setSelectedRows({}, juce::dontSendNotification);
    resultsTable.updateContent();
    updateResultsTableColumnWidths();
    restoreSelectionByPaths(remainingSelectedPaths);

    if (resultsTable.getNumSelectedRows() == 0 && !analysisResults.empty()) {
        const juce::ScopedValueSetter<bool> automaticSelection(automaticSelectionChange, true);
        resultsTable.selectRow(juce::jlimit(0, analysisResults.size() - 1, fallbackRow));
    }

    if (analysisResults.empty()) {
        previewWorkspace.audioInfo.clear();
    }

    updateStatusLabel();
    resultsTable.repaint();
    updateProcessButtonState();
}
}  // namespace audiobatch
