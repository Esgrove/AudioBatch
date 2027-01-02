/// AudioBatchComponent member functions that run and finish the background operations:
/// analysis runs and their plans, normalization, and plugin processing,
/// including the result handlers that update the table, cache, and preview.

#include "analysis/AnalysisCoordinator.h"
#include "analysis/AudioAnalysisTypes.h"
#include "gui/AudioBatchComponent.h"
#include "gui/AudioBatchComponentState.h"
#include "gui/BackgroundWorkController.h"
#include "gui/components/AudioInfoPanel.h"
#include "gui/FileActivity.h"
#include "gui/PreviewController.h"
#include "gui/ResultsModel.h"
#include "normalization/AudioNormalization.h"
#include "plugins/PluginProcessing.h"
#include "utils/GuiUtils.h"
#include "utils/Log.h"
#include "utils/StringFormat.h"
#include "utils/ThreadUtils.h"
#include <unordered_map>

#include <algorithm>
#include <optional>
#include <set>
#include <utility>
#include <variant>
#include <vector>

namespace audiobatch
{
/// Settles the rows that a completed or cancelled run left waiting, so no row stays busy.
/// A row with an earlier result keeps it, because a run that did not reach the file says nothing new about it.
/// A row without one is marked as failed, with a message that tells how to continue.
/// Never decodes audio, because it runs on the message thread.
void AudioBatchComponent::reconcilePendingAnalysisResults()
{
    const auto selectedPaths = getSelectedRecordPaths();
    bool resultsChanged = false;

    for (int row = 0; row < analysisResults.size(); ++row) {
        if (analysisResults[row].status != AudioAnalysisStatus::pending) {
            continue;
        }

        resultsChanged = true;

        auto failed = analysisResults[row];
        failed.status = AudioAnalysisStatus::failed;
        failed.errorMessage = failed.file.existsAsFile() ? "Analysis did not finish. Re-analyze the file to try again."
                                                         : "File does not exist";
        utils::logWarn("Analysis failed for {}: {}", failed.fullPath.quoted(), failed.errorMessage);
        analysisResults.setRecord(row, std::move(failed));
    }

    fileActivity.clearActiveWithActivities({FileActivity::analyzing, FileActivity::waiting});

    if (resultsChanged) {
        refreshTablePreservingSelection(selectedPaths);

        if (const auto previewFile = preview.getFile(); previewFile.existsAsFile()) {
            if (const auto currentRow = analysisResults.findRow(previewFile.getFullPathName())) {
                updateAudioInfo(analysisResults[*currentRow]);
            }
        }
    }

    resultsTable.repaint();
}

/// Merges a batch of analysis results into the table on the message thread,
/// preserving the custom gain set for a file while the file is unchanged on disk,
/// and keeping selection and preview in sync.
/// The whole batch is merged before one sort and table refresh,
/// so a large rescan does not re-sort the table once per file.
void AudioBatchComponent::analysisResultsReceived(std::vector<AudioAnalysisRecord> records)
{
    const auto selectedPaths = getSelectedRecordPaths();
    bool tableChanged = false;
    bool currentFileChanged = false;

    for (auto& record : records) {
        if (!record.file.exists()) {
            continue;
        }

        const auto merged = analysisResults.merge(std::move(record));
        const auto& row = analysisResults[merged.row];

        // Only explicit user edits enter the ordered persistence path. Merged gains never write back.

        currentFileChanged = currentFileChanged || preview.getFile() == row.file;
        tableChanged = true;
    }

    if (tableChanged) {
        refreshTablePreservingSelection(selectedPaths);
    }

    if (currentFileChanged) {
        if (const auto* loaded = std::get_if<LoadedPreview>(&preview.getState())) {
            enrichment.select(loaded->identity, preview.getGeneration());
        }
        if (const auto currentRow = analysisResults.findRow(preview.getFile().getFullPathName())) {
            updateAudioInfo(analysisResults[*currentRow]);
            updateGainControlsForSelection();
            updateThumbnailDisplayGain();
        }
    }

    updateStatusLabel();
    updateProcessButtonState();
}

/// Replaces the rows of the files that a normalize or process run rewrote with the records of their outputs,
/// which may have new paths when the sources were converted.
/// Updates the selection, the cache, and the preview to follow each file to its new path,
/// and sorts and refreshes the table once for the whole batch.
void AudioBatchComponent::replaceRecordsAfterOperation(const std::vector<CommittedOutput>& outputs)
{
    if (outputs.empty()) {
        return;
    }

    const auto selectedPaths = getSelectedRecordPaths();
    const auto previewFile = preview.getFile();
    std::optional<juce::File> previewOutput;
    bool previewRecordChanged = false;
    std::unordered_map<juce::String, juce::String> movedPaths;

    for (const auto& [originalFile, newRecord] : outputs) {
        const auto& originalPath = originalFile.getFullPathName();
        std::optional<AudioAnalysisRecord> convertedSource;
        if (newRecord.fullPath != originalPath) {
            if (const auto originalRow = analysisResults.findRow(originalPath)) {
                convertedSource = analysisResults[*originalRow];
            }
        }
        const auto merged = analysisResults.replaceAfterOperation(originalPath, newRecord);
        listRoots.moveFile(originalFile, newRecord.file);

        // The cache logs its own failures, and a row it could not store or remove is only read again later.
        enrichment.persistOperation(analysisResults[merged.row], std::move(convertedSource));

        // Converted sources are pruned through captured-source cleanup rather than delayed path-only deletion.
        if (newRecord.fullPath != originalPath) {
            movedPaths.insert_or_assign(originalPath, newRecord.fullPath);
        }

        if (previewFile == originalFile) {
            previewOutput = newRecord.file;
        } else if (previewFile == newRecord.file) {
            previewRecordChanged = true;
        }
    }

    refreshTablePreservingSelection(remapSelectedPaths(selectedPaths, movedPaths));

    if (previewOutput.has_value()) {
        showAudioFile(*previewOutput);
        if (const auto row = analysisResults.findRow(previewOutput->getFullPathName())) {
            updateAudioInfo(analysisResults[*row]);
        }
        updateGainControlsForSelection();
        updateThumbnailDisplayGain();
    } else if (previewRecordChanged) {
        if (const auto row = analysisResults.findRow(previewFile.getFullPathName())) {
            updateAudioInfo(analysisResults[*row]);
        }
    }
    for (const auto& output : outputs) {
        if (artwork.file == output.output.file) {
            requestArtwork(artwork.file, true);
            break;
        }
    }
}

/// Applies a batch of normalization results on the message thread.
/// Replaces the records, since the output paths may differ from the sources,
/// updates the cache, and reloads the preview when the current file was normalized.
void AudioBatchComponent::normalizeResultsReceived(std::vector<AudioNormalizationResult> results)
{
    const auto reportFailure
        = [this](const juce::String& fileName, const juce::String& path, const juce::String& error) {
              backgroundWork.recordFailure(utils::format("{}: {}", fileName, error));
              fileActivity.setMessage(path, {.text = error, .isError = true});
          };

    std::vector<CommittedOutput> outputs;
    for (auto& result : results) {
        std::visit(
            Overloaded {
                [&](const OperationFailed& failed) {
                    // A cancelled file was left unchanged, so its row stays as it was.
                    if (!failed.cancelled) {
                        reportFailure(result.fileName, result.fullPath, failed.error);
                    }
                },
                [&](CommittedButUnanalyzed& unanalyzed) {
                    // A committed output replaces its source even when its analysis record could not be completed,
                    // since a converted source is already in the trash.
                    reportFailure(unanalyzed.output.fileName, unanalyzed.output.fullPath, unanalyzed.error);
                    outputs.push_back({.source = result.file, .output = std::move(unanalyzed.output)});
                },
                [&](OperationSucceeded& succeeded) {
                    if (succeeded.notice.isNotEmpty()) {
                        fileActivity.setMessage(
                            succeeded.output.fullPath, {.text = succeeded.notice, .isError = false}
                        );
                    }
                    // A successful in-place no-op is applied too,
                    // since it carries a refreshed analysis of a changed file.
                    outputs.push_back({.source = result.file, .output = std::move(succeeded.output)});
                },
            },
            result.outcome
        );
    }

    replaceRecordsAfterOperation(outputs);
    resultsTable.repaint();
    updateStatusLabel();
}

/// Reports the end of the normalization pass and any accumulated failures to the user.
void AudioBatchComponent::normalizeCompleted(const NormalizingWork& pass, const int totalFiles)
{
    const auto& failures = pass.failures;
    utils::logInfo(
        "Normalization {}: {:.2f} s, {} files ({} failed)",
        pass.cancelling ? "cancelled" : "complete",
        utils::elapsedSecondsSince(pass.startedAtMilliseconds),
        totalFiles,
        failures.size()
    );

    utils::showFailureSummary(failures, "Normalize", "normalized", *this);
    requestArtwork(artwork.file);

    if ((!preview.getFile().existsAsFile() || preview.needsReload(preview.getFile()))
        && resultsTable.getSelectedRow() >= 0)
    {
        handleSelectionChanged(resultsTable.getSelectedRow());
    }

    updateStatusLabel();
    resumePreviewEnrichment();
    if (pass.cancelling) {
        statusBar.setStatusText("Normalization cancelled");
    }
}

/// Finalizes an analysis run on the message thread:
/// reconciles rows still pending, logs run statistics, restores selection, and opens optional artifact admission.
void AudioBatchComponent::analysisCompleted(const AnalyzingWork& run, const int totalFiles)
{
    reconcilePendingAnalysisResults();

    // The plan handler already reported that no files were found.
    if (totalFiles == 0) {
        resumePreviewEnrichment();
        updateProcessButtonState();
        return;
    }

    updateStatusLabel();

    const auto elapsedMs = juce::Time::getMillisecondCounterHiRes() - run.startedAtMs;
    const auto cachedFileCount = juce::jmax(0, totalFiles - run.analyzedFiles);
    const auto failedFileCount
        = std::ranges::count_if(analysisResults, [](const auto& record) { return record.hasError(); });
    utils::logInfo(
        "Analysis complete: {:.2f} s, {} files ({} analyzed, {} from cache, {} failed)",
        elapsedMs / utils::MILLISECONDS_PER_SECOND,
        totalFiles,
        run.analyzedFiles,
        cachedFileCount,
        failedFileCount
    );

    if (resultsTable.getSelectedRow() < 0 && !analysisResults.empty()) {
        const juce::ScopedValueSetter<bool> automaticSelection(automaticSelectionChange, true);
        resultsTable.selectRow(0);
    } else if (
        (!preview.getFile().existsAsFile() || preview.needsReload(preview.getFile()))
        && resultsTable.getSelectedRow() >= 0
    )
    {
        const juce::ScopedValueSetter<bool> automaticSelection(automaticSelectionChange, true);
        handleSelectionChanged(resultsTable.getSelectedRow());
    }

    resumePreviewEnrichment();
    updateProcessButtonState();
}

/// Starts normalization to the selected peak or loudness target for the selected files.
void AudioBatchComponent::normalizeSelectedRecords()
{
    normalizeRecords(getSelectedNormalizableRecords());
}

/// Asks for confirmation, then normalizes every analyzed file in the list whose format can be normalized.
void AudioBatchComponent::normalizeAllRecords()
{
    auto records = getAllReadyRecords();
    std::erase_if(records, [](const AudioAnalysisRecord& record) { return !canNormalizeRecords({record}); });

    if (records.empty()) {
        statusBar.setStatusText("No analyzed files to normalize");
        return;
    }

    const auto message = utils::format(
        "Normalize {} {} to {}?\n\nEach file is written as AIFF next to its source, "
        "and converted sources are moved to the system trash.",
        records.size(),
        records.size() == 1 ? "file" : "files",
        previewWorkspace.normalizationTargetControl.describeTarget()
    );
    const SafePointer safeThis(this);
    juce::AlertWindow::showAsync(
        juce::MessageBoxOptions {}
            .withIconType(juce::MessageBoxIconType::WarningIcon)
            .withTitle("Normalize All Files")
            .withMessage(message)
            .withButton(juce::MessageBoxButtonOptions {"Normalize", utils::DIALOG_RESULT_OK}.withPreferredAction())
            .withButton(
                juce::MessageBoxButtonOptions {"Cancel", utils::DIALOG_RESULT_CANCEL}.withRole(
                    juce::MessageBoxButtonRole::cancel
                )
            )
            .withAssociatedComponent(this),
        [safeThis, confirmedRecords = std::move(records)](const int result) {
            if (safeThis != nullptr && result == utils::DIALOG_RESULT_OK) {
                safeThis->normalizeRecords(confirmedRecords);
            }
        }
    );
}

/// Starts normalization to the selected peak or loudness target for the given files
/// after checking that no other pass is running and that every format is supported.
void AudioBatchComponent::normalizeRecords(const std::vector<AudioAnalysisRecord>& recordsToNormalize)
{
    if (const auto blockedReason = getNormalizationBlockedReason(backgroundWork.getWork()); blockedReason.isNotEmpty())
    {
        utils::logError("Normalization not started: {}", blockedReason);
        statusBar.setStatusText(blockedReason);
        return;
    }

    if (recordsToNormalize.empty()) {
        return;
    }

    if (!canNormalizeRecords(recordsToNormalize)) {
        utils::logError("Normalization unavailable for the selected files");
        juce::AlertWindow::showAsync(
            juce::MessageBoxOptions::makeOptionsOk(
                juce::MessageBoxIconType::WarningIcon,
                "Normalization Unavailable",
                buildNormalizationUnavailableMessage(recordsToNormalize),
                "OK",
                this
            ),
            nullptr
        );
        statusBar.setStatusText("Selected file type cannot be normalized in this build");
        return;
    }

    juce::Array<juce::File> filesToNormalize;
    for (const auto& record : recordsToNormalize) {
        filesToNormalize.add(record.file);

        if (record.file == preview.getFile()) {
            releasePreviewPlayback();
        }
    }

    auto normalizationOptions = previewWorkspace.normalizationTargetControl.getOptions();
    normalizationOptions.overwriteExisting = previewWorkspace.forceOverwriteToggle.getToggleState();
    if (configuration.disposeFile) {
        normalizationOptions.disposeFile = configuration.disposeFile;
    }
    enrichment.beginForeground(ForegroundWork::fileWrites);
    if (backgroundWork.startNormalization(recordsToNormalize, normalizationOptions) <= 0) {
        resumePreviewEnrichment();
        handleSelectionChanged(resultsTable.getSelectedRow());
        updateStatusLabel();
        return;
    }

    // Each file switches to normalizing when a worker picks it up.
    fileActivity.markActive(filesToNormalize, FileActivity::waiting);

    updateStatusLabel();
}

/// Kicks off a background analysis run.
/// Pending placeholder rows for the files that are not already cached are added once the plan arrives.
/// A run that keeps the results replaces a running one and takes over its inputs.
/// Refuses to start while normalization or plugin processing is running,
/// since the analysis would read files that are being replaced or moved to the trash.
void AudioBatchComponent::startAnalysis(
    const juce::Array<juce::File>& inputPaths,
    const bool recursive,
    const bool forceRefresh,
    const AnalysisRows rows
)
{
    if (const auto blockedReason = getFileOperationBlockedReason(backgroundWork.getWork()); blockedReason.isNotEmpty())
    {
        statusBar.setStatusText(blockedReason);
        return;
    }

    enrichment.beginForeground(ForegroundWork::analysis);
    analysisResults.beginLoad();
    if (rows == AnalysisRows::replace) {
        analysisResults.clear();
        fileActivity.clearAllActive();
        fileActivity.clearAllMessages();
        clearCurrentAudioPreview();
        previewWorkspace.audioInfo.clear();
        resultsTable.updateContent();
        updateResultsTableColumnWidths();
        resultsTable.repaint();
        updateCurrentRootLabel();
    }

    statusBar.setStatusText("Scanning for audio files...");
    backgroundWork.startAnalysis(
        inputPaths, listRoots.getRemovedPaths(), recursive, forceRefresh, rows != AnalysisRows::add
    );
    if (forceRefresh) {
        requestArtwork(artwork.file, true);
    }
    updateProcessButtonState();
}

/// Adds pending rows for the files the run analyzes and shows the progress text.
/// A run whose files make up the whole list first drops the rows of the files it did not find,
/// such as files deleted since the last scan.
/// Called once per run on the message thread, after the coordinator has scanned the input folders.
void AudioBatchComponent::analysisPlanReceived(const AnalysisPlan& plan, const AnalyzingWork& run)
{
    invalidNameCount = plan.invalidNames.size();

    if (run.replacesResults) {
        std::set<juce::String> foundPaths;
        for (const auto& file : plan.files) {
            foundPaths.insert(file.getFullPathName());
        }
        juce::StringArray goneRows;
        for (const auto& record : analysisResults) {
            if (!foundPaths.contains(record.fullPath)) {
                goneRows.add(record.fullPath);
            }
        }
        removeRecordsByPath(goneRows, 0);
    }

    if (run.expected == 0) {
        setListStatusText(run.replacesResults ? "No supported audio files found" : "No supported dropped files");
        updateProcessButtonState();
        return;
    }

    const auto selectedPaths = getSelectedRecordPaths();
    for (const auto& file : plan.staleFiles) {
        analysisResults.addPending(file);
    }

    refreshTablePreservingSelection(selectedPaths);
    fileActivity.markActive(plan.staleFiles, FileActivity::waiting);
    updatePreviewLoudnessHistory();

    statusBar.setStatusText(utils::format("Analyzing {}/{}", run.completed, run.expected));
}

/// True while normalization or plugin processing is rewriting files.
bool AudioBatchComponent::isFileOperationInProgress() const noexcept
{
    return backgroundWork.isFileOperationInProgress();
}

/// True when the file is being normalized or processed right now, or is queued to be.
/// Analysis never runs alongside normalization or processing, so a waiting file during either pass is queued for it.
bool AudioBatchComponent::isFileBeingRewritten(const juce::String& fullPath) const
{
    const auto activity = fileActivity.getActivity(fullPath);
    return activity == FileActivity::normalizing || activity == FileActivity::processing
        || (activity == FileActivity::waiting && isFileOperationInProgress());
}

/// Shows a non-blocking warning dialog titled "Plugin Processing" with the given message.
void AudioBatchComponent::showPluginProcessingWarning(const juce::String& message)
{
    juce::AlertWindow::showAsync(
        juce::MessageBoxOptions::makeOptionsOk(
            juce::MessageBoxIconType::WarningIcon, "Plugin Processing", message, "OK", this
        ),
        nullptr
    );
}

/// Stops playback and releases the preview file handles when the previewed file is about to be replaced.
/// Returns the files of the given records.
juce::Array<juce::File> AudioBatchComponent::releasePreviewBeforeProcessing(
    const std::vector<AudioAnalysisRecord>& records
)
{
    // Always stop playback before processing, since files may be replaced on disk.
    previewPlayer.stop();
    updatePlaybackButtonForTransportState();

    juce::Array<juce::File> filesToProcess;
    for (const auto& record : records) {
        filesToProcess.add(record.file);
    }

    if (!filesToProcess.contains(preview.getFile())) {
        return filesToProcess;
    }

    // Release file handles so the on-disk file can be replaced.
    // The released preview keeps its file,
    // so the result handler can load the produced output when processing completes.
    releasePreviewPlayback();

    return filesToProcess;
}

/// Runs the plugin chain over the currently selected files.
void AudioBatchComponent::processSelectedRecords()
{
    const auto records = getSelectedProcessableRecords();
    if (records.empty()) {
        statusBar.setStatusText("Select files that can be processed");
        return;
    }
    processRecords(records);
}

/// Asks for confirmation, then runs the plugin chain over every analyzed file in the list that can be processed.
void AudioBatchComponent::processAllRecords()
{
    if (liveChain->getNumEnabledValidSlots() == 0) {
        showPluginProcessingWarning("The plugin chain is empty. Use the Plugins button to add plugins.");
        return;
    }

    auto records = getAllReadyRecords();
    std::erase_if(records, [](const AudioAnalysisRecord& record) { return !canProcessFileWithPlugins(record.file); });

    if (records.empty()) {
        statusBar.setStatusText("No analyzed files to process");
        return;
    }

    const auto message = utils::format(
        "Process {} {} with the plugin chain ({})?\n\nEach file is written as 16-bit AIFF next to its source, "
        "and converted sources are moved to the system trash.",
        records.size(),
        records.size() == 1 ? "file" : "files",
        liveChain->getChainSummary()
    );
    const SafePointer safeThis(this);
    juce::AlertWindow::showAsync(
        juce::MessageBoxOptions {}
            .withIconType(juce::MessageBoxIconType::WarningIcon)
            .withTitle("Process All Files")
            .withMessage(message)
            .withButton(juce::MessageBoxButtonOptions {"Process", utils::DIALOG_RESULT_OK}.withPreferredAction())
            .withButton(
                juce::MessageBoxButtonOptions {"Cancel", utils::DIALOG_RESULT_CANCEL}.withRole(
                    juce::MessageBoxButtonRole::cancel
                )
            )
            .withAssociatedComponent(this),
        [safeThis, confirmedRecords = std::move(records)](const int result) {
            if (safeThis != nullptr && result == utils::DIALOG_RESULT_OK) {
                safeThis->processRecords(confirmedRecords);
            }
        }
    );
}

/// Runs the plugin chain over the given files.
void AudioBatchComponent::processRecords(const std::vector<AudioAnalysisRecord>& records)
{
    if (const auto blockedReason = getProcessingBlockedReason(backgroundWork.getWork()); blockedReason.isNotEmpty()) {
        statusBar.setStatusText(blockedReason);
        return;
    }

    // Captures live state from any open editors so the run uses the latest tweaks.
    const auto enabledPlugins = liveChain->getEnabledPlugins();
    if (enabledPlugins.empty()) {
        showPluginProcessingWarning("The plugin chain is empty. Use the Plugins button to add plugins.");
        return;
    }

    if (records.empty()) {
        return;
    }

    PluginProcessingOptions settings;
    if (previewWorkspace.normalizeBeforePluginToggle.getToggleState()) {
        settings.normalizeBeforePlugin = previewWorkspace.normalizationTargetControl.getOptions();
    }
    settings.overwriteExisting = previewWorkspace.forceOverwriteToggle.getToggleState();
    if (configuration.disposeFile) {
        settings.disposeFile = configuration.disposeFile;
    }

    const auto startedAtMilliseconds = juce::Time::getMillisecondCounterHiRes();
    statusBar.setStatusText("Loading plugins...");

    enrichment.beginForeground(ForegroundWork::fileWrites);
    auto run
        = pluginLibrary->createProcessingRun(enabledPlugins, std::move(settings), static_cast<int>(records.size()));
    if (!run.has_value()) {
        resumePreviewEnrichment();
        showPluginProcessingWarning(run.error());
        statusBar.setStatusText("Plugin load failed");
        return;
    }

    const auto filesToProcess = releasePreviewBeforeProcessing(records);

    const auto expected
        = backgroundWork.startProcessing(records, run->options, std::move(run->chains), startedAtMilliseconds);
    updateProcessButtonState();

    if (expected <= 0) {
        resumePreviewEnrichment();
        handleSelectionChanged(resultsTable.getSelectedRow());
        updateStatusLabel();
        return;
    }

    // Each file switches to processing when a worker picks it up with a free plugin chain.
    fileActivity.markActive(filesToProcess, FileActivity::waiting);
    updateStatusLabel();
}

/// Applies a batch of plugin processing results on the message thread.
/// Replaces the records, drops stale cache rows and persisted gain, and reloads the preview when needed.
void AudioBatchComponent::processingResultsReceived(std::vector<PluginProcessingResult> results)
{
    const auto reportFailure = [this](
                                   const PluginProcessingResult& result,
                                   const juce::String& fileName,
                                   const juce::String& path,
                                   const juce::String& error
                               ) {
        backgroundWork.recordFailure(utils::format("{}: {}", fileName, error));
        fileActivity.setMessage(path, {.text = error, .isError = true});
        utils::logError("Plugin processing failed for {}: {}", result.originalFullPath.quoted(), error);
    };

    // A committed output replaces its source even when its analysis record could not be completed,
    // since a converted source is already in the trash.
    std::vector<CommittedOutput> outputs;
    for (auto& result : results) {
        std::visit(
            Overloaded {
                [&](const OperationFailed& failed) {
                    // A cancelled file was left unchanged, so its row stays as it was.
                    if (!failed.cancelled) {
                        reportFailure(result, result.fileName, result.originalFullPath, failed.error);
                    }
                },
                [&](CommittedButUnanalyzed& unanalyzed) {
                    reportFailure(result, unanalyzed.output.fileName, unanalyzed.output.fullPath, unanalyzed.error);
                    outputs.push_back({.source = result.originalFile, .output = std::move(unanalyzed.output)});
                },
                [&](OperationSucceeded& succeeded) {
                    if (succeeded.notice.isNotEmpty()) {
                        fileActivity.setMessage(
                            succeeded.output.fullPath, {.text = succeeded.notice, .isError = false}
                        );
                    }
                    outputs.push_back({.source = result.originalFile, .output = std::move(succeeded.output)});
                },
            },
            result.outcome
        );
    }

    replaceRecordsAfterOperation(outputs);

    resultsTable.repaint();
    updateStatusLabel();
}

/// Reports the end of the plugin processing pass and any accumulated failures to the user.
void AudioBatchComponent::processingCompleted(const ProcessingWork& pass, const int totalFiles)
{
    const auto& failures = pass.failures;
    utils::logInfo(
        "Plugin processing {}: {:.2f} s, {} files ({} failed)",
        pass.cancelling ? "cancelled" : "complete",
        utils::elapsedSecondsSince(pass.startedAtMilliseconds),
        totalFiles,
        failures.size()
    );

    updateProcessButtonState();

    utils::showFailureSummary(failures, "Plugin Processing", "processed", *this);
    requestArtwork(artwork.file);

    if ((!preview.getFile().existsAsFile() || preview.needsReload(preview.getFile()))
        && resultsTable.getSelectedRow() >= 0)
    {
        handleSelectionChanged(resultsTable.getSelectedRow());
    }

    updateStatusLabel();
    resumePreviewEnrichment();
    if (pass.cancelling) {
        statusBar.setStatusText("Plugin processing cancelled");
    }
}

/// Shows why a plugin processing pass could not start its workers.
void AudioBatchComponent::processingStartFailed(const juce::String& errorMessage)
{
    resumePreviewEnrichment();
    handleSelectionChanged(resultsTable.getSelectedRow());
    statusBar.setStatusText(errorMessage);
    showPluginProcessingWarning(errorMessage);
}
}  // namespace audiobatch
