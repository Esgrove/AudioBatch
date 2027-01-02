/// Tests for AnalysisCache against a temporary SQLite database.
/// Covers the round trip of a stored record and its waveform,
/// invalidation when the size or the modification time of the file changes on disk,
/// the migration of a database written by an older version,
/// and the loudness history, including a cached graph that the coordinator serves.
/// SeratoTagCacheTests.cpp covers the Serato tag rows.
/// AnalysisCoordinatorTests.cpp covers the plans and the replaced runs of the coordinator.
/// The cached files are copies of the committed fixtures.

#include "analysis/AnalysisCache.h"
#include "analysis/AnalysisCacheColumns.h"
#include "analysis/AnalysisCachePaths.h"
#include "analysis/AnalysisCoordinator.h"
#include "analysis/AudioAnalysis.h"
#include "analysis/AudioAnalysisFormatting.h"
#include "analysis/AudioAnalysisTypes.h"
#include "analysis/CacheLimits.h"
#include "analysis/NativeWaveformData.h"
#include "analysis/SpectrogramData.h"
#include "analysis/Sqlite.h"
#include "analysis/SqliteTransaction.h"
#include "normalization/AudioNormalization.h"
#include "serato/SeratoOverview.h"
#include "serato/SeratoTagCache.h"
#include "serato/SeratoTagTypes.h"
#include "TestHelpers.h"
#include "TestSuites.h"
#include "utils/FileUtils.h"
#include "utils/StringFormat.h"
#include <condition_variable>

#include <array>
#include <atomic>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <filesystem>
#include <limits>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <sqlite3.h>
#include <thread>
#include <utility>
#include <variant>
#include <vector>

namespace audiobatch::tests
{
namespace
{
/// The parts of a cached row that decide which one is left when two spellings of its path are merged.
struct SpellingRow {
    /// Modification time of the file version that the row describes.
    int modifiedTimeMs {0};
    /// When the row was written.
    int updatedAtMs {0};
    /// The gain that the user set, in whole decibels.
    std::optional<int> customGain;
};

/// Builds a minimal valid native thumbnail with the measured source geometry, without decoding audio.
juce::MemoryBlock waveformForRecord(const AudioAnalysisRecord& record)
{
    constexpr int detail {256};
    const auto points = static_cast<int>(record.lengthInSamples / detail + 1);
    juce::MemoryBlock result;
    juce::MemoryOutputStream output(result, false);
    output.write("jatm", 4);
    output.writeInt(detail);
    output.writeInt64(record.lengthInSamples);
    output.writeInt64(record.lengthInSamples);
    output.writeInt(points);
    output.writeInt(record.channels);
    output.writeInt(record.sampleRate);
    output.writeInt64(0);
    output.writeInt64(0);
    output.writeRepeatedByte(0, static_cast<std::size_t>(points) * static_cast<std::size_t>(record.channels) * 2);
    return result;
}

/// Makes a deterministic canonical artifact without performing spectral analysis.
SpectrogramData spectrogramForRecord(const AudioAnalysisRecord& record)
{
    SpectrogramData data;
    data.sampleRate = record.sampleRate;
    data.channelCount = record.channels;
    data.lengthInSamples = record.lengthInSamples;
    while (std::cmp_greater(
        data.lengthInSamples / data.samplesPerColumn + (data.lengthInSamples % data.samplesPerColumn != 0 ? 1 : 0),
        SpectrogramData::MAXIMUM_COLUMNS
    ))
    {
        data.samplesPerColumn *= 2;
    }
    const auto columns
        = data.lengthInSamples / data.samplesPerColumn + (data.lengthInSamples % data.samplesPerColumn != 0 ? 1 : 0);
    data.intensities.resize(static_cast<std::size_t>(columns) * SpectrogramData::FREQUENCY_ROWS, 73);
    return data;
}
}  // namespace

/// Checks that cached analysis is returned for unchanged files and dropped for changed ones.
class CacheTests final : public juce::UnitTest
{
public:
    CacheTests() : juce::UnitTest("Analysis cache", "AudioBatch") {}

    void runTest() override;

private:
    void runLimitTests();
    void runLoudnessHistoryTests();
    void runObsoletePreviewTests();
    void runPathSpellingTests();
    void runSharedContractTests();
    void runSpectrogramTests();
};

/// Runs the cache checks.
void CacheTests::runTest()
{
    const TemporaryDirectory directory;
    AnalysisCache cache(directory.getChildFile("analysis.db"));

    beginTest("The cache database opens in a custom location");
    expect(cache.open());
    expect(directory.getChildFile("analysis.db").existsAsFile());

    const auto file = directory.copyFixture("sine_stereo_44100_16.wav", "tone.wav");
    const auto analyzed = analyzeFile(file);
    expect(!analyzed.hasError(), analyzed.errorMessage);

    beginTest("Numeric Overview data round trips without an analysis row");
    {
        const auto tagFile = directory.copyFixture("sine_stereo_44100_16.wav", "tag_only.wav");
        const utils::FileIdentity identity(tagFile);
        serato::Overview overview;
        overview.slices.resize(2);
        overview.slices.front().fill(7);
        overview.slices.back().fill(19);
        const auto result = serato::TagReadResult::present(overview);
        expect(serato::storeCachedTag(cache, identity, result));
        const auto loaded = serato::getCachedTag(cache, identity);
        expect(loaded.has_value());
        const auto loadedOverview = loaded ? tagValue<serato::Overview>(*loaded) : std::nullopt;
        expect(loadedOverview && loadedOverview->slices == overview.slices);
        expect(!cache.getAnalysis(tagFile).has_value());
    }

    beginTest("A database written by an older version gets the missing columns");
    {
        const auto oldDatabaseFile = directory.getChildFile("old_analysis.db");
        sqlite3* oldDatabase = nullptr;
        expectEquals(sqlite3_open(oldDatabaseFile.getFullPathName().toRawUTF8(), &oldDatabase), SQLITE_OK);
        expectEquals(
            sqlite3_exec(
                oldDatabase,
                R"SQL(
                        CREATE TABLE file_analysis (
                            file_path TEXT PRIMARY KEY,
                            file_name TEXT NOT NULL,
                            format_name TEXT,
                            file_size INTEGER NOT NULL,
                            modified_time_ms INTEGER NOT NULL,
                            length_in_samples INTEGER NOT NULL,
                            duration_seconds REAL NOT NULL,
                            peak_left REAL NOT NULL,
                            peak_right REAL NOT NULL,
                            overall_peak REAL NOT NULL,
                            sample_rate INTEGER NOT NULL,
                            channels INTEGER NOT NULL,
                            bits_per_sample INTEGER NOT NULL,
                            status INTEGER NOT NULL,
                            error_message TEXT,
                            analysis_version INTEGER NOT NULL,
                            updated_at_ms INTEGER NOT NULL
                        );
                    )SQL",
                nullptr,
                nullptr,
                nullptr
            ),
            SQLITE_OK
        );
        sqlite3_close(oldDatabase);

        AnalysisCache migratedCache(oldDatabaseFile);
        expect(migratedCache.open());

        const auto migratedFile = directory.copyFixture("sine_stereo_44100_16.wav", "migrated.wav");
        expect(migratedCache.storeAnalysis(analyzeFile(migratedFile)));
        expect(migratedCache.storeCustomGain(migratedFile, Decibels {1.5f}));

        const auto cached = migratedCache.getAnalysis(migratedFile);
        expect(cached.has_value() && cached->customGain.has_value());
        expectEquals(cached.value_or(AudioAnalysisRecord {}).customGain.value_or(Decibels {}).value, 1.5f);

        const utils::FileIdentity identity(migratedFile);
        expect(serato::storeCachedTag(migratedCache, identity, {}));
        expect(serato::getCachedTag(migratedCache, identity).has_value());
    }

    beginTest("A transaction rolls back unless it is committed");
    {
        sqlite3* opened = nullptr;
        expectEquals(
            sqlite3_open(directory.getChildFile("transaction.db").getFullPathName().toRawUTF8(), &opened), SQLITE_OK
        );
        const sqlite::Database connection(opened);
        expect(sqlite::execute(*connection, "CREATE TABLE numbers (value INTEGER);"));

        const auto countRows = [&connection] {
            const auto statement = sqlite::prepare(*connection, "SELECT COUNT(*) FROM numbers;");
            return statement != nullptr && sqlite3_step(statement.get()) == SQLITE_ROW
                ? sqlite3_column_int(statement.get(), 0)
                : -1;
        };

        {
            const sqlite::Transaction transaction(*connection);
            expect(transaction.isActive());
            expect(sqlite::execute(*connection, "INSERT INTO numbers VALUES (1);"));
        }
        expectEquals(countRows(), 0);

        {
            sqlite::Transaction transaction(*connection);
            expect(sqlite::execute(*connection, "INSERT INTO numbers VALUES (2);"));
            expect(transaction.commit());
            expect(!transaction.isActive());
        }
        expectEquals(countRows(), 1);
    }

