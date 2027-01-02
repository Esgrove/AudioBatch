/// Main GUI component of the application.
/// Declares AudioBatchComponent, which owns the analysis results table, the preview and its workspace controls,
/// folder scanning, per-file gains, and the plugin chain and processing flow.
/// It starts background analysis, normalization, and plugin processing through BackgroundWorkController,
/// and applies their results to the table and the preview as the controller's listener.

#pragma once

#include "analysis/AnalysisCache.h"
#include "gui/ArtworkLoader.h"
#include "gui/AudioBatchComponentState.h"
#include "gui/AudioFileTableModel.h"
#include "gui/AudioPreviewPlayer.h"
#include "gui/BackgroundWorkController.h"
#include "gui/components/AudioSettingsComponent.h"
#include "gui/components/PreviewWorkspace.h"
#include "gui/components/StatusBar.h"
#include "gui/FileActivityTracker.h"
#include "gui/FileListRoots.h"
#include "gui/GuiLayout.h"
#include "gui/LiveChain.h"
#include "gui/PreviewController.h"
#include "gui/PreviewEnrichmentScheduler.h"
#include "gui/ResultsModel.h"
#include "gui/ResultsSorting.h"
#include "plugins/PluginLibrary.h"
#include "plugins/PluginProcessing.h"
#include "plugins/PluginScanner.h"

#include <JuceHeader.h>

#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <thread>
#include <vector>

namespace audiobatch
{
/// An output that a normalization or processing pass committed in place of its source file.
struct CommittedOutput {
    /// Source file whose row the output replaces.
    juce::File source;
    /// Analysis of the output file, which may have a new path when the source was converted.
    AudioAnalysisRecord output;
};

/// Per-view dependencies. Test builds default to owned scratch storage, deletion, and no audio hardware.
struct AudioBatchComponentConfig {
    AudioBatchComponentConfig();

