/// Factory functions for the AudioBatch unit test suites.
/// Each suite lives in its own source file and is created explicitly by TestMain.cpp,
/// instead of registering itself through a static instance, which would need a global constructor.

#pragma once

#include <JuceHeader.h>

#include <memory>

namespace audiobatch::tests
{
/// Creates the suite that checks the plans, results, and replaced runs of the analysis coordinator.
std::unique_ptr<juce::UnitTest> createAnalysisCoordinatorTests();
/// Creates the suite that checks selected-file progressive waveform publication and stale snapshot rejection.
std::unique_ptr<juce::UnitTest> createAnalysisPreviewTests();
/// Creates the suite that analyzes the committed audio fixtures and checks the measured levels.
std::unique_ptr<juce::UnitTest> createAnalysisTests();
/// Creates the suite that checks artwork extraction, bounded thumbnail decoding, and stale artwork rejection.
std::unique_ptr<juce::UnitTest> createArtworkTests();
/// Creates the suite that checks the length, position, and notices of damaged and unusual audio files.
std::unique_ptr<juce::UnitTest> createAudioReaderTests();
/// Creates the suite that checks the blocked reasons and progress of the background work of the main view.
std::unique_ptr<juce::UnitTest> createBackgroundWorkTests();
/// Creates the suite that checks cache storage and invalidation against a temporary database.
std::unique_ptr<juce::UnitTest> createCacheTests();
/// Creates the suite that checks CLI argument parsing and validation.
std::unique_ptr<juce::UnitTest> createCliTests();
/// Creates the suite that checks the per-file activity labels and operation messages of the results table.
std::unique_ptr<juce::UnitTest> createFileActivityTests();
/// Creates the suite that checks which files the main view lists, and what it keeps for them, without a window.
std::unique_ptr<juce::UnitTest> createFileListTests();
/// Creates the suite that checks the peak, loudness, and file property display formatting.
std::unique_ptr<juce::UnitTest> createFormatTests();
/// Creates the suite that checks the embedded UI fonts and the text geometry of the look-and-feel.
std::unique_ptr<juce::UnitTest> createGuiFontTests();
/// Creates the suite that checks the dark and light palettes and the theme preference.
std::unique_ptr<juce::UnitTest> createThemeTests();

/// Creates the suite that checks streaming measurement, PCM roundtrips, and invalid input.
std::unique_ptr<juce::UnitTest> createMeasurementTests();
/// Creates the suite that checks reading and writing tags across formats.
std::unique_ptr<juce::UnitTest> createMetadataTests();
/// Creates the suite that checks normalization output paths, collisions, and the written audio.
std::unique_ptr<juce::UnitTest> createNormalizationTests();
/// Creates the suite that checks the files a normalization run queues, what it publishes, and its cancellation.
std::unique_ptr<juce::UnitTest> createNormalizeCoordinatorTests();
/// Creates the suite that checks the source overload history, its blob and cache storage, and its projection.
std::unique_ptr<juce::UnitTest> createOverloadHistoryTests();

/// Creates the suite that checks the queuing, cancellation, and stop requests of plugin processing runs,
/// and the creation of their plugin chains.
std::unique_ptr<juce::UnitTest> createPluginCoordinatorTests();
/// Creates the suite that saves and loads chain presets,
/// and null tests the output of the repository's test VST3 against the committed expected files.
std::unique_ptr<juce::UnitTest> createPluginPresetTests();
/// Creates the suite that checks the plugin scan lock, the known-plugins list file, and the CLI plugin listing.
std::unique_ptr<juce::UnitTest> createPluginScanTests();
/// Creates the suite that checks the transitions between an empty, released, and loaded preview.
std::unique_ptr<juce::UnitTest> createPreviewControllerTests();
/// Creates the suite that checks preview admission policy and native waveform serialization.
std::unique_ptr<juce::UnitTest> createPreviewEnrichmentTests();
/// Creates the suite that checks the live preview renderer and the latency of the preview chain.
std::unique_ptr<juce::UnitTest> createPreviewPlaybackTests();
/// Creates the suite that checks the preview player, its simulated output device, and the preview preferences.
std::unique_ptr<juce::UnitTest> createPreviewPlayerTests();
/// Creates the suite that runs files through in-process test plugins.
std::unique_ptr<juce::UnitTest> createProcessingTests();
/// Creates the suite that pins real metadata containers to independently decoded expectations.
std::unique_ptr<juce::UnitTest> createRealMetadataTests();
/// Creates the suite that checks merging, removing, and sorting the rows of the results table.
std::unique_ptr<juce::UnitTest> createResultsModelTests();

/// Creates the suite that checks bounded Serato Overview parsing and numeric serialization.
std::unique_ptr<juce::UnitTest> createSeratoOverviewTests();
/// Creates the suite that checks bounded preview loading, stale delivery rejection and cache restart.
std::unique_ptr<juce::UnitTest> createSeratoPreviewLoaderTests();
/// Creates the suite that checks cue arrows, selection resets and musical metadata in the GUI preview.
std::unique_ptr<juce::UnitTest> createSeratoPreviewTests();
/// Creates the suite that checks the Serato tag rows of the analysis cache.
std::unique_ptr<juce::UnitTest> createSeratoTagCacheTests();
/// Creates the suite that checks read-only Serato GEOB and FLAC extraction on temporary copies.
std::unique_ptr<juce::UnitTest> createSeratoTagReaderTests();
/// Creates the suite that checks synthetic metadata payloads and bounded per-kind cache codecs.
std::unique_ptr<juce::UnitTest> createSeratoTagsTests();
/// Creates the suite that runs RapidCheck property checks of the formats and rules shared with the Rust application.
std::unique_ptr<juce::UnitTest> createPropertyTests();
/// Creates the suite that checks the results table column comparators and sort order.
std::unique_ptr<juce::UnitTest> createSortingTests();
/// Creates the suite that checks calibrated spectral analysis, bounded aggregation, and the shared spectral codec.
std::unique_ptr<juce::UnitTest> createSpectrogramTests();
/// Creates the suite that compares spectral calibration and high-frequency cutoffs with shared independent fixtures.
std::unique_ptr<juce::UnitTest> createSpectrogramFixtureTests();
/// Creates the suite that checks playback-clock formatting and independent status-bar sections.
std::unique_ptr<juce::UnitTest> createPlaybackStatusTests();
/// Creates the suite that checks click-and-release seeking with the production preview transport.
std::unique_ptr<juce::UnitTest> createPreviewSeekTests();
/// Creates the suite that checks writing the embedded user guide.
std::unique_ptr<juce::UnitTest> createUserGuideTests();
/// Creates the suite that checks the shared file, format, string, cancellation, and decode failure helpers.
std::unique_ptr<juce::UnitTest> createUtilsTests();
}  // namespace audiobatch::tests