    beginTest("A database whose schema cannot be prepared is not left half open");
    {
        const auto notDatabase = directory.getChildFile("not_a_database.db");
        expect(notDatabase.replaceWithText("This text is not an SQLite database, so preparing the schema fails."));
        AnalysisCache brokenCache(notDatabase);

        expect(!brokenCache.open());
        // A connection left open by the first attempt would make the second one report success.
        expect(!brokenCache.open());
    }

    beginTest("A stored record is returned for the unchanged file");
    {
        expect(cache.storeAnalysis(analyzed));

        const auto cached = cache.getAnalysis(file).value_or(AudioAnalysisRecord {});
        expectEquals(cached.overallPeak, analyzed.overallPeak);
        expectEquals(cached.sampleRate, analyzed.sampleRate);
    }

    beginTest("A changed file is not served from the cache");
    {
        expect(fixtureFile("sine_stereo_48000_24.wav").copyFileTo(file));
        expect(!cache.getAnalysis(file).has_value());
    }

    beginTest("A custom gain is kept while the file is unchanged");
    {
        const auto gainFile = directory.copyFixture("sine_stereo_44100_16.wav", "gain.wav");
        expect(cache.storeAnalysis(analyzeFile(gainFile)));
        expect(cache.storeCustomGain(gainFile, Decibels {-3.5f}));

        // Analyzing the unchanged file again must not drop the gain.
        expect(cache.storeAnalysis(analyzeFile(gainFile)));

        const auto cached = cache.getAnalysis(gainFile);
        expect(cached.has_value() && cached->customGain.has_value());
        expectEquals(cached.value_or(AudioAnalysisRecord {}).customGain.value_or(Decibels {}).value, -3.5f);
    }

    beginTest("An explicit clear remains persisted after a stale analysis is stored");
    {
        const auto clearFile = directory.copyFixture("sine_mono_44100_16.wav", "cleared_gain.wav");
        auto stale = analyzeFile(clearFile);
        stale.customGain = Decibels {-3.0f};
        expect(cache.storeAnalysis(stale));
        expect(cache.storeCustomGain(stale.file, std::nullopt));
        expect(cache.storeAnalysis(stale));
        const auto cached = cache.getAnalysis(stale.file);
        expect(cached.has_value());
        expect(cached && !cached->customGain);
    }

    beginTest("A custom gain for a file without a cached row reports that nothing was stored");
    {
        const auto waitingFile = directory.copyFixture("sine_stereo_44100_16.wav", "waiting.wav");
        expect(!cache.storeCustomGain(waitingFile, Decibels {1.0f}));
    }

    beginTest("Custom gains of several files are stored together, skipping files without a cached row");
    {
        const auto first = directory.copyFixture("sine_stereo_44100_16.wav", "batch_first.wav");
        const auto second = directory.copyFixture("sine_stereo_44100_16.wav", "batch_second.wav");
        const auto uncached = directory.copyFixture("sine_stereo_44100_16.wav", "batch_uncached.wav");
        expect(cache.storeAnalysis(analyzeFile(first)));
        expect(cache.storeAnalysis(analyzeFile(second)));

        expectEquals(cache.storeCustomGains({}), 0);
        expectEquals(
            cache.storeCustomGains({
                {.file = first, .customGain = Decibels {1.5f}},
                {.file = uncached, .customGain = Decibels {2.0f}},
                {.file = second, .customGain = std::nullopt},
            }),
            2
        );

        const auto firstCached = cache.getAnalysis(first);
        expect(firstCached.has_value() && firstCached->customGain.has_value());
        expectEquals(firstCached.value_or(AudioAnalysisRecord {}).customGain.value_or(Decibels {}).value, 1.5f);
        const auto secondCached = cache.getAnalysis(second);
        expect(secondCached.has_value() && !secondCached->customGain);
    }

    beginTest("A custom gain is cleared when the file changes");
    {
        const auto gainFile = directory.getChildFile("gain.wav");
        expect(fixtureFile("sine_mono_44100_16.wav").copyFileTo(gainFile));
        expect(cache.storeAnalysis(analyzeFile(gainFile)));

        const auto cached = cache.getAnalysis(gainFile);
        expect(cached.has_value() && !cached->customGain);
    }

    beginTest("Pruning removes rows of deleted files only");
    {
        const auto keptFile = directory.copyFixture("sine_stereo_44100_16.wav", "kept.wav");
        const auto deletedFile = directory.copyFixture("sine_stereo_44100_16.wav", "deleted.wav");
        expect(cache.storeAnalysis(analyzeFile(keptFile)));
        expect(cache.storeAnalysis(analyzeFile(deletedFile)));
        expect(deletedFile.deleteFile());

        expectEquals(cache.pruneMissingFiles(), 1);
        expect(cache.getAnalysis(keptFile).has_value());
    }

    beginTest("Pruning keeps rows of files whose folder is missing, such as an unmounted drive");
    {
        const auto folder = directory.getChildFile("unmounted");
        expect(folder.createDirectory());
        const auto unmountedFile = folder.getChildFile("tone.wav");
        expect(fixtureFile("sine_stereo_44100_16.wav").copyFileTo(unmountedFile));
        expect(cache.storeAnalysis(analyzeFile(unmountedFile)));
        expect(cache.storeCustomGain(unmountedFile, Decibels {1.5f}));
        expect(folder.deleteRecursively());

        expectEquals(cache.pruneMissingFiles(), 0);
    }

    beginTest("Pruning keeps rows of files that cannot be checked or have a long path");
    {
        const TemporaryDirectory longDirectory;
        const auto longDatabase = longDirectory.getChildFile("long.db");
        AnalysisCache longCache(longDatabase);
        const auto shortFile = longDirectory.copyFixture("sine_mono_44100_16.wav", "short.wav");
        expect(longCache.storeAnalysis(analyzeFile(shortFile)));
        expect(longCache.storeCustomGain(shortFile, Decibels {-2.0f}));
        const auto moveRow = [&](const juce::File& source) {
            expect(executeSql(
                *this,
                longDatabase,
                utils::format("UPDATE file_analysis SET file_path = '{}';", source.getFullPathName()).toRawUTF8()
            ));
        };

        // The folder is within the 260 characters that Windows programs could use
        // before long paths, and the file is not.
        auto folder = longDirectory.getChildFile("music");
        constexpr auto folderLength = 235;
        while (folder.getFullPathName().length() < folderLength - 50) {
            folder = folder.getChildFile(juce::String::repeatedString("folder ", 5).trim());
        }
        folder = folder.getChildFile(
            juce::String::repeatedString("f", folderLength - folder.getFullPathName().length() - 1)
        );
        const auto longFile = folder.getChildFile(juce::String::repeatedString("n", 57) + ".wav");
        expectEquals(longFile.getFullPathName().length(), 297);
        expect(folder.createDirectory());
#if JUCE_WINDOWS
        const juce::String longPathPrefix {R"(\\?\)"};
#else
        const juce::String longPathPrefix;
#endif
        std::filesystem::copy_file(
            shortFile.getFullPathName().toStdString(), (longPathPrefix + longFile.getFullPathName()).toStdString()
        );
        moveRow(longFile);
        expectEquals(longCache.pruneMissingFiles(), 0);

        // The system refuses to resolve a link that leads to itself, which does not tell that a file was deleted.
        const auto loop = longDirectory.getChildFile("loop.wav");
        if (loop.createSymbolicLink(loop, true)) {
            moveRow(loop);
            expectEquals(longCache.pruneMissingFiles(), 0);
        }

        moveRow(folder.getChildFile("deleted.wav"));
        expectEquals(longCache.pruneMissingFiles(), 1);
    }

    beginTest("Waveform data round trips and survives same-source remeasurement");
    {
        const auto waveformFile = directory.copyFixture("sine_stereo_44100_16.wav", "waveform.wav");
        expect(cache.storeAnalysis(analyzeFile(waveformFile)));

        const auto waveform = waveformForRecord(analyzeFile(waveformFile));
        expect(cache.storeWaveformData(utils::FileIdentity(waveformFile), waveform));

        const auto loaded = cache.getWaveformData(waveformFile);
        expect(loaded.has_value() && *loaded == waveform);

        expect(cache.storeAnalysis(analyzeFile(waveformFile)));
        expect(cache.getWaveformData(waveformFile).has_value());
    }

