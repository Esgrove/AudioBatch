/// AudioBatchComponent member functions for the audio preview:
/// loading files into the preview player and waveform, the play button state, zoom, the info panel,
/// and the custom gain controls.

#include "analysis/AnalysisCache.h"
#include "analysis/AudioAnalysisTypes.h"
#include "gui/AudioBatchComponent.h"
#include "gui/AudioBatchComponentConstants.h"
#include "gui/AudioBatchComponentState.h"
#include "gui/components/AudioInfoPanel.h"
#include "gui/components/AudioSettingsComponent.h"
#include "gui/FileActivity.h"
#include "gui/PreviewController.h"
#include "gui/PreviewEnrichmentScheduler.h"
#include "gui/ResultsModel.h"
#include "gui/Theme.h"
#include "serato/SeratoOverview.h"
#include "serato/SeratoTagTypes.h"
#include "utils/FileUtils.h"
#include "utils/Log.h"
#include "utils/OptionalRef.h"

#include <cstddef>
#include <cstdint>
#include <memory>
#include <optional>
#include <utility>
#include <variant>
#include <vector>

namespace audiobatch
{
/// Reports the graph preference independently of whether the selected track has finished analysis.
bool AudioBatchComponent::isLoudnessGraphEnabled() const noexcept
{
    return previewPreferences.loudnessGraphEnabled;
}

/// Reports whether decoded sample overload caps are visible.
bool AudioBatchComponent::isSampleOverloadVisible() const noexcept
{
    return previewPreferences.showSampleOverloads;
}

/// Reports whether source true-peak overload caps are visible.
bool AudioBatchComponent::isTruePeakOverloadVisible() const noexcept
{
    return previewPreferences.showTruePeakOverloads;
}

/// Reports the shared vertical overload-line preference, independently of cap visibility.
bool AudioBatchComponent::areOverloadLinesVisible() const noexcept
{
    return previewPreferences.showOverloadLines;
}

/// Changes sample-overload presentation without changing the measured history.
void AudioBatchComponent::toggleSampleOverloads()
{
    auto preferences = previewPreferences;
    preferences.showSampleOverloads = !preferences.showSampleOverloads;
    setPreviewPreferences(preferences);
}

/// Changes true-peak-overload presentation independently of decoded sample overloads.
void AudioBatchComponent::toggleTruePeakOverloads()
{
    auto preferences = previewPreferences;
    preferences.showTruePeakOverloads = !preferences.showTruePeakOverloads;
    setPreviewPreferences(preferences);
}

/// Changes both overload kinds' vertical lines without hiding their edge caps.
void AudioBatchComponent::toggleOverloadLines()
{
    auto preferences = previewPreferences;
    preferences.showOverloadLines = !preferences.showOverloadLines;
    setPreviewPreferences(preferences);
}

/// Shares the Audio Settings preference path without decoding audio or moving the playhead.
void AudioBatchComponent::toggleLoudnessGraph()
{
    auto preferences = previewPreferences;
    preferences.loudnessGraphEnabled = !preferences.loudnessGraphEnabled;
    setPreviewPreferences(preferences);
}

/// Reports the active spectral-colour preference without requiring a selected file.
bool AudioBatchComponent::isSeratoWaveformColouringEnabled() const noexcept
{
    return previewPreferences.seratoWaveformColours;
}

/// Switches the spectral-colour brush without altering cues, metadata, playback, zoom, or cached peaks.
void AudioBatchComponent::toggleSeratoWaveformColouring()
{
    auto preferences = previewPreferences;
    preferences.seratoWaveformColours = !preferences.seratoWaveformColours;
    setPreviewPreferences(preferences);
}

/// Reports the canonical live-chain setting to menu command descriptions.
bool AudioBatchComponent::isPluginPreviewEnabled() const noexcept
{
    return previewPreferences.pluginChainEnabled;
}

/// Reports compensation independently of whether live preview is currently enabled.
bool AudioBatchComponent::isPreviewLatencyCompensated() const noexcept
{
    return previewPreferences.latencyCompensated;
}

/// Reports whether the embedded album artwork is shown beside the file name.
bool AudioBatchComponent::isAlbumArtworkEnabled() const noexcept
{
    return previewPreferences.showAlbumArtwork;
}

/// Shows or hides the album artwork.
/// Disabling clears the thumbnail and drops pending work, and enabling reads the selected file's artwork at once.
void AudioBatchComponent::toggleAlbumArtwork()
{
    auto preferences = previewPreferences;
    preferences.showAlbumArtwork = !preferences.showAlbumArtwork;
    setPreviewPreferences(preferences);
}

/// Reports the shared, persisted custom-gain estimate visibility for menu check marks.
bool AudioBatchComponent::isCustomGainEstimatesEnabled() const noexcept
{
    return previewPreferences.showGainAdjustedMetrics;
}

/// Toggles estimates without modifying custom gain, source measurements, or playback.
void AudioBatchComponent::toggleCustomGainEstimates()
{
    auto preferences = previewPreferences;
    preferences.showGainAdjustedMetrics = !preferences.showGainAdjustedMetrics;
    setPreviewPreferences(preferences);
}

/// Requests the album artwork of the displayed file, unless this version was already requested.
/// A forced refresh reads it again, for a file rewritten under the same path.
/// While the option is off, it only remembers the file, so enabling it later can request the artwork.
void AudioBatchComponent::requestArtwork(const juce::File& file, const bool forceRefresh)
{
    const auto row = getSelectionDisplayRow(resultsTable.getSelectedRows(), resultsTable.getSelectedRow());
    if (!analysisResults.containsRow(row) || analysisResults[row].file != file) {
        return;
    }
    if (artwork.file != file) {
        clearArtwork();
        artwork.file = file;
    }
    if (!previewPreferences.showAlbumArtwork || !file.existsAsFile() || isFileBeingRewritten(file.getFullPathName())) {
        clearArtwork();
        return;
    }
    if (!forceRefresh && !artwork.needsRequest()) {
        return;
    }
    artwork.requested.emplace(file);
    artwork.image = {};
    artwork.completed = false;
    previewWorkspace.audioInfo.setArtwork({});
    if (artworkLoader.request(file) == 0) {
        artwork.completed = true;
    }
}

/// Drops the shown artwork and invalidates pending work, keeping the displayed file.
void AudioBatchComponent::clearArtwork()
{
    artworkLoader.cancel();
    artwork.invalidate();
    previewWorkspace.audioInfo.setArtwork({});
}

/// Adopts a decoded thumbnail only while the request is current, the option is on,
/// and the file is still the displayed and unchanged one.
/// A result with no artwork is remembered, so later panel refreshes do not read the file again.
void AudioBatchComponent::adoptArtwork(
    const utils::FileIdentity& identity,
    const std::uint64_t generation,
    juce::Image image
)
{
    const auto row = getSelectionDisplayRow(resultsTable.getSelectedRows(), resultsTable.getSelectedRow());
    if (!analysisResults.containsRow(row) || analysisResults[row].file != artwork.file
        || !previewPreferences.showAlbumArtwork || isFileBeingRewritten(identity.path)
        || !artworkLoader.canAdopt(identity, generation, artwork.file))
    {
        return;
    }
    artwork.image = std::move(image);
    artwork.completed = true;
    previewWorkspace.audioInfo.setArtwork(artwork.image);
}

/// Selects and plays the next listed file when the previewed one played to its end and continuation is on.
/// Rows whose analysis failed are skipped, and playback stops after the last row.
void AudioBatchComponent::continuePreviewAfterEnd()
{
    if (!previewPreferences.continuePlayback) {
        return;
    }
    const auto current = analysisResults.findRow(preview.getFile().getFullPathName());
    if (!current.has_value()) {
        return;
    }
    const auto next = findNextPlayableRow(analysisResults, *current);
    if (!next.has_value()) {
        return;
    }
    {
        // The finished file is no longer playing, so the selection itself must not decide to continue.
        const juce::ScopedValueSetter<bool> automaticSelection(automaticSelectionChange, true);
        resultsTable.selectRow(*next);
    }
    if (preview.getFile() == analysisResults[*next].file && previewPlayer.hasLoadedSource()) {
        previewPlayer.start();
    }
}

/// Reports whether active playback should continue after a user selects a different file.
bool AudioBatchComponent::isContinuePreviewPlaybackEnabled() const noexcept
{
    return previewPreferences.continuePlayback;
}

/// Reports whether newly loaded files use an eligible first cue as their initial position.
bool AudioBatchComponent::isPlayFromFirstCuePointEnabled() const noexcept
{
    return previewPreferences.playFromFirstCuePoint;
}

/// Toggles live processing through the same setter used by Audio Settings.
void AudioBatchComponent::togglePluginPreview()
{
    auto preferences = previewPreferences;
    preferences.pluginChainEnabled = !preferences.pluginChainEnabled;
    setPreviewPreferences(preferences);
}

/// Re-primes playback after changing the compensation policy.
void AudioBatchComponent::togglePreviewLatencyCompensation()
{
    auto preferences = previewPreferences;
    preferences.latencyCompensated = !preferences.latencyCompensated;
    setPreviewPreferences(preferences);
}

/// Toggles selection continuation without starting a currently stopped preview.
void AudioBatchComponent::toggleContinuePreviewPlayback()
{
    auto preferences = previewPreferences;
    preferences.continuePlayback = !preferences.continuePlayback;
    setPreviewPreferences(preferences);
}

/// Toggles cue-based initial positioning without seeking or starting an already loaded preview.
void AudioBatchComponent::togglePlayFromFirstCuePoint()
{
    auto preferences = previewPreferences;
    preferences.playFromFirstCuePoint = !preferences.playFromFirstCuePoint;
    setPreviewPreferences(preferences);
}

/// Returns the canonical visualization choice shared by menus and the Audio Settings panel.
PreviewViewMode AudioBatchComponent::getPreviewViewMode() const noexcept
{
    return previewPreferences.viewMode;
}

/// Changes only the presentation without reloading transport, source artifacts, gain, or the viewport.
void AudioBatchComponent::setPreviewViewMode(const PreviewViewMode mode)
{
    auto preferences = previewPreferences;
    preferences.viewMode = mode;
    setPreviewPreferences(preferences);
}

/// Returns the theme choice shared by menus and the Audio Settings panel.
ThemePreference AudioBatchComponent::getThemePreference() const noexcept
{
    return previewPreferences.theme;
}

/// Saves the theme choice. The window applies the theme when it is notified of the changed options.
void AudioBatchComponent::setThemePreference(const ThemePreference preference)
{
    auto preferences = previewPreferences;
    preferences.theme = preference;
    setPreviewPreferences(preferences);
}

/// Applies requested changes before publishing actual successful state to every preference surface.
void AudioBatchComponent::setPreviewPreferences(const AudioPreviewPreferences& preferences)
{
    if (!isValidLoudnessGraphRange(preferences.loudnessGraphMinimum, preferences.loudnessGraphMaximum)) {
        utils::logError("Rejected invalid loudness graph preferences");
        return;
    }
    const auto previous = previewPreferences;
    previewPreferences = preferences;
    if (previous.showAlbumArtwork != preferences.showAlbumArtwork) {
        if (preferences.showAlbumArtwork) {
            requestArtwork(artwork.file, true);
        } else {
            clearArtwork();
        }
    }
    if (!preferences.playFromFirstCuePoint) {
        previewPlayer.completeInitialPosition(0.0);
    }
    if (previous.latencyCompensated != preferences.latencyCompensated) {
        previewPlayer.setLatencyCompensated(preferences.latencyCompensated);
    }
    if (previous.pluginChainEnabled != preferences.pluginChainEnabled) {
        const auto enabled = previewPlayer.setPluginPreviewEnabled(preferences.pluginChainEnabled);
        juce::ignoreUnused(enabled);
    }
    previewPreferences.pluginChainEnabled = previewPlayer.isPluginPreviewEnabled();
    previewWorkspace.thumbnail.setViewMode(previewPreferences.viewMode);
    previewWorkspace.thumbnail.setOverloadIndicatorSettings(
        previewPreferences.showSampleOverloads,
        previewPreferences.showTruePeakOverloads,
        previewPreferences.showOverloadLines
    );
    previewWorkspace.thumbnail.setSeratoWaveformColouringEnabled(previewPreferences.seratoWaveformColours);
    previewWorkspace.thumbnail.setLoudnessGraphSettings(
        previewPreferences.loudnessGraphEnabled,
        previewPreferences.loudnessGraphMinimum,
        previewPreferences.loudnessGraphMaximum
    );
    updatePreviewInputGain(true);
    if (previous.showGainAdjustedMetrics != previewPreferences.showGainAdjustedMetrics) {
        const auto row = getSelectionDisplayRow(resultsTable.getSelectedRows(), resultsTable.getSelectedRow());
        if (analysisResults.containsRow(row)) {
            updateAudioInfo(analysisResults[row]);
        }
    }
    synchronizePreviewPreferences();
}

/// Persists the canonical preferences and updates check marks without generating recursive control callbacks.
void AudioBatchComponent::synchronizePreviewPreferences()
{
    if (audioSettingsComponent != nullptr) {
        audioSettingsComponent->setPreferences(previewPreferences);
    }
    previewWorkspace.previewChainToggle.setToggleState(
        previewPreferences.pluginChainEnabled, juce::dontSendNotification
    );
    const auto saved = saveAudioPreviewPreferences(*pluginAppProperties.getUserSettings(), previewPreferences);
    juce::ignoreUnused(saved);
    if (onViewOptionsChanged) {
        onViewOptionsChanged();
    }
}

/// Updates the fixed analysis cards and scrolling details, including pending and failed record states.
void AudioBatchComponent::updateAudioInfo(const AudioAnalysisRecord& record)
{
    if (record.file == preview.getFile() && record.file.existsAsFile() && !isFileBeingRewritten(record.fullPath)
        && preview.needsReload(record.file))
    {
        showAudioFile(record.file);
    }
    updatePreviewLoudnessHistory();
    updatePreviewInputGain();
    updateThumbnailDisplayGain();
    const auto seratoData = record.file == preview.getFile() ? preview.getSeratoData() : nullptr;
    const auto operation = fileActivity.getMessage(record.fullPath);
    const auto activity = fileActivity.getActiveLabel(record.fullPath);
    previewWorkspace.audioInfo.showRecord(
        record,
        activity.isNotEmpty() ? activity : operation.text,
        seratoData ? utils::OptionalRef<const serato::SeratoData>(*seratoData) : std::nullopt,
        previewPreferences.showGainAdjustedMetrics
    );
    // Follows the displayed record rather than the loaded preview,
    // so a pending or failed file whose audio cannot load still shows its artwork.
    requestArtwork(record.file);
    previewWorkspace.audioInfo.setArtwork(previewPreferences.showAlbumArtwork ? artwork.image : juce::Image());
}

/// Adopts only complete analysis of the unchanged file backing the loaded preview,
/// both its short-term loudness and its source overloads.
/// Selection, result, reconciliation, and output-replacement paths all pass through this check.
void AudioBatchComponent::updatePreviewLoudnessHistory()
{
    std::shared_ptr<const ShortTermLoudnessHistory> history;
    std::shared_ptr<const OverloadHistory> overloads;
    const auto row = getSelectionDisplayRow(resultsTable.getSelectedRows(), resultsTable.getSelectedRow());
    if (analysisResults.containsRow(row)) {
        const auto& record = analysisResults[row];
        const auto activity = fileActivity.getActivity(record.fullPath);
        if (preview.canDisplayAnalysis(record) && activity != FileActivity::waiting
            && activity != FileActivity::analyzing)
        {
            history = record.shortTermLoudness;
            overloads = record.overloads;
        }
    }
    previewWorkspace.thumbnail.setLoudnessHistory(std::move(history));
    previewWorkspace.thumbnail.setOverloadHistory(std::move(overloads));
}

/// Loads a file into the preview player and waveform, preferring cached waveform data over decoding the file again.
/// A file that fails to load stays selected with its preview cleared.
void AudioBatchComponent::showAudioFile(const juce::File& file)
{
    previewWorkspace.audioInfo.clear();
    previewWorkspace.thumbnail.setLoudnessHistory({});
    previewWorkspace.thumbnail.setOverloadHistory({});

    if (!preview.load(file, previewPreferences.playFromFirstCuePoint)) {
        clearPreviewDisplay();
        return;
    }

    updatePreviewInputGain(true);
    previewWorkspace.setPlaybackState(true, previewPlayer.isPlaying());
    previewWorkspace.zoomSlider.setValue(100.0, juce::dontSendNotification);

    const auto& loaded = std::get<LoadedPreview>(preview.getState());
    previewWorkspace.thumbnail.setPendingSource(
        previewPlayer.getLoadedLengthInSamples().value_or(0),
        previewPlayer.getLoadedDurationSeconds().value_or(0.0),
        loaded.identity
    );

    backgroundWork.selectAnalysisPreview(file, preview.getGeneration());
    requestSeratoPreview();
    updatePreviewLoudnessHistory();
}

/// Clears stale tag presentation and requests the current preview's independent metadata.
/// Captures file identity so same-path changes detected during reanalysis trigger a fresh read.
void AudioBatchComponent::requestSeratoPreview()
{
    previewWorkspace.thumbnail.setSeratoOverview({});
    previewWorkspace.thumbnail.setSeratoMarkers({});
    preview.requestSeratoData();
}

/// Adopts immutable colours, cues and track info only while the generation, file and URL still match.
/// Resolves a new file's pending cue start without overriding a manual seek or later metadata refresh.
/// Never reloads playback or changes waveform geometry, gain, zoom or peak-cache data.
void AudioBatchComponent::adoptSeratoPreview(
    const utils::FileIdentity& identity,
    const std::uint64_t generation,
    std::shared_ptr<const serato::SeratoData> data
)
{
    if (!preview.adoptSeratoData(identity, generation, std::move(data))) {
        return;
    }

    const auto seratoData = preview.getSeratoData();
    previewPlayer.completeInitialPosition(getPreviewStartPositionSeconds(
        previewPreferences,
        seratoData && seratoData->markers ? utils::OptionalRef<const serato::Markers>(*seratoData->markers)
                                          : std::nullopt,
        previewPlayer.getLoadedDurationSeconds().value_or(0.0)
    ));
    previewWorkspace.thumbnail.setSeratoOverview(
        seratoData && seratoData->overview ? std::shared_ptr<const serato::Overview>(seratoData, &*seratoData->overview)
                                           : nullptr
    );
    previewWorkspace.thumbnail.setSeratoMarkers(
        seratoData && seratoData->markers ? std::shared_ptr<const serato::Markers>(seratoData, &*seratoData->markers)
                                          : nullptr
    );
    if (const auto row = analysisResults.findRow(preview.getFile().getFullPathName())) {
        updateAudioInfo(analysisResults[*row]);
    }
}

/// Reopens the post-load gate with lightweight candidates only after foreground results and selection settle.
void AudioBatchComponent::resumePreviewEnrichment()
{
    if (!backgroundWork.isIdle()) {
        return;
    }
    std::vector<PreviewEnrichmentCandidate> candidates;
    candidates.reserve(static_cast<std::size_t>(analysisResults.size()));
    for (const auto& record : analysisResults) {
        if (record.isReady()) {
            candidates.push_back(
                {.file = record.file, .fileSize = record.fileSize, .modifiedTimeMs = record.modifiedTimeMs}
            );
        }
    }
    enrichment.completeForeground(std::move(candidates));
}

/// Adopts only artifact fields for the unchanged selected source, never playback or result-table records.
void AudioBatchComponent::adoptPreviewEnrichment(PreviewEnrichmentResult result)
{
    const auto* loaded = std::get_if<LoadedPreview>(&preview.getState());
    if (!enrichment.isCurrentLoad(result.loadGeneration) || result.selectionGeneration != preview.getGeneration()
        || loaded == nullptr || !loaded->identity.isSameVersion(result.identity)
        || !result.identity.describes(loaded->file) || isFileBeingRewritten(result.identity.path))
    {
        return;
    }
    if (result.tagsReady) {
        adoptSeratoPreview(result.identity, result.selectionGeneration, std::move(result.seratoData));
    }
    if (result.waveform && previewWorkspace.thumbnail.adoptWaveformData(*result.waveform, result.identity)) {
        preview.setWaveformLoadedFromCache(true);
    }
    if (result.spectrogramReady) {
        previewWorkspace.thumbnail.setSpectrogramData(std::move(result.spectrogram));
    }
}

/// Relabels and recolours the play button to match whether the transport is playing.
void AudioBatchComponent::updatePlaybackButtonForTransportState()
{
    if (!previewWorkspace.startStopButton.isEnabled()) {
        return;
    }

    previewWorkspace.setPlaybackState(true, previewPlayer.isPlaying());
}

/// Reacts to transport and output device changes, and to files dropped onto the waveform preview.
void AudioBatchComponent::changeListenerCallback(juce::ChangeBroadcaster* source)
{
    if (source == &previewPlayer) {
        updatePlaybackButtonForTransportState();
        updateOutputStatus();
        timerCallback();
        return;
    }

    if (source == &previewPlayer.getDeviceManager()) {
        updateOutputStatus();
        // Only a device chosen in the audio settings has a state, so automatic opens never replace the choice.
        if (const auto state = previewPlayer.createDeviceState(); state != nullptr) {
            auto* settings = pluginAppProperties.getUserSettings();
            settings->setValue(AUDIO_DEVICE_STATE_PROPERTY_KEY, state.get());
            settings->saveIfNeeded();
        }
        return;
    }

    if (source == &previewWorkspace.thumbnail) {
        const auto droppedFiles = previewWorkspace.thumbnail.getLastDroppedFiles();

        if (!droppedFiles.isEmpty()) {
            handleDroppedPaths(droppedFiles);
        }
    }
}

/// Stops playback and releases the preview file, transport source, and waveform so the file can be replaced.
void AudioBatchComponent::clearCurrentAudioPreview()
{
    preview.clear();
    enrichment.clearSelection();
    clearPreviewDisplay();
    artwork.file = juce::File();
}

/// Stops playback, closes the preview file, and clears the waveform, keeping the current file selected,
/// so the file on disk can be replaced or the preview reset.
void AudioBatchComponent::releasePreviewPlayback()
{
    preview.release();
    enrichment.clearSelection();
    clearPreviewDisplay();
}

/// Clears the waveform, the Serato overlays, the info panel, and the artwork, and disables the play button,
/// after the preview was released or failed to load.
/// The next info panel update requests the artwork of the displayed file again.
void AudioBatchComponent::clearPreviewDisplay()
{
    backgroundWork.selectAnalysisPreview({}, preview.getGeneration());
    previewWorkspace.thumbnail.setSeratoOverview({});
    previewWorkspace.thumbnail.setSeratoMarkers({});
    previewWorkspace.audioInfo.clear();
    clearArtwork();
    previewWorkspace.thumbnail.setURL(juce::URL());
    previewWorkspace.setPlaybackState(false, false);
}

/// Maps pinch-zoom gestures onto the waveform zoom slider.
void AudioBatchComponent::mouseMagnify(const juce::MouseEvent& /*event*/, const float scaleFactor)
{
    const auto newZoom = previewWorkspace.zoomSlider.getValue() * static_cast<double>(scaleFactor * scaleFactor);
    previewWorkspace.zoomSlider.setValue(newZoom);
}

/// Forwards the zoom slider value to the waveform preview.
void AudioBatchComponent::zoomLevelChanged(const double zoomLevel)
{
    previewWorkspace.thumbnail.setZoom(zoomLevel);
}

/// Updates the current selection's custom gain in-memory, in the cache, and the waveform preview.
void AudioBatchComponent::applyCustomGainToSelection(const std::optional<Decibels> gain)
{
    const auto selectedRows = resultsTable.getSelectedRows();
    if (selectedRows.size() == 0) {
        return;
    }

    std::vector<CustomGainUpdate> changedGains;

    for (int index = 0; index < selectedRows.size(); ++index) {
        const auto rowNumber = selectedRows[index];

        if (!analysisResults.containsRow(rowNumber)) {
            continue;
        }

        const auto& record = analysisResults[rowNumber];
        CustomGainEdit edit {.fileSize = record.fileSize, .modifiedTimeMs = record.modifiedTimeMs, .gain = gain};
        if (backgroundWork.isAnalysisInProgress()) {
            // The record can describe an earlier version of the file than the one that is being analyzed.
            const auto current = AudioAnalysisRecord::fromFile(record.file);
            edit.fileSize = current.fileSize;
            edit.modifiedTimeMs = current.modifiedTimeMs;
        }
        static_cast<void>(analysisResults.setCustomGain(rowNumber, edit));
        // A new explicit edit still matters when another application changed the persisted value.
        // In particular, clearing an already empty local value must clear a newer persisted gain.
        changedGains.push_back({
            .file = record.file,
            .customGain = gain,
            .fileSize = edit.fileSize,
            .modifiedTimeMs = edit.modifiedTimeMs,
        });
    }

    // Slider drags coalesce pending explicit edits by path on the worker, keeping immediate in-memory feedback.
    // The cache logs its own failures, and the table keeps the gains either way.
    if (!changedGains.empty()) {
        enrichment.storeCustomGains(std::move(changedGains));
        resultsTable.repaint();
        updateThumbnailDisplayGain();
        updatePreviewInputGain();
        const auto row = getSelectionDisplayRow(resultsTable.getSelectedRows(), resultsTable.getSelectedRow());
        if (analysisResults.containsRow(row)) {
            updateAudioInfo(analysisResults[row]);
        }
    }
}

/// Applies only the loaded file's gain, not another selected row's slider value or any normalization target.
void AudioBatchComponent::updatePreviewInputGain(const bool immediately)
{
    LinearGain gain;
    if (const auto row = analysisResults.findRow(preview.getFile().getFullPathName())) {
        const auto& record = analysisResults[*row];
        if (preview.canDisplayAnalysis(record) && record.customGain) {
            gain = record.customGain->toLinearGain();
        }
    }
    previewPlayer.setInputGain(gain, immediately);
}

/// Syncs the gain slider with the record shown for the current selection.
void AudioBatchComponent::updateGainControlsForSelection()
{
    const auto selectedRows = resultsTable.getSelectedRows();
    const bool hasSelection = selectedRows.size() > 0;

    previewWorkspace.gainSlider.setEnabled(hasSelection);

    if (!hasSelection) {
        previewWorkspace.gainSlider.setValue(0.0, juce::dontSendNotification);
        return;
    }

    // Use the currently selected display row to drive the slider value.
    int referenceRow = selectedRows[0];
    if (const auto previewFile = preview.getFile(); previewFile.existsAsFile()) {
        if (const auto currentRow = analysisResults.findRow(previewFile.getFullPathName());
            currentRow.has_value() && selectedRows.contains(*currentRow))
        {
            referenceRow = *currentRow;
        }
    }

    if (!analysisResults.containsRow(referenceRow)) {
        return;
    }

    const auto& record = analysisResults[referenceRow];
    previewWorkspace.gainSlider.setValue(
        static_cast<double>(record.customGain.value_or(Decibels {}).value), juce::dontSendNotification
    );
}

/// Applies the current file's custom gain to the waveform preview as a display-only scale factor.
void AudioBatchComponent::updateThumbnailDisplayGain()
{
    const auto previewFile = preview.getFile();
    if (!previewFile.existsAsFile()) {
        previewWorkspace.thumbnail.setDisplayGain(1.0f);
        return;
    }

    const auto currentRow = analysisResults.findRow(previewFile.getFullPathName());
    if (!currentRow.has_value()) {
        previewWorkspace.thumbnail.setDisplayGain(1.0f);
        return;
    }

    const auto& record = analysisResults[*currentRow];
    previewWorkspace.thumbnail.setDisplayGain(
        preview.canDisplayAnalysis(record) ? record.customGain.value_or(Decibels {}).toLinearGain().value : 1.0f
    );
}
}  // namespace audiobatch