    // Scratch storage must outlive every path and disposer that can refer into it.

#ifdef AUDIOBATCH_TESTING
    /// Keeps a unique scratch directory alive until every worker using these paths has stopped.
    std::shared_ptr<juce::TemporaryFile> testDirectory;
#endif
    /// Explicit database path, independent of the process environment.
    std::optional<juce::File> cacheDatabaseFile;
    /// Explicit settings options, also locating plugin lists and chain presets.
    std::optional<juce::PropertiesFile::Options> settingsOptions;
    /// Name of the lock that keeps plugin scans of different processes apart.
    juce::String pluginScanLockName {PLUGIN_SCAN_LOCK_NAME};
    /// Replaces trash disposal for every file-writing operation when supplied.
    utils::FileDisposer disposeFile;
    /// Disables device opens and the hardware settings panel when false.
    bool allowAudioHardware {true};
};

#ifdef AUDIOBATCH_TESTING
class AudioBatchIntegrationTest;

namespace tests
{
class FileListTests;
}
#endif

/// Main application view that coordinates analysis, playback preview, and file-list interactions.
class AudioBatchComponent :
    public juce::Component,
    public juce::FileDragAndDropTarget,
    public juce::DragAndDropContainer,
    juce::ChangeListener,
    juce::KeyListener,
    private juce::Timer,
    private juce::ComponentListener,
    private BackgroundWorkListener
{
public:
    explicit AudioBatchComponent(AudioBatchComponentConfig config = {});

    ~AudioBatchComponent() override;

    AudioBatchComponent(const AudioBatchComponent&) = delete;
    AudioBatchComponent& operator=(const AudioBatchComponent&) = delete;
    AudioBatchComponent(AudioBatchComponent&&) = delete;
    AudioBatchComponent& operator=(AudioBatchComponent&&) = delete;

    [[nodiscard]] juce::PopupMenu createColumnsMenu(int firstItemId) const;
    [[nodiscard]] juce::PopupMenu createOutputDeviceMenu(int firstItemId);
    [[nodiscard]] PreviewViewMode getPreviewViewMode() const noexcept;
    [[nodiscard]] ThemePreference getThemePreference() const noexcept;

    [[nodiscard]] juce::String describeNormalizationTarget() const;

    /// Returns the plugin chain, which the constructor creates and the destructor destroys.
    [[nodiscard]] LiveChain& getLiveChain() const noexcept
    {
        return *liveChain;
    }

    [[nodiscard]] bool areOverloadLinesVisible() const noexcept;
    [[nodiscard]] bool canNormalizeSelection() const;
    [[nodiscard]] bool canProcessSelection() const;
    [[nodiscard]] bool hasSelectedRecords() const;
    [[nodiscard]] bool isAlbumArtworkEnabled() const noexcept;
    [[nodiscard]] bool isBackgroundWorkRunning() const noexcept;
    [[nodiscard]] bool isContinuePreviewPlaybackEnabled() const noexcept;
    [[nodiscard]] bool isCustomGainEstimatesEnabled() const noexcept;
    [[nodiscard]] bool isFileOperationInProgress() const noexcept;
    [[nodiscard]] bool isLoudnessGraphEnabled() const noexcept;
    [[nodiscard]] bool isPlayFromFirstCuePointEnabled() const noexcept;
    [[nodiscard]] bool isPluginPreviewEnabled() const noexcept;
    [[nodiscard]] bool isPreviewLatencyCompensated() const noexcept;
    [[nodiscard]] bool isPreviewSectionExpanded() const noexcept;
    [[nodiscard]] bool isSampleOverloadVisible() const noexcept;
    [[nodiscard]] bool isSeratoWaveformColouringEnabled() const noexcept;
    [[nodiscard]] bool isTruePeakOverloadVisible() const noexcept;

    void addFiles();
    void addRootFolder();
    void cancelCurrentWork();
    void chooseRootFolder();
    void clearAllRecords();
    void clearSelectedCustomGain();
    void fitPreviewToControls();
    void handleColumnsMenuItem(int itemId, int firstItemId);
    void handleOutputDeviceMenuItem(int itemId, int firstItemId);
    void moveSelectedRecordsToTrash(bool promptForConfirmation);
    void normalizeAllRecords();
    void normalizeSelectedRecords();
    void openPaths(const juce::StringArray& paths, bool appendToRoots);
    void openSelectedParentFolders();
    void processAllRecords();
    void processSelectedRecords();
    void reanalyzeSelectedRecords();
    void removeSelectedRecords();
    void rescanCurrentRoot();
    void revealSelectedRecord();
    void selectAllRecords();
    void setPreviewViewMode(PreviewViewMode mode);
    void setThemePreference(ThemePreference preference);
    void setViewOptionsChangedCallback(std::function<void()> callback);
    void refreshCacheLimits();
    void showAudioSettingsWindow();
    void storeCacheLimits(const CacheLimits& limits);
    void showSupportedNormalizationFormats();
    void stopPlayback();
    void toggleAlbumArtwork();
    void toggleContinuePreviewPlayback();
    void toggleCustomGainEstimates();
    void toggleLoudnessGraph();
    void toggleOverloadLines();
    void togglePlayFromFirstCuePoint();
    void togglePluginPreview();
    void togglePreviewLatencyCompensation();
    void togglePreviewSection();
    void toggleSampleOverloads();
    void toggleSeratoWaveformColouring();
    void toggleTruePeakOverloads();

    // juce::Component
    bool keyPressed(const juce::KeyPress& key) override;

    void lookAndFeelChanged() override;
    void mouseMagnify(const juce::MouseEvent& event, float scaleFactor) override;
    void paint(juce::Graphics& graphics) override;
    void resized() override;

    // juce::FileDragAndDropTarget
    bool isInterestedInFileDrag(const juce::StringArray& files) override;

    void filesDropped(const juce::StringArray& files, int /*x*/, int /*y*/) override;

protected:
    bool shouldDropFilesWhenDraggedExternally(
        const juce::DragAndDropTarget::SourceDetails& sourceDetails,
        juce::StringArray& files,
        bool& canMoveFiles
    ) override;

private:
#ifdef AUDIOBATCH_TESTING
    friend class AudioBatchIntegrationTest;
    friend class tests::FileListTests;
#endif

    void timerCallback() override;

    ArtworkLoader::Completion createArtworkCompletion();
    PreviewEnrichmentScheduler::Completion createPreviewEnrichmentCompletion();

    juce::Array<juce::File> getSelectedListedFiles() const;
    juce::Array<juce::File> getSelectedRecordFiles() const;
    [[nodiscard]] juce::Array<juce::File> releasePreviewBeforeProcessing(
        const std::vector<AudioAnalysisRecord>& records
    );
    [[nodiscard]] juce::PopupMenu createFileContextMenu(const juce::Array<juce::File>& selectedFiles) const;
    juce::StringArray getSelectedRecordPaths() const;

    [[nodiscard]] std::vector<AudioAnalysisRecord> getAllReadyRecords() const;
    std::vector<AudioAnalysisRecord> getSelectedNormalizableRecords() const;
    [[nodiscard]] std::vector<AudioAnalysisRecord> getSelectedProcessableRecords() const;

    [[nodiscard]] bool hasAnyRecords() const;
    [[nodiscard]] bool isFileBeingRewritten(const juce::String& fullPath) const;

    [[nodiscard]] int getExpandedPreviewHeight() const;
    int getSelectionDisplayRow(const juce::SparseSet<int>& selectedRows, int lastRowSelected) const;

    void addRoots(const juce::Array<juce::File>& paths);
    void adoptArtwork(const utils::FileIdentity& identity, std::uint64_t generation, juce::Image image);
    void adoptPreviewEnrichment(PreviewEnrichmentResult result);
    void adoptSeratoPreview(
        const utils::FileIdentity& identity,
        std::uint64_t generation,
        std::shared_ptr<const serato::SeratoData> data
    );
    void applyCustomGainToSelection(std::optional<Decibels> gain);
    void clearArtwork();
    void clearCurrentAudioPreview();
    void clearPreviewDisplay();
    void configurePreviewControls();
    void configureProcessingControls();
    void configureResultsTable();

    // Selection and input routing.
    void continuePreviewAfterEnd();
    void handleDroppedPaths(const juce::StringArray& paths);
    void handleFileContextMenuRequested(int row, const juce::MouseEvent& event);
    void handleSecondarySortRequested(AudioFileTableColumn column);
    void handleSelectionChanged(int lastRowSelected);
    void handleSortRequested(std::optional<AudioFileTableColumn> column, bool isForwards);
    void launchFolderChooser(bool appendToRoots);
    void normalizeRecords(const std::vector<AudioAnalysisRecord>& recordsToNormalize);
    void openDialogWindow(
        SafePointer<juce::DialogWindow>& window,
        const SafePointer<juce::Component>& component,
        const juce::String& title,
        int initialWidth = layout::DIALOG_CONTENT_WIDTH,
        int initialHeight = layout::DIALOG_CONTENT_HEIGHT
    );
    void processRecords(const std::vector<AudioAnalysisRecord>& records);

    // Result reconciliation and selection preservation.
    void reconcilePendingAnalysisResults();
    void refreshSortIndicators() const;
    void refreshTablePreservingSelection(const juce::StringArray& selectedPaths);
    void releasePreviewPlayback();
    void removeRecordsByPath(const juce::StringArray& removedPaths, int fallbackRow);
    void repaintStatusColumn();
    void replaceRecordsAfterOperation(const std::vector<CommittedOutput>& outputs);
    void reportFolderLimit(int skippedFolders);
    void requestArtwork(const juce::File& file, bool forceRefresh = false);
    void requestSeratoPreview();
    void restoreSelectionByPaths(const juce::StringArray& selectedPaths);
    void resumePreviewEnrichment();
    void runMoveToTrash(
        const juce::Array<juce::File>& filesToTrash,
        const juce::StringArray& removedPaths,
        int fallbackRow
    );
    void setExpandedLayout(int previewHeight);
    void setPreviewPreferences(const AudioPreviewPreferences& preferences);
    void setRoots(const juce::Array<juce::File>& paths);
    void showAudioFile(const juce::File& file);
    void showFileContextMenu(int row, juce::Point<int> screenPosition);
    void showPluginProcessingWarning(const juce::String& message);
    void startAnalysis(const juce::Array<juce::File>& inputPaths, bool recursive, bool forceRefresh, AnalysisRows rows);
    void synchronizePreviewPreferences();

    // Refresh the presented state after model or preview changes.
    void updateAudioInfo(const AudioAnalysisRecord& record);
    void updateCurrentRootLabel();
    void updateGainControlsForSelection();
    void updateOutputStatus();
    void updatePlaybackButtonForTransportState();
    void updatePreviewAnimation();
    void updatePreviewInputGain(bool immediately = false);
    void updatePreviewLoudnessHistory();
    void updateProcessButtonState();
    void updateProgressIndicators();
    void updateResultsTableColumnWidths() const;
    void updateStatusLabel();
    void setListStatusText(const juce::String& text);
    void updateThumbnailDisplayGain();
    void zoomLevelChanged(double zoomLevel);

    // juce::ChangeListener
    void changeListenerCallback(juce::ChangeBroadcaster* source) override;

    // juce::KeyListener
    bool keyPressed(const juce::KeyPress& key, juce::Component* originatingComponent) override;

    // juce::ComponentListener
    void componentVisibilityChanged(juce::Component& component) override;

    // BackgroundWorkListener
    void analysisCompleted(const AnalyzingWork& run, int totalFiles) override;
    void analysisPlanReceived(const AnalysisPlan& plan, const AnalyzingWork& run) override;
    void analysisResultsReceived(std::vector<AudioAnalysisRecord> records) override;
    void normalizeCompleted(const NormalizingWork& pass, int totalFiles) override;
    void normalizeResultsReceived(std::vector<AudioNormalizationResult> results) override;
    void processingCompleted(const ProcessingWork& pass, int totalFiles) override;
    void processingResultsReceived(std::vector<PluginProcessingResult> results) override;
    void processingStartFailed(const juce::String& errorMessage) override;

    // Owners precede borrowers and worker dependencies here: cache before pruning and enrichment,
    // results before the model, player/settings before the workspace, library before the live chain,
    // and table/activity before background work. Keep these dependency groups in lifetime order.
    /// Notifies the window when the theme, command labels, or check marks need refreshing.
    std::function<void()> onViewOptionsChanged;

    /// Per-view storage, disposal, and device policy, fixed for the view lifetime.
    AudioBatchComponentConfig configuration;

    /// The SQLite cache of the analysis results, waveforms, custom gains, and Serato tags.
    AnalysisCache analysisCache;

    /// Removes cached rows of deleted files in the background after startup.
    /// Declared after the cache, so it is stopped and joined before the cache is destroyed.
    std::jthread cachePruneThread;
    /// Reads, stores, and applies the cache limits in the order of the user's choices.
    /// Stopped explicitly before the cache is destroyed, and declared after it.
    juce::ThreadPool cacheLimitsPool {1};
    /// Counts the limit choices, so a slower read never replaces a newer choice in the dialog.
    int cacheLimitsRevision {0};

    /// The rows of the results table. Declared before the table model, which refers to it.
    ResultsModel analysisResults;
    /// Paints and sorts the rows in the results table.
    AudioFileTableModel fileTableModel;
    /// The application settings, which keep the chain, the plugin list location, and the preferences.
    juce::ApplicationProperties pluginAppProperties;
    /// Divides the height between the results table and the expanded workspace.
    juce::StretchableLayoutManager mainVerticalLayout;
    /// The divider that the user drags between the results table and the workspace.
    juce::StretchableLayoutResizerBar waveformResizeBar {&mainVerticalLayout, 1, false};

    /// Plays the previewed file.
    /// Declared before the thumbnail and the audio settings component, which hold references into it.
    AudioPreviewPlayer previewPlayer {configuration.allowAudioHardware};

    /// The previewed file and its Serato tags.
    /// Selected artifact requests use the shared enrichment scheduler, never a separate decoder worker.
    PreviewController preview {
        previewPlayer,
        [this](const utils::FileIdentity& identity, const std::uint64_t generation) {
            enrichment.select(identity, generation);
        }
    };

    /// The only admission path for native waveform and Serato repair, with its own background cache connection.
    PreviewEnrichmentScheduler enrichment {analysisCache.getDatabaseFile(), createPreviewEnrichmentCompletion()};

    /// Reads the album artwork of the selected file on its own worker, so it never delays the Serato cue start.
    /// Stopped explicitly before GUI cleanup.
    ArtworkLoader artworkLoader {createArtworkCompletion()};
    /// The album artwork of the selected file.
    ArtworkState artwork;

    /// The known plugins, created in the constructor once the settings storage is set up.
    /// Declared before the chain, which creates its processors through it.
    std::unique_ptr<PluginLibrary> pluginLibrary;
    /// The plugin chain, created in the constructor after the library.
    std::unique_ptr<LiveChain> liveChain;

    /// The waveform, metrics, and controls below the results table.
    /// Declared after the player and the settings it refers to.
    PreviewWorkspace previewWorkspace {previewPlayer, pluginAppProperties};

    /// The audio settings dialog, created when it is first opened.
    SafePointer<juce::DialogWindow> settingsWindow;
    /// Every dialog window the component opened, deleted when it is destroyed.
    juce::Array<SafePointer<juce::DialogWindow>> childWindows;
    /// The folders and individually added files that the list is scanned from.
    FileListRoots listRoots;
    /// The content of the audio settings dialog.
    std::unique_ptr<AudioSettingsComponent> audioSettingsComponent;
    /// The preview preferences, kept in the settings and shown in the audio settings dialog.
    AudioPreviewPreferences previewPreferences;
    /// The table of the analyzed files.
    juce::TableListBox resultsTable;
    /// The folder chooser while it is open.
    std::unique_ptr<juce::FileChooser> directoryChooser;
    /// Device names captured when the output submenu opens, keeping result ids stable.
    juce::StringArray outputMenuDevices;
    /// Backend name paired with each retained device name, including inactive device types.
    juce::StringArray outputMenuTypes;
    /// Shows the tooltips of the main window.
    std::unique_ptr<juce::TooltipWindow> tooltipWindow;

    /// Primary and secondary sort columns of the results table.
    results_sorting::SortState sortState {
        .primaryColumn = AudioFileTableColumn::overallPeak,
        .secondaryColumn = std::nullopt,
        .statusText = {},
    };

    /// Activity, progress, and last operation messages per file, shown in the status column.
    /// Its callback also runs on every animation tick while files are busy, which keeps the overall progress current.
    FileActivityTracker fileActivity {resultsTable, [this] {
                                          repaintStatusColumn();
                                          updateProgressIndicators();
                                      }};

    /// Runs the analysis, normalization, and plugin processing passes, one at a time.
    /// Declared after the cache and the activity tracker it refers to,
    /// so it is destroyed, and its workers stopped, before them.
    BackgroundWorkController backgroundWork {analysisCache, fileActivity, *this};

    /// Root folders, background activity, audio output device, and overall progress along the bottom of the window.
    StatusBar statusBar;

    /// True while the component itself changes the selection, so loading the file does not count as a user choice.
    bool automaticSelectionChange {false};

    /// True once the final startup bounds have selected the controls-fit height.
    /// Repeated startup notifications must not override a manually adjusted divider.
    bool previewFitInitialized {false};
    /// Expanded divider allocation is independent of the animated or compact workspace.
    bool previewSectionExpanded {true};
    /// True while the status text is owned by the optional preview-artifact pass.
    bool backgroundPreviewStatusVisible {false};
    /// True once an expanding animation ended, so the next layout gives the divider back its expanded height.
    bool restoreExpandedLayout {false};

    /// Files that the last scan left out because their path is not valid Unicode.
    int invalidNameCount {0};

    /// When the running collapse or expand animation started.
    double animationStartedAtMilliseconds {0.0};

    /// Height of the workspace when the running animation started.
    int animationStartHeight {0};
    /// Height of the workspace in the last layout.
    int currentPreviewHeight {0};
    /// Shared height of the last expanded layout, which tells a resized window from a dragged divider.
    int expandedLayoutHeight {0};
    /// Expanded workspace height, independent of window resizing and adjusted by dragging the divider.
    int expandedPreviewHeight {0};
    /// Height above the status bar that the table and the workspace share.
    int workspaceAvailableHeight {0};

    /// Lays the view out on every display frame while the workspace collapses or expands.
    /// Kept last so callbacks detach before the layout state is destroyed.
    juce::VBlankAttachment previewAnimationAttachment;

    JUCE_LEAK_DETECTOR(AudioBatchComponent)
};
}  // namespace audiobatch