    beginTest("Malformed waveform headers and geometry are rejected before allocation");
    {
        const auto valid = validWaveform();
        expect(isValidWaveformData(valid));
        juce::AudioFormatManager formats;
        juce::AudioThumbnailCache thumbnails(1);
        juce::AudioThumbnail thumbnail(16, formats, thumbnails);
        juce::MemoryInputStream roundTrip(valid, false);
        expect(thumbnail.loadFrom(roundTrip));
        for (std::size_t length = 0; length < valid.getSize(); ++length) {
            const juce::MemoryBlock truncated(valid.getData(), length);
            expect(!isValidWaveformData(truncated));
            juce::MemoryInputStream input(truncated, false);
            expect(!thumbnail.loadFrom(input));
        }
        for (const auto& [offset, value] :
             std::array<std::pair<juce::int64, int>, 7> {
                 {{4, 0}, {4, -1}, {24, 0x7fffffff}, {24, -1}, {28, 3}, {28, 0x7fffffff}, {32, 0}},
             })
        {
            auto corrupt = valid;
            juce::MemoryOutputStream output(corrupt, true);
            expect(output.setPosition(offset));
            output.writeInt(value);
            expect(!isValidWaveformData(corrupt));
            juce::MemoryInputStream input(corrupt, false);
            if (value != 3) {
                expect(!thumbnail.loadFrom(input));
            }
        }
        for (const auto& [offset, value] :
             std::array<std::pair<juce::int64, juce::int64>, 3> {{{8, 16}, {16, 33}, {16, -1}}})
        {
            auto corrupt = valid;
            juce::MemoryOutputStream output(corrupt, true);
            expect(output.setPosition(offset));
            output.writeInt64(value);
            expect(!isValidWaveformData(corrupt));
            juce::MemoryInputStream input(corrupt, false);
            expect(!thumbnail.loadFrom(input));
        }
        auto incomplete = valid;
        juce::MemoryOutputStream output(incomplete, true);
        expect(output.setPosition(16));
        output.writeInt64(0);
        expect(!isValidWaveformData(incomplete));
        auto trailingBytes = valid;
        trailingBytes.append("extra", 5);
        expect(!isValidWaveformData(trailingBytes));

        thumbnail.clear();
        juce::MemoryBlock empty;
        juce::MemoryOutputStream emptyOutput(empty, false);
        thumbnail.saveTo(emptyOutput);
        emptyOutput.flush();
        juce::MemoryInputStream emptyInput(empty, false);
        expect(thumbnail.loadFrom(emptyInput));
        expect(!isValidWaveformData(empty));
    }

    beginTest("Obsolete waveform publication cannot attach peaks to newer analysis");
    {
        const auto waveformFile = directory.copyFixture("sine_stereo_44100_16.wav", "late_waveform.wav");
        const utils::FileIdentity oldIdentity(waveformFile);
        expect(cache.storeAnalysis(analyzeFile(waveformFile)));
        const auto oldKey = waveformCacheKey(oldIdentity, 16);
        juce::AudioFormatManager formats;
        juce::AudioThumbnailCache thumbnails(2);
        juce::AudioThumbnail thumbnail(16, formats, thumbnails);
        const auto waveform = validWaveform();
        juce::MemoryInputStream peaks(waveform, false);
        expect(thumbnail.loadFrom(peaks));
        thumbnails.storeThumb(thumbnail, oldKey);
        expect(thumbnails.loadThumb(thumbnail, oldKey));
        expect(fixtureFile("sine_stereo_48000_24.wav").copyFileTo(waveformFile));
        expect(waveformFile.setLastModificationTime(juce::Time(oldIdentity.modifiedTimeMs + 10'000)));
        const utils::FileIdentity newIdentity(waveformFile);
        expect(oldKey != waveformCacheKey(newIdentity, 16));
        expect(!thumbnails.loadThumb(thumbnail, waveformCacheKey(newIdentity, 16)));
        expect(oldKey != waveformCacheKey(oldIdentity, 32));
        auto replacedIdentity = oldIdentity;
        replacedIdentity.platformId = std::pair<std::uint64_t, std::uint64_t> {1, 2};
        const auto replacedKey = waveformCacheKey(replacedIdentity, 16);
        ++replacedIdentity.platformId->second;
        expect(replacedKey != waveformCacheKey(replacedIdentity, 16));
        const auto preciseKey = waveformCacheKey(replacedIdentity, 16);
        ++replacedIdentity.preciseTimes.first;
        expect(preciseKey != waveformCacheKey(replacedIdentity, 16));
        expect(cache.storeAnalysis(analyzeFile(waveformFile)));
        expect(!cache.storeWaveformData(oldIdentity, validWaveform()));
        expect(!cache.getWaveformData(waveformFile));
        expect(cache.storeWaveformData(newIdentity, waveformForRecord(analyzeFile(waveformFile))));
        expect(cache.getWaveformData(waveformFile).has_value());
        expect(executeSql(
            *this, directory.getChildFile("analysis.db"), "UPDATE file_analysis SET waveform_data = X'6a61746d';"
        ));
        expect(!cache.getWaveformData(waveformFile));
    }

    beginTest("A cached record is dropped when only the modification time of the file changes");
    {
        const auto touchedFile = directory.copyFixture("sine_stereo_44100_16.wav", "touched.wav");
        const auto record = analyzeFile(touchedFile);
        expect(cache.storeAnalysis(record));
        expect(cache.storeCustomGain(touchedFile, Decibels {1.0f}));
        expect(cache.getAnalysis(touchedFile).has_value());

        const auto sizeBefore = touchedFile.getSize();
        expect(touchedFile.setLastModificationTime(juce::Time(record.modifiedTimeMs + 10'000)));
        expectEquals(touchedFile.getSize(), sizeBefore);
        expect(!cache.getAnalysis(touchedFile).has_value());
        expect(!cache.getCustomGain(touchedFile, record.fileSize, record.modifiedTimeMs + 10'000).has_value());

        // Restoring the original time makes the stored row match the file again.
        expect(touchedFile.setLastModificationTime(juce::Time(record.modifiedTimeMs)));
        const auto restored = cache.getAnalysis(touchedFile);
        expect(restored.has_value());
        expect(restored.has_value() && restored->customGain.has_value());
    }

    beginTest("A removed record is no longer returned");
    {
        const auto refreshed = analyzeFile(file);
        expect(cache.storeAnalysis(refreshed));
        expect(cache.removeAnalysis(file));
        expect(!cache.getAnalysis(file).has_value());
    }

    runSharedContractTests();
    runLoudnessHistoryTests();
    runPathSpellingTests();
    runSpectrogramTests();
    runLimitTests();
    runObsoletePreviewTests();
}

/// Exercises cross-producer reporting, explicit edits, conditional removal and native operation fallback.
void CacheTests::runSharedContractTests()
{
    const TemporaryDirectory directory;
    const auto databaseFile = directory.getChildFile("shared.db");
    const auto file = directory.copyFixture("sine_stereo_44100_16.wav");
    AnalysisCache cache(databaseFile);
    AnalysisCache second(databaseFile);
    auto record = analyzeFile(file);
    record.measurementProducer = MeasurementProducer::rust;

    beginTest("Foreign measurements are reporting hits without a native waveform or CLI label changes");
    expect(cache.storeAnalysis(record));
    auto hit = second.getAnalysis(file);
    expect(hit && hit->fromCache && hit->measurementProducer == MeasurementProducer::rust);
    expect(!second.getWaveformData(file));
    if (hit) {
        expectEquals(formatStatus(*hit), juce::String("Cached"));
        expectEquals(formatGuiStatus(*hit), juce::String("Cached (Rust)"));
    }

    beginTest("Failures are producer scoped and cannot replace same-source successful measurements");
    auto failed = record;
    failed.status = AudioAnalysisStatus::failed;
    failed.error = AnalysisError::unsupported;
    failed.errorMessage = "Unsupported by this decoder";
    failed.measurementProducer = MeasurementProducer::cpp;
    expect(second.storeAnalysis(failed));
    hit = cache.getAnalysis(file);
    expect(hit && !hit->hasError() && hit->measurementProducer == MeasurementProducer::rust);
    const auto broken = directory.copyFixture("broken.wav");
    failed = analyzeFile(broken);
    failed.measurementProducer = MeasurementProducer::rust;
    expect(second.storeAnalysis(failed));
    expect(!cache.getAnalysis(broken));
    failed.measurementProducer = MeasurementProducer::cpp;
    expect(second.storeAnalysis(failed));
    expect(cache.getAnalysis(broken).has_value());

    beginTest("Unknown producers, coercible scalars and invalid geometry are cache misses");
    for (const auto* mutation :
         {
             "analysis_producer = 'other'",
             "analysis_version = 99",
             "status = 0",
             "sample_rate = 0",
             "sample_rate = 44100.5",
             "channels = 0",
             "overall_peak = '0.5x'",
             "format_name = zeroblob(1)",
             "error_message = zeroblob(1)",
             "file_name = printf('%.*c', 4097, 'a')",
             "error_message = printf('%.*c', 65537, 'a')",
             "true_peak_left = -1",
             "integrated_lufs = 1001",
             "custom_gain_db = 1e999",
             "has_custom_gain = 2",
             "duration_seconds = -1",
             "dc_offsets = NULL",
             "dc_offsets = zeroblob(513)",
             "clip_counts = 'not a blob'",
             "clip_counts = x'ffffffffffffffff'",
             "plr_db = 'invalid'",
             "stereo_correlation = -2",
         })
    {
        expect(cache.storeAnalysis(record));
        const auto sql = utils::format(
            "UPDATE file_analysis SET {} WHERE file_path = {};", mutation, record.fullPath.quoted('\'')
        );
        expect(executeSql(*this, databaseFile, sql.toRawUTF8()));
        expect(!second.getAnalysis(file), mutation);
        expect(executeSql(*this, databaseFile, "UPDATE file_analysis SET custom_gain_db = 0, has_custom_gain = 0;"));
    }
    expect(cache.storeAnalysis(record));

    beginTest("Native and foreign remeasurement preserve both compatible preview formats");
    const auto waveform = waveformForRecord(record);
    expect(cache.storeWaveformData(utils::FileIdentity(file), waveform));
    expect(executeSql(*this, databaseFile, R"SQL(
            INSERT INTO rust_waveform_cache
            SELECT file_path, file_size, modified_time_ms, sample_rate, channels, duration_seconds, 1, X'00'
            FROM file_analysis WHERE analysis_producer = 'rust';
        )SQL"));
    expect(second.storeAnalysis(record));
    expect(cache.getWaveformData(file) == std::optional {waveform});
    expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM rust_waveform_cache;", 1);
    auto native = record;
    native.measurementProducer = MeasurementProducer::cpp;
    expect(second.storeAnalysis(native));
    hit = cache.getAnalysis(file);
    expect(hit && hit->measurementProducer == MeasurementProducer::cpp);
    expect(cache.getWaveformData(file).has_value());

    beginTest("Stream geometry changes invalidate native and Rust previews transactionally");
    auto differentGeometry = record;
    differentGeometry.channels = 1;
    auto monoOverloads = std::make_shared<OverloadHistory>(*record.overloads);
    monoOverloads->channelCount = 1;
    monoOverloads->flags.resize(record.overloads->bucketCount());
    differentGeometry.overloads = std::move(monoOverloads);
    expect(second.storeAnalysis(differentGeometry));
    expect(!cache.getWaveformData(file));
    expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM rust_waveform_cache;", 0);
    expect(cache.storeAnalysis(record));

    beginTest("Ignored failures keep successful previews, obsolete successes allow native negative refill");
    expect(cache.storeWaveformData(utils::FileIdentity(file), waveform));
    failed = record;
    failed.status = AudioAnalysisStatus::failed;
    failed.error = AnalysisError::unsupported;
    failed.measurementProducer = MeasurementProducer::cpp;
    failed.sampleRate = 0;
    failed.channels = 0;
    failed.lengthInSamples = 0;
    failed.durationSeconds = 0.0;
    expect(second.storeAnalysis(failed));
    expect(cache.getWaveformData(file).has_value());
    hit = cache.getAnalysis(file);
    expect(hit && !hit->hasError());
    for (const auto* mutation : {"analysis_version = 0", "analysis_producer = 'unknown'"}) {
        expect(cache.storeAnalysis(record));
        expect(executeSql(*this, databaseFile, utils::format("UPDATE file_analysis SET {};", mutation).toRawUTF8()));
        expect(second.storeAnalysis(failed));
        hit = cache.getAnalysis(file);
        expect(hit && hit->hasError());
    }
    expect(cache.storeAnalysis(record));

    beginTest("Cross-connection explicit unity gains remain distinct from clears");
    expect(second.storeCustomGain(file, Decibels {0.0f}));
    expect(cache.storeAnalysis(record));
    hit = second.getAnalysis(file);
    expect(hit && hit->customGain && juce::approximatelyEqual(hit->customGain->value, 0.0f));

    beginTest("Cross-connection explicit clears survive stale measurement writes");
    expect(cache.storeCustomGain(file, Decibels {-4.0f}));
    auto stale = record;
    stale.customGain = Decibels {-4.0f};
    expect(second.storeCustomGain(file, std::nullopt));
    expect(cache.storeAnalysis(stale));
    hit = second.getAnalysis(file);
    expect(hit && !hit->customGain);

    beginTest("Captured old-source gains and removals cannot modify a replacement");
    const CustomGainUpdate oldEdit {
        .file = file,
        .customGain = Decibels {7.0f},
        .fileSize = record.fileSize,
        .modifiedTimeMs = record.modifiedTimeMs,
    };
    expect(fixtureFile("sine_stereo_48000_24.wav").copyFileTo(file));
    const auto replacement = analyzeFile(file);
    expect(second.storeAnalysis(replacement));
    expectEquals(cache.storeCustomGains({oldEdit}), 0);
    expect(cache.removeAnalysis(record));
    expect(!cache.storeAnalysis(record));
    hit = second.getAnalysis(file);
    expect(hit && !hit->customGain && hit->sampleRate == 48'000);

    beginTest("Legacy version twelve measurements miss so required source statistics can refill");
    expect(
        executeSql(*this, databaseFile, "UPDATE file_analysis SET analysis_version = 12, analysis_producer = 'cpp';")
    );
    {
        AnalysisCache migrated(databaseFile);
        expect(!migrated.getAnalysis(file));
    }
    expect(
        executeSql(*this, databaseFile, "UPDATE file_analysis SET analysis_version = 12, analysis_producer = 'rust';")
    );
    {
        AnalysisCache migrated(databaseFile);
        expect(!migrated.getAnalysis(file));
    }

    beginTest("A producer-free legacy database refills measurements while preserving gains");
    const auto legacyDatabase = directory.getChildFile("legacy.db");
    {
        AnalysisCache legacy(legacyDatabase);
        expect(legacy.storeAnalysis(replacement));
        expect(legacy.storeCustomGain(file, Decibels {-1.0f}));
    }
    expect(executeSql(
        *this,
        legacyDatabase,
        "UPDATE file_analysis SET analysis_version = 12; ALTER TABLE file_analysis DROP COLUMN analysis_producer;"
    ));
    {
        AnalysisCache migrated(legacyDatabase);
        const auto adopted = migrated.getAnalysis(file);
        expect(!adopted);
        expect(migrated.getCustomGain(file, replacement.fileSize, replacement.modifiedTimeMs).has_value());
        expect(migrated.storeAnalysis(replacement));
        expect(migrated.getAnalysis(file).has_value());
    }

    beginTest("Simultaneous startup serializes additive migration and remains retryable");
    const auto concurrentDatabase = directory.getChildFile("simultaneous.db");
    std::mutex startupMutex;
    std::condition_variable startupCondition;
    int ready = 0;
    std::atomic<int> opened {0};
    const auto openConcurrent = [&] {
        AnalysisCache concurrent(concurrentDatabase);
        {
            std::unique_lock lock(startupMutex);
            ++ready;
            startupCondition.notify_all();
            startupCondition.wait(lock, [&ready] { return ready == 2; });
        }
        if (concurrent.open() || concurrent.open()) {
            ++opened;
        }
    };
    {
        const std::jthread first(openConcurrent);
        const std::jthread other(openConcurrent);
    }
    expectEquals(opened.load(), 2);
    expectSqlScalar(
        *this,
        concurrentDatabase,
        "SELECT COUNT(*) FROM pragma_table_info('file_analysis') WHERE name = 'analysis_producer';",
        1
    );

    beginTest("Foreign false-silence measurements are remeasured before normalization refusal");
    const auto aiff = directory.copyFixture("sine_stereo_44100_16.aif", "native_fallback.aif");
    auto foreign = analyzeFile(aiff);
    foreign.measurementProducer = MeasurementProducer::rust;
    foreign.customGain = Decibels {2.0f};
    AudioNormalizationOptions options;
    options.targetPeakDbfs = juce::Decibels::gainToDecibels(static_cast<double>(std::abs(foreign.overallPeak)));
    foreign.overallPeak = 0.0f;
    const auto result = normalizeFile(foreign, options);
    bool succeeded = false;
    std::visit(
        Overloaded {
            [&](const OperationSucceeded& success) {
                succeeded = true;
                expect(success.output.measurementProducer == MeasurementProducer::cpp);
                expect(!success.output.fromCache);
                expect(sameCustomGain(success.output.customGain, foreign.customGain));
            },
            [&](const auto&) {},
        },
        result.outcome
    );
    expect(succeeded);
}

/// Checks that opening the database drops the previews that a fixed decoder would build differently,
/// while the measurements are only refilled and the gains stay.
void CacheTests::runObsoletePreviewTests()
{
    const TemporaryDirectory directory;
    const auto databaseFile = directory.getChildFile("obsolete.db");
    const auto file = directory.copyFixture("sine_stereo_44100_16.wav");
    const auto record = analyzeFile(file);
    const utils::FileIdentity identity(file);
    const auto artifact = spectrogramForRecord(record);
    AnalysisCache cache(databaseFile);
    expect(cache.storeAnalysis(record));
    expect(cache.storeCustomGain(file, Decibels {-2.5f}));
    expect(cache.storeSpectrogramData(identity, artifact));

    beginTest("Obsolete Rust AAC previews refill without losing gains or tags");
    expect(executeSql(*this, databaseFile, R"SQL(
        UPDATE file_analysis SET analysis_version = 15, format_name = 'M4A file', bits_per_sample = 16;
        UPDATE spectrogram_cache SET producer = 'rust';
        INSERT INTO rust_waveform_cache
            SELECT file_path, file_size, modified_time_ms, sample_rate, channels, duration_seconds, 1, x'010203'
            FROM file_analysis;
    )SQL"));
    {
        AnalysisCache reopened(databaseFile);
        expect(reopened.open());
        expect(!reopened.getAnalysis(file));
        expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM rust_waveform_cache;", 0);
        expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM spectrogram_cache;", 0);
        expect(reopened.storeAnalysis(record));
        const auto refilled = reopened.getAnalysis(file);
        expect(refilled && refilled->customGain && juce::approximatelyEqual(refilled->customGain->value, -2.5f));
        expect(reopened.storeSpectrogramData(identity, artifact));
    }

    beginTest("Obsolete C++ previews refill for FLAC files only and keep their gains");
    for (const auto& [formatName, expectedPreviews] : {std::pair {"WAV file", 1}, std::pair {"FLAC file", 0}}) {
        const auto sql = juce::String(
                             "UPDATE spectrogram_cache SET producer = 'cpp';"
                             "UPDATE file_analysis SET analysis_version = 16, waveform_data = x'010203', format_name = "
                         )
            + juce::String(formatName).quoted('\'') + ";";
        expect(executeSql(*this, databaseFile, sql.toRawUTF8()));
        AnalysisCache reopened(databaseFile);
        expect(reopened.open());
        expect(!reopened.getAnalysis(file));
        expectSqlScalar(*this, databaseFile, "SELECT COUNT(waveform_data) FROM file_analysis;", expectedPreviews);
        expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM spectrogram_cache;", expectedPreviews);
        expect(reopened.storeAnalysis(record));
        const auto refilled = reopened.getAnalysis(file);
        expect(refilled && refilled->customGain && juce::approximatelyEqual(refilled->customGain->value, -2.5f));
        expect(reopened.storeSpectrogramData(identity, artifact));
    }
}

/// Checks the one cache key of every spelling of a name that the file system takes for the same,
/// and the merge of rows that were stored before under another one.
void CacheTests::runPathSpellingTests()
{
    const auto composed = juce::String::fromUTF8("/music/Caf\xc3\xa9.wav");
    const auto decomposed = juce::String::fromUTF8("/music/Cafe\xcc\x81.wav");

    beginTest("Composed and decomposed names have one cache key on macOS");
    expectEquals(cachePathKey(composed), composed);
#if JUCE_MAC
    expectEquals(cachePathKey(decomposed), composed);
#else
    expectEquals(cachePathKey(decomposed), decomposed);
#endif

    const TemporaryDirectory directory;
    const auto databaseFile = directory.getChildFile("spelling.db");
    AnalysisCache cache(databaseFile);
    expect(cache.storeAnalysis(analyzeFile(directory.copyFixture("sine_mono_44100_16.wav"))));
    expect(executeSql(*this, databaseFile, "CREATE TABLE template AS SELECT * FROM file_analysis;"));

    // Composes the one letter that the names have, because JUCE maps all of them only on macOS.
    const auto compose = [](const juce::String& path) {
        return path.replace(juce::String::fromUTF8("e\xcc\x81"), juce::String::fromUTF8("\xc3\xa9"));
    };
    const auto addRow = [&](const juce::String& path, const SpellingRow& row) {
        expect(executeSql(
            *this,
            databaseFile,
            utils::format(
                "UPDATE template SET file_path = '{0}', modified_time_ms = {1}, updated_at_ms = {2},"
                " custom_gain_db = {3}, has_custom_gain = {4};"
                "INSERT INTO file_analysis SELECT * FROM template;"
                "INSERT INTO rust_waveform_cache VALUES ('{0}', 1, {1}, 1, 1, 1, 1, x'00');",
                path,
                row.modifiedTimeMs,
                row.updatedAtMs,
                row.customGain.value_or(0),
                row.customGain ? 1 : 0
            )
                .toRawUTF8()
        ));
    };
    // Merges the rows of both spellings and requires that the composed one is left with the given version and gain.
    const auto expectMerged = [&](const std::optional<SpellingRow>& decomposedRow,
                                  const std::optional<SpellingRow>& composedRow,
                                  const SpellingRow& expected) {
        expect(executeSql(*this, databaseFile, "DELETE FROM file_analysis; DELETE FROM rust_waveform_cache;"));
        if (decomposedRow) {
            addRow(decomposed, *decomposedRow);
        }
        if (composedRow) {
            addRow(composed, *composedRow);
        }
        cache.withDatabase([&](sqlite3& database, sqlite::StatementCache&) {
            expect(mergePathSpellings(database, compose));
            expect(mergePathSpellings(database, compose), "nothing is left to merge");
        });
        expectSqlScalar(*this, databaseFile, "SELECT count(*) FROM file_analysis;", 1);
        expectSqlScalar(*this, databaseFile, "SELECT count(*) FROM rust_waveform_cache;", 1);
        expectSqlScalar(
            *this,
            databaseFile,
            utils::format(
                "SELECT count(*) FROM file_analysis JOIN rust_waveform_cache USING (file_path)"
                " WHERE file_path = '{}' AND file_analysis.modified_time_ms = {}"
                " AND has_custom_gain = {} AND custom_gain_db = {};",
                composed,
                expected.modifiedTimeMs,
                expected.customGain ? 1 : 0,
                expected.customGain.value_or(0)
            )
                .toRawUTF8(),
            1
        );
    };

    beginTest("A single row moves to the composed name with its gain");
    expectMerged(
        SpellingRow {.modifiedTimeMs = 1, .updatedAtMs = 1, .customGain = -2},
        std::nullopt,
        {.modifiedTimeMs = 1, .updatedAtMs = 1, .customGain = -2}
    );

    beginTest("A gain of either row survives when both describe the same version");
    expectMerged(
        SpellingRow {.modifiedTimeMs = 1, .updatedAtMs = 1, .customGain = -2},
        SpellingRow {.modifiedTimeMs = 1, .updatedAtMs = 5, .customGain = std::nullopt},
        {.modifiedTimeMs = 1, .updatedAtMs = 5, .customGain = -2}
    );
    expectMerged(
        SpellingRow {.modifiedTimeMs = 1, .updatedAtMs = 9, .customGain = std::nullopt},
        SpellingRow {.modifiedTimeMs = 1, .updatedAtMs = 5, .customGain = 4},
        {.modifiedTimeMs = 1, .updatedAtMs = 9, .customGain = 4}
    );
    expectMerged(
        SpellingRow {.modifiedTimeMs = 1, .updatedAtMs = 9, .customGain = -2},
        SpellingRow {.modifiedTimeMs = 1, .updatedAtMs = 5, .customGain = 4},
        {.modifiedTimeMs = 1, .updatedAtMs = 9, .customGain = -2}
    );

    beginTest("The newer row wins as it is when the versions differ");
    expectMerged(
        SpellingRow {.modifiedTimeMs = 1, .updatedAtMs = 1, .customGain = -2},
        SpellingRow {.modifiedTimeMs = 2, .updatedAtMs = 5, .customGain = std::nullopt},
        {.modifiedTimeMs = 2, .updatedAtMs = 5, .customGain = std::nullopt}
    );
    expectMerged(
        SpellingRow {.modifiedTimeMs = 1, .updatedAtMs = 9, .customGain = -2},
        SpellingRow {.modifiedTimeMs = 2, .updatedAtMs = 5, .customGain = std::nullopt},
        {.modifiedTimeMs = 1, .updatedAtMs = 9, .customGain = -2}
    );
}

/// Exercises persistent history, automatic legacy regeneration, and corrupt payload recovery without GUI work.
void CacheTests::runLoudnessHistoryTests()
{
    const TemporaryDirectory directory;
    const auto databaseFile = directory.getChildFile("loudness.db");
    const auto file = directory.copyFixture("sine_stereo_44100_16.wav");
    const auto record = analyzeFile(file);

    beginTest("Loudness history decoding respects an empty or bounded byte span");
    expect(!deserializeLoudnessHistory({}, record));
    const auto encoded = serializeLoudnessHistory(record);
    const auto bytes = std::span(static_cast<const std::byte*>(encoded.getData()), encoded.getSize());
    expect(!bytes.empty());
    if (!bytes.empty()) {
        // Prefix and suffix bytes must not be included when decoding a bounded view of a larger allocation.
        std::vector<std::byte> framed {std::byte {0x7f}};
        framed.insert(framed.end(), bytes.begin(), bytes.end());
        framed.push_back(std::byte {0x7f});
        const auto payload = std::span<const std::byte>(framed).subspan(1, bytes.size());
        const auto decoded = deserializeLoudnessHistory(payload, record);
        expect(decoded != nullptr);
        if (decoded && record.shortTermLoudness) {
            expect(decoded->values == record.shortTermLoudness->values);
        }
        expect(!deserializeLoudnessHistory(payload.first(payload.size() - 1), record));
        expect(!deserializeLoudnessHistory(std::span<const std::byte>(framed).subspan(1), record));
    }
    {
        AnalysisCache writer(databaseFile);
        expect(writer.storeAnalysis(record));
        expect(writer.storeCustomGain(file, Decibels {-2.5f}));
    }
    AnalysisCache cache(databaseFile);
    AudioAnalysisRecord cached;
    // Loads the cached record of a file into `cached`, or a default record when there is none.
    const auto loadCached = [&cache, &cached](const juce::File& source) {
        const auto loaded = cache.getAnalysis(source);
        cached = loaded.value_or(AudioAnalysisRecord {});
        return loaded.has_value();
    };
    beginTest("Short-term loudness survives reopening the database with identical timing and readings");
    expect(loadCached(file));
    expect(cached.shortTermLoudness != nullptr);
    if (cached.shortTermLoudness && record.shortTermLoudness) {
        expect(cached.shortTermLoudness->values == record.shortTermLoudness->values);
        expectEquals(cached.shortTermLoudness->samplesPerPoint, record.shortTermLoudness->samplesPerPoint);
        expectWithinAbsoluteError(cached.shortTermLoudness->timeAt(9), 1.0, 0.000001);
    }

    beginTest("A cached loudness graph is delivered without starting an analysis job");
    std::atomic<int> started {0};
    AnalysisCoordinator coordinator(cache, 1);
    coordinator.setStartingCallback([&started](const juce::File&, int) { ++started; });
    AudioAnalysisOptions options;
    options.inputPaths.add(file);
    const auto cachedResults = coordinator.analyzeBlocking(options);
    expectEquals(started.load(), 0);
    expectEquals(static_cast<int>(cachedResults.size()), 1);
    expect(
        !cachedResults.empty() && cachedResults.front().fromCache && cachedResults.front().shortTermLoudness != nullptr
    );

    beginTest("Version-eight scalar analysis regenerates history once and preserves custom gain");
    expect(
        executeSql(*this, databaseFile, "UPDATE file_analysis SET analysis_version = 8, short_term_loudness = NULL;")
    );
    expect(!loadCached(file));
    const auto regenerated = coordinator.analyzeBlocking(options);
    expectEquals(started.load(), 1);
    expectEquals(static_cast<int>(regenerated.size()), 1);
    expect(!regenerated.empty() && regenerated.front().shortTermLoudness && !regenerated.front().fromCache);
    expect(loadCached(file));
    expect(cached.customGain.has_value());
    expectEquals(cached.customGain.value_or(Decibels {}).value, -2.5f);

    beginTest("Invalid headers, counts, timestamps and readings become cache misses");
    for (const auto* mutation :
         {
             "short_term_loudness = NULL",
             "short_term_loudness = X'4C554653'",
             "short_term_loudness = zeroblob(72)",
             "short_term_loudness = CAST(short_term_loudness AS TEXT)",
             "short_term_loudness = substr(short_term_loudness, 1, length(short_term_loudness) - 1)",
             "short_term_loudness = CAST(short_term_loudness || X'00' AS BLOB)",
             "short_term_loudness = CAST(substr(short_term_loudness,1,4) || X'02000000' || "
             "substr(short_term_loudness,9) AS BLOB)",
             "short_term_loudness = CAST(substr(short_term_loudness,1,8) || zeroblob(8) || "
             "substr(short_term_loudness,17) AS BLOB)",
             "short_term_loudness = CAST(substr(short_term_loudness,1,28) || X'FFFFFFFF' || "
             "substr(short_term_loudness,33) AS BLOB)",
             "short_term_loudness = CAST(substr(short_term_loudness,1,28) || X'FFFFFF7F' || "
             "substr(short_term_loudness,33) AS BLOB)",
             "short_term_loudness = CAST(substr(short_term_loudness,1,32) || X'0000C07F' || "
             "substr(short_term_loudness,37) AS BLOB)",
             "short_term_loudness = CAST(substr(short_term_loudness,1,32) || X'0000807F' || "
             "substr(short_term_loudness,37) AS BLOB)",
             "short_term_loudness = CAST(substr(short_term_loudness,1,32) || X'0000FAC4' || "
             "substr(short_term_loudness,37) AS BLOB)",
             "short_term_loudness = CAST(substr(short_term_loudness,1,32) || X'FFFF7F7F' || "
             "substr(short_term_loudness,37) AS BLOB)",
             "length_in_samples = length_in_samples + 1",
             "duration_seconds = duration_seconds + 1",
             // Status values outside AudioAnalysisStatus.
             "status = 4",
             "status = -1",
         })
    {
        expect(cache.storeAnalysis(record));
        const auto sql = utils::format("UPDATE file_analysis SET {};", mutation);
        expect(executeSql(*this, databaseFile, sql.toRawUTF8()));
        expect(!loadCached(file), mutation);
    }

    beginTest("Fractional history rates cannot round into valid stream geometry");
    auto fractional = record;
    auto fractionalHistory = std::make_shared<ShortTermLoudnessHistory>(*record.shortTermLoudness);
    fractionalHistory->sampleRate += 0.25;
    fractional.shortTermLoudness = std::move(fractionalHistory);
    expect(!cache.storeAnalysis(fractional));

    beginTest("Silent history round trips and failed analysis needs no history");
    const auto silent = directory.copyFixture("silence_stereo_44100_16.wav");
    expect(cache.storeAnalysis(analyzeFile(silent)));
    expect(loadCached(silent));
    expect(cached.shortTermLoudness != nullptr);
    if (cached.shortTermLoudness && !cached.shortTermLoudness->values.empty()) {
        expectEquals(
            cached.shortTermLoudness->values.front(),
            static_cast<float>(AudioAnalysisRecord::NEGATIVE_INFINITY_LOUDNESS)
        );
    }
    const auto broken = directory.copyFixture("broken.wav");
    expect(cache.storeAnalysis(analyzeFile(broken)));
    expect(loadCached(broken));
    expect(cached.hasError() && !cached.shortTermLoudness);
    expect(cached.error == AnalysisError::unsupported);

    beginTest("A successful zero-length analysis round trips with empty DC offsets stored as a blob");
    {
        const auto empty = directory.getChildFile("empty.wav");
        {
            juce::WavAudioFormat wavFormat;
            std::unique_ptr<juce::OutputStream> stream = empty.createOutputStream();
            expect(stream != nullptr);
            const auto writer = wavFormat.createWriterFor(
                stream, juce::AudioFormatWriterOptions().withSampleRate(44'100).withNumChannels(2).withBitsPerSample(16)
            );
            expect(writer != nullptr);
        }
        const auto emptyRecord = analyzeFile(empty);
        expect(!emptyRecord.hasError(), emptyRecord.errorMessage);
        expectEquals(emptyRecord.lengthInSamples, juce::int64 {0});
        expect(cache.storeAnalysis(emptyRecord));
        expect(loadCached(empty));
        expect(!cached.hasError());
        expect(cached.signalMetrics.dcOffsets.empty());

        // Rust reads only an empty blob for zero-length DC offsets, so NULL would make the shared row a miss there.
        const auto sql = utils::format(
            "SELECT count(*) FROM file_analysis WHERE file_path = {} "
            "AND typeof(dc_offsets) = 'blob' AND length(dc_offsets) = 0;",
            empty.getFullPathName().quoted('\'')
        );
        expectSqlScalar(*this, databaseFile, sql.toRawUTF8(), 1);
    }

    beginTest("A failure that may not repeat on the same bytes leaves the cache as it was");
    const auto cancelledFile = directory.copyFixture("sine_stereo_44100_16.wav", "cancelled.wav");
    const auto cancelled = analyzeFile(cancelledFile, [] { return true; });
    expect(cancelled.error == AnalysisError::cancelled);
    expect(cache.storeAnalysis(cancelled));
    expect(!loadCached(cancelledFile));
    expect(cache.storeAnalysis(analyzeFile(cancelledFile)));
    expect(cache.storeAnalysis(cancelled));
    expect(loadCached(cancelledFile));
    expect(!cached.hasError());
}

/// Exercises optional artifacts independently of measurements, gains, producers and future format revisions.
void CacheTests::runSpectrogramTests()
{
    const TemporaryDirectory directory;
    const auto databaseFile = directory.getChildFile("spectrogram.db");
    const auto file = directory.copyFixture("sine_stereo_44100_16.wav");
    auto record = analyzeFile(file);
    record.measurementProducer = MeasurementProducer::rust;
    const utils::FileIdentity identity(file);
    const auto artifact = spectrogramForRecord(record);
    AnalysisCache cache(databaseFile);

    beginTest("Spectrograms require matching successful measurements, not just a valid artifact");
    expect(isValidSpectrogramData(artifact));
    expect(!cache.storeSpectrogramData(identity, artifact));
    expect(cache.storeAnalysis(record));
    auto mismatched = artifact;
    mismatched.channelCount = 1;
    expect(!cache.storeSpectrogramData(identity, mismatched));
    expect(!cache.getSpectrogramData(file));
    auto invalid = artifact;
    invalid.intensities.pop_back();
    expect(!cache.storeSpectrogramData(identity, invalid));

    beginTest("Spectrograms round trip across connections without changing gains or measurement provenance");
    expect(cache.storeCustomGain(file, Decibels {-2.5f}));
    expect(executeSql(*this, databaseFile, "UPDATE file_analysis SET updated_at_ms = 123;"));
    expect(cache.storeSpectrogramData(identity, artifact));
    AnalysisCache second(databaseFile);
    const auto loaded = second.getSpectrogramData(file);
    expect(loaded && loaded->intensities == artifact.intensities);
    expect(loaded && spectrogramMatches(*loaded, record));
    auto measured = second.getAnalysis(file);
    expect(measured && measured->measurementProducer == MeasurementProducer::rust);
    expect(measured && measured->customGain && juce::approximatelyEqual(measured->customGain->value, -2.5f));
    expect(measured && measured->overloads && measured->overloads->flags == record.overloads->flags);
    expect(
        measured && measured->shortTermLoudness
        && measured->shortTermLoudness->values == record.shortTermLoudness->values
    );
    expectSqlScalar(*this, databaseFile, "SELECT updated_at_ms FROM file_analysis;", 123);
    expectSqlScalar(*this, databaseFile, "SELECT analysis_version FROM file_analysis;", 17);

    beginTest("An identical Rust-produced spectrogram is adopted without native producer provenance");
    expect(executeSql(*this, databaseFile, "UPDATE spectrogram_cache SET producer = 'rust';"));
    const auto adopted = second.getSpectrogramData(file);
    expect(adopted && adopted->intensities == artifact.intensities);
    expect(adopted && spectrogramMatches(*adopted, record));

    beginTest("Future revisions coexist and compatible native refills preserve every revision and explicit clears");
    expect(executeSql(*this, databaseFile, R"SQL(
        INSERT INTO spectrogram_cache
        SELECT file_path, algorithm_version + 1, serialization_version + 1, file_size, modified_time_ms,
            sample_rate, num_channels, length_in_samples, producer, spectrogram_data FROM spectrogram_cache;
    )SQL"));
    expect(second.storeSpectrogramData(identity, artifact));
    expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM spectrogram_cache;", 2);
    expect(second.storeCustomGain(file, std::nullopt));
    record.measurementProducer = MeasurementProducer::cpp;
    record.customGain = Decibels {9.0f};
    expect(cache.storeAnalysis(record));
    expect(second.getSpectrogramData(file) != nullptr);
    expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM spectrogram_cache;", 2);
    measured = second.getAnalysis(file);
    expect(measured && !measured->customGain && measured->measurementProducer == MeasurementProducer::cpp);

    beginTest("Corrupt and oversized spectrogram payloads miss without invalidating measurements");
    for (const auto* mutation :
         {
             "spectrogram_data = X'00'",
             "spectrogram_data = zeroblob(2113537)",
             "spectrogram_data = CAST(spectrogram_data AS TEXT)",
             "spectrogram_data = substr(spectrogram_data, 1, length(spectrogram_data) - 1)",
             "spectrogram_data = CAST(spectrogram_data || X'00' AS BLOB)",
             "sample_rate = sample_rate + 1",
             "num_channels = num_channels + 1",
             "length_in_samples = length_in_samples + 1",
             "producer = 'other'",
             "file_size = file_size + 1",
             "modified_time_ms = modified_time_ms + 1",
         })
    {
        expect(cache.storeSpectrogramData(identity, artifact));
        expect(
            executeSql(*this, databaseFile, utils::format("UPDATE spectrogram_cache SET {};", mutation).toRawUTF8())
        );
        expect(!second.getSpectrogramData(file), mutation);
        expect(second.getAnalysis(file).has_value(), mutation);
    }
    expect(cache.storeSpectrogramData(identity, artifact));

    beginTest("Artifact lookup does not load required measurement histories");
    expect(executeSql(*this, databaseFile, "UPDATE file_analysis SET short_term_loudness = X'00';"));
    expect(!second.getAnalysis(file));
    expect(second.getSpectrogramData(file) != nullptr);
    expect(cache.storeAnalysis(record));

    beginTest("Measurement status, contract and geometry independently gate artifact lookup and publication");
    for (const auto* mutation : {"status = 3", "analysis_version = 99", "channels = 1", "sample_rate = 44100.5"}) {
        expect(cache.storeAnalysis(record));
        expect(cache.storeSpectrogramData(identity, artifact));
        expect(executeSql(*this, databaseFile, utils::format("UPDATE file_analysis SET {};", mutation).toRawUTF8()));
        expect(!second.getSpectrogramData(file), mutation);
        expect(!second.storeSpectrogramData(identity, artifact), mutation);
    }
    expect(cache.storeAnalysis(record));

    beginTest("Aborted optional spectrum cleanup preserves committed measurements, gains and provenance");
    for (const bool changedIdentity : {false, true}) {
        const TemporaryDirectory cleanupDirectory;
        const auto cleanupDatabase = cleanupDirectory.getChildFile("cleanup.db");
        const auto cleanupFile = cleanupDirectory.copyFixture("sine_stereo_44100_16.wav");
        AnalysisCache cleanupCache(cleanupDatabase);
        auto prior = analyzeFile(cleanupFile);
        prior.measurementProducer = MeasurementProducer::rust;
        expect(cleanupCache.storeAnalysis(prior));
        expect(cleanupCache.storeCustomGain(cleanupFile, Decibels {-2.5f}));
        expect(cleanupCache.storeSpectrogramData(utils::FileIdentity(cleanupFile), spectrogramForRecord(prior)));
        expect(executeSql(*this, cleanupDatabase, R"SQL(
            CREATE TRIGGER abort_spectrum_cleanup BEFORE DELETE ON spectrogram_cache
            BEGIN SELECT RAISE(ABORT, 'optional spectrum cleanup failed'); END;
        )SQL"));

        if (changedIdentity) {
            expect(cleanupFile.setLastModificationTime(juce::Time(prior.modifiedTimeMs + 10'000)));
        }
        auto fresh = analyzeFile(cleanupFile);
        fresh.customGain = Decibels {4.0f};
        if (!changedIdentity) {
            fresh.channels = 1;
            fresh.signalMetrics.dcOffsets.resize(1);
            fresh.signalMetrics.clipCounts.resize(1);
            fresh.signalMetrics.stereoCorrelation = 1.0;
            auto overloads = std::make_shared<OverloadHistory>(*fresh.overloads);
            overloads->channelCount = 1;
            overloads->flags.resize(fresh.overloads->bucketCount());
            fresh.overloads = std::move(overloads);
        }
        expect(cleanupCache.storeAnalysis(fresh));
        AnalysisCache reader(cleanupDatabase);
        const auto committed = reader.getAnalysis(cleanupFile);
        expect(committed && committed->measurementProducer == MeasurementProducer::cpp);
        expect(committed && committed->fileSize == fresh.fileSize && committed->modifiedTimeMs == fresh.modifiedTimeMs);
        expect(
            committed && committed->channels == fresh.channels && committed->sampleRate == fresh.sampleRate
            && committed->lengthInSamples == fresh.lengthInSamples
        );
        expect(
            committed && committed->customGain
            && juce::approximatelyEqual(committed->customGain->value, changedIdentity ? 4.0f : -2.5f)
        );
        expect(
            committed && committed->shortTermLoudness
            && committed->shortTermLoudness->values == fresh.shortTermLoudness->values
        );
        expect(committed && committed->overloads && committed->overloads->flags == fresh.overloads->flags);
        expectSqlScalar(*this, cleanupDatabase, "SELECT COUNT(*) FROM spectrogram_cache;", 1);
        expect(!reader.getSpectrogramData(cleanupFile));

        expect(executeSql(*this, cleanupDatabase, "DROP TRIGGER abort_spectrum_cleanup;"));
        expect(cleanupCache.storeAnalysis(fresh));
        expectSqlScalar(*this, cleanupDatabase, "SELECT COUNT(*) FROM spectrogram_cache;", 0);
        expect(reader.getAnalysis(cleanupFile).has_value());
        expect(cleanupCache.storeSpectrogramData(utils::FileIdentity(cleanupFile), spectrogramForRecord(fresh)));
        expect(reader.getSpectrogramData(cleanupFile) != nullptr);
    }

    beginTest("A winning same-source geometry refill removes incompatible spectrogram revisions");
    expect(cache.storeSpectrogramData(identity, artifact));
    auto mono = record;
    mono.channels = 1;
    mono.signalMetrics.dcOffsets.resize(1);
    mono.signalMetrics.clipCounts.resize(1);
    mono.signalMetrics.stereoCorrelation = 1.0;
    auto monoOverloads = std::make_shared<OverloadHistory>(*record.overloads);
    monoOverloads->channelCount = 1;
    monoOverloads->flags.resize(record.overloads->bucketCount());
    mono.overloads = std::move(monoOverloads);
    expect(cache.storeAnalysis(mono));
    expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM spectrogram_cache;", 0);
    expect(!second.getSpectrogramData(file));
    expect(second.getAnalysis(file).has_value());
    expect(cache.storeAnalysis(record));

    beginTest("Changed source identities reject delayed publication and invalidate every incompatible revision");
    expect(cache.storeSpectrogramData(identity, artifact));
    expect(file.setLastModificationTime(juce::Time(identity.modifiedTimeMs + 10'000)));
    expect(!second.getSpectrogramData(file));
    expect(!second.storeSpectrogramData(identity, artifact));
    auto forgedIdentity = utils::FileIdentity(file);
    ++forgedIdentity.preciseTimes.first;
    expect(!second.storeSpectrogramData(forgedIdentity, artifact));
    const auto replacement = analyzeFile(file);
    expect(second.storeAnalysis(replacement));
    expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM spectrogram_cache;", 0);
    const utils::FileIdentity replacementIdentity(file);
    expect(second.storeSpectrogramData(replacementIdentity, spectrogramForRecord(replacement)));
    expect(cache.removeAnalysis(record));
    expect(second.getSpectrogramData(file) != nullptr);
    expect(cache.removeAnalysis(replacement));
    expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM spectrogram_cache;", 0);

    beginTest("Pruning removes orphaned spectrogram revisions of missing files");
    expect(cache.storeAnalysis(replacement));
    expect(cache.storeSpectrogramData(replacementIdentity, spectrogramForRecord(replacement)));
    expect(executeSql(*this, databaseFile, "DELETE FROM file_analysis;"));
    expect(file.deleteFile());
    expectEquals(cache.pruneMissingFiles(), 1);
    expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM spectrogram_cache;", 0);
}

/// Checks the stored limits, the eviction order, protected gains, and the space returned to the disk.
void CacheTests::runLimitTests()
{
    constexpr auto unlimited = std::numeric_limits<std::int64_t>::max();
    const TemporaryDirectory directory;
    std::vector<AudioAnalysisRecord> records;
    for (const auto* copyName : {"0.wav", "1.wav", "2.wav"}) {
        records.push_back(analyzeFile(directory.copyFixture("sine_mono_24000_16.wav", copyName)));
    }
    const auto storeSpectrum = [](AnalysisCache& cache, const AudioAnalysisRecord& record) {
        return cache.storeSpectrogramData(utils::FileIdentity(record.file), spectrogramForRecord(record));
    };

    beginTest("Cache limits default, persist across connections, and ignore invalid values");
    {
        const auto databaseFile = directory.getChildFile("settings.db");
        AnalysisCache cache(databaseFile);
        constexpr CacheLimits defaults;
        expectEquals(defaults.spectrogramBytes, CacheLimits::GIBIBYTE);
        expectEquals(defaults.totalBytes, 5 * CacheLimits::GIBIBYTE);
        expect(cache.getLimits() == defaults);
        constexpr CacheLimits chosen {.spectrogramBytes = 0, .totalBytes = 2 * CacheLimits::GIBIBYTE};
        expect(cache.setLimits(chosen));
        AnalysisCache other(databaseFile);
        expect(other.getLimits() == chosen);
        for (const auto* value : {"-1", "'text'", "1.5"}) {
            const auto sql = utils::format("UPDATE cache_settings SET value = {};", value);
            expect(executeSql(*this, databaseFile, sql.toRawUTF8()));
            expect(cache.getLimits() == defaults, value);
        }
    }

    beginTest("Limit labels use whole binary units and name the disabled choice");
    {
        juce::StringArray labels;
        for (const auto bytes : CacheLimits::SPECTROGRAM_CHOICES) {
            labels.add(CacheLimits::label(bytes));
        }
        for (const auto bytes : CacheLimits::TOTAL_CHOICES) {
            labels.add(CacheLimits::label(bytes));
        }
        expectEquals(
            labels.joinIntoString(","),
            juce::String("Off,256 MB,512 MB,1 GB,2 GB,5 GB,10 GB,1 GB,2 GB,5 GB,10 GB,20 GB,50 GB")
        );
    }

    beginTest("The spectrogram limit removes the artifacts stored first, and zero stores none");
    {
        AnalysisCache cache(directory.getChildFile("spectrograms.db"));
        for (const auto& record : records) {
            expect(cache.storeAnalysis(record));
        }
        const auto size = static_cast<std::int64_t>(serializeSpectrogram(spectrogramForRecord(records[0])).getSize());
        expect(cache.setLimits({.spectrogramBytes = 2 * size, .totalBytes = unlimited}));
        for (const auto index : {0UZ, 1UZ, 0UZ, 2UZ}) {
            expect(storeSpectrum(cache, records[index]));
        }
        expect(cache.getSpectrogramData(records[0].file) != nullptr);
        expect(cache.getSpectrogramData(records[1].file) == nullptr);
        expect(cache.getSpectrogramData(records[2].file) != nullptr);
        expect(cache.getAnalysis(records[1].file).has_value());
        expect(cache.setLimits({.spectrogramBytes = 0, .totalBytes = unlimited}));
        expect(!storeSpectrum(cache, records[1]));
        cache.maintain();
        expect(cache.getSpectrogramData(records[0].file) == nullptr);
        expect(cache.getSpectrogramData(records[2].file) == nullptr);
    }

    beginTest("The total limit removes the files analyzed first, but never a custom gain");
    {
        AnalysisCache cache(directory.getChildFile("total.db"));
        expect(cache.storeAnalysis(records[0]));
        expect(cache.storeAnalysis(records[1]));
        expect(cache.storeCustomGain(records[0].file, Decibels {-2.5f}));
        expect(storeSpectrum(cache, records[1]));
        expect(cache.setLimits({.spectrogramBytes = unlimited, .totalBytes = 1}));
        cache.maintain();
        const auto kept = cache.getAnalysis(records[0].file);
        expect(kept && kept->customGain && juce::approximatelyEqual(kept->customGain->value, -2.5f));
        expect(!cache.getAnalysis(records[1].file));
        expect(cache.getSpectrogramData(records[1].file) == nullptr);
        expect(cache.storeAnalysis(records[2]));
        expect(!cache.getAnalysis(records[2].file), "Storing measurements applies the total limit too");
    }

    beginTest("Maintenance removes uncompressed artifacts and shrinks the file, but keeps newer revisions");
    {
        const auto databaseFile = directory.getChildFile("maintenance.db");
        AnalysisCache cache(databaseFile);
        expect(cache.storeAnalysis(records[0]));
        expect(storeSpectrum(cache, records[0]));
        expect(executeSql(*this, databaseFile, R"SQL(
            WITH RECURSIVE old(number) AS (SELECT 1 UNION ALL SELECT number + 1 FROM old WHERE number < 40)
            INSERT INTO spectrogram_cache
                SELECT 'old ' || number, 1, 1, 1, 1, 44100, 2, 1, 'cpp', zeroblob(2000000) FROM old;
            INSERT INTO spectrogram_cache VALUES ('future', 1, 99, 1, 1, 44100, 2, 1, 'cpp', X'01');
        )SQL"));
        cache.maintain([] { return true; });
        expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM spectrogram_cache;", 42);
        cache.maintain();
        expectSqlScalar(*this, databaseFile, "SELECT COUNT(*) FROM spectrogram_cache;", 2);
        expect(cache.getSpectrogramData(records[0].file) != nullptr);
        expect(cache.getAnalysis(records[0].file).has_value());
        expect(databaseFile.getSize() < 4'000'000);
    }
}

std::unique_ptr<juce::UnitTest> createCacheTests()
{
    return std::make_unique<CacheTests>();
}
}  // namespace audiobatch::tests
