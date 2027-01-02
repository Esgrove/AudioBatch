/// Database lifecycle and schema of AnalysisCache.
/// Implements construction and destruction, opening the SQLite database with its pragmas,
/// schema creation, and lightweight column migrations.

#include "analysis/AnalysisCache.h"
#include "analysis/AnalysisCachePaths.h"
#include "analysis/AnalysisCacheSql.h"
#include "analysis/Sqlite.h"
#include "analysis/SqliteTransaction.h"
#include "utils/AppInfo.h"
#include "utils/Log.h"
#include "utils/StringFormat.h"
#include "utils/ThreadUtils.h"
#include <string_view>

#include <algorithm>
#include <array>
#include <sqlite3.h>
#include <utility>

namespace audiobatch
{
namespace
{
/// A column that older databases lack, with the definition used to add it.
struct ColumnMigration {
    /// Name of the column.
    std::string_view name;
    /// SQL type and constraints of the column, as ALTER TABLE ADD COLUMN takes them.
    std::string_view definition;
};
}  // namespace

/// Resolves the default cache database location.
AnalysisCache::AnalysisCache() : databaseFile(utils::defaultAnalysisDatabaseFile()) {}

/// Uses the given SQLite database file instead of the default location, for example in tests.
AnalysisCache::AnalysisCache(juce::File cacheDatabaseFile) : databaseFile(std::move(cacheDatabaseFile)) {}

/// Closes the database if it is currently open.
AnalysisCache::~AnalysisCache()
{
    const juce::ScopedLock lock(mutex);
    closeUnlocked();
}

/// Returns the on-disk SQLite file used by the cache.
juce::File AnalysisCache::getDatabaseFile() const
{
    return databaseFile;
}

/// Opens the cache database and creates or migrates tables as needed.
bool AnalysisCache::open()
{
    const juce::ScopedLock lock(mutex);

    return openUnlocked();
}

/// Closes the database handle if it is open. The caller must hold the mutex.
void AnalysisCache::closeUnlocked()
{
    if (database == nullptr) {
        utils::logDebug("Analysis cache close skipped: database was not open");
        return;
    }

    const auto startedAtMs = juce::Time::getMillisecondCounterHiRes();
    const auto databasePath = databaseFile.getFullPathName();

    statements.clear();
    database.reset();

    utils::logDebug(
        "Closed analysis cache at {} in {:.3f} s",
        databasePath.quoted(),
        (juce::Time::getMillisecondCounterHiRes() - startedAtMs) / utils::MILLISECONDS_PER_SECOND
    );
}

/// Returns true when the given table already has the named column.
/// Used for lightweight schema migrations when opening the database.
bool AnalysisCache::columnExists(
    const juce::String& tableName,
    const juce::String& columnName,
    const bool requireNotNull
) const
{
    const auto sql = utils::format("PRAGMA table_info({});", tableName);

    const auto statement = sqlite::prepare(*database, sql.toRawUTF8());
    if (statement == nullptr) {
        return false;
    }

    while (sqlite3_step(statement.get()) == SQLITE_ROW) {
        if (sqlite::columnText(*statement, 1) == columnName
            && (!requireNotNull || sqlite3_column_int(statement.get(), 3) == 1))
        {
            return true;
        }
    }

    return false;
}

/// Adds every column that a database created by an older version lacks, with its default value.
/// Returns false when a migration statement fails.
bool AnalysisCache::addMissingColumns() const
{
    // Only the complete C++ version-12 schema proves the origin of rows without a producer.
    if (!columnExists("file_analysis", "analysis_producer")) {
        const bool provenCpp = columnExists("file_analysis", "has_custom_gain")
            && columnExists("file_analysis", "custom_gain_db", true)
            && columnExists("file_analysis", "overload_history");
        if (!sqlite::execute(
                *database,
                provenCpp ? "UPDATE file_analysis SET analysis_version = 0 WHERE analysis_version <> 12;"
                          : "UPDATE file_analysis SET analysis_version = 0;"
            )
            || !sqlite::execute(
                *database, "ALTER TABLE file_analysis ADD COLUMN analysis_producer TEXT NOT NULL DEFAULT 'cpp';"
            ))
        {
            return false;
        }
    }
    constexpr std::array migrations {
        ColumnMigration {.name = "waveform_data", .definition = "BLOB"},
        ColumnMigration {.name = "waveform_version", .definition = "INTEGER NOT NULL DEFAULT 0"},
        ColumnMigration {.name = "true_peak_left", .definition = "REAL NOT NULL DEFAULT 0"},
        ColumnMigration {.name = "true_peak_right", .definition = "REAL NOT NULL DEFAULT 0"},
        ColumnMigration {.name = "overall_true_peak", .definition = "REAL NOT NULL DEFAULT 0"},
        ColumnMigration {.name = "max_short_term_lufs", .definition = "REAL NOT NULL DEFAULT -1000"},
        ColumnMigration {.name = "integrated_lufs", .definition = "REAL NOT NULL DEFAULT -1000"},
        ColumnMigration {.name = "custom_gain_db", .definition = "REAL NOT NULL DEFAULT 0"},
        ColumnMigration {.name = "has_custom_gain", .definition = "INTEGER NOT NULL DEFAULT 0"},
        ColumnMigration {.name = "short_term_loudness", .definition = "BLOB"},
        ColumnMigration {.name = "overload_history", .definition = "BLOB"},
        ColumnMigration {.name = "plr_db", .definition = "REAL"},
        ColumnMigration {.name = "psr_db", .definition = "REAL"},
        ColumnMigration {.name = "crest_factor_db", .definition = "REAL"},
        ColumnMigration {.name = "dc_offsets", .definition = "BLOB"},
        ColumnMigration {.name = "clip_counts", .definition = "BLOB"},
        ColumnMigration {.name = "stereo_correlation", .definition = "REAL"},
    };

    return std::ranges::all_of(migrations, [this](const ColumnMigration& migration) {
        const auto name = juce::String::fromUTF8(migration.name.data(), static_cast<int>(migration.name.size()));
        return columnExists("file_analysis", name)
            || sqlite::execute(
                   *database,
                   utils::format("ALTER TABLE file_analysis ADD COLUMN {} {};", migration.name, migration.definition)
                       .toRawUTF8()
            );
    });
}

/// Opens the database and ensures the schema is current. The caller must hold the mutex.
/// Closes the connection again when the schema cannot be prepared, so the next call retries the open.
bool AnalysisCache::openUnlocked()
{
    if (database != nullptr) {
        utils::logDebug(
            "Analysis cache open skipped: database already open at {}", databaseFile.getFullPathName().quoted()
        );
        return true;
    }

    const auto startedAtMs = juce::Time::getMillisecondCounterHiRes();
    const auto& databasePath = databaseFile.getFullPathName();
    const auto databaseFound = databaseFile.existsAsFile();

    utils::logDebug("Analysis cache startup: ensuring directory for {}", databasePath.quoted());
    if (const auto createResult = databaseFile.getParentDirectory().createDirectory(); createResult.failed()) {
        utils::logError(
            "Failed to create analysis cache directory {}: {}",
            databaseFile.getParentDirectory().getFullPathName().quoted(),
            createResult.getErrorMessage()
        );
    }

    utils::logDebug("Analysis cache startup: calling sqlite3_open_v2");
    // Every use of the connection holds the cache mutex, so SQLite's own per-connection mutex is not needed.
    sqlite3* openedDatabase = nullptr;
    const auto result = sqlite3_open_v2(
        databaseFile.getFullPathName().toRawUTF8(),
        &openedDatabase,
        static_cast<int>(
            static_cast<unsigned int>(SQLITE_OPEN_READWRITE) | static_cast<unsigned int>(SQLITE_OPEN_CREATE)
            | static_cast<unsigned int>(SQLITE_OPEN_NOMUTEX)
        ),
        nullptr
    );
    // SQLite can hand back a connection even when opening fails, and it still has to be closed.
    database.reset(openedDatabase);

    if (result != SQLITE_OK || database == nullptr) {
        utils::logError(
            "Failed to open analysis cache at {} in {:.3f} s",
            databasePath.quoted(),
            (juce::Time::getMillisecondCounterHiRes() - startedAtMs) / utils::MILLISECONDS_PER_SECOND
        );
        database.reset();
        return false;
    }

    utils::logDebug("Analysis cache startup: sqlite3_open_v2 returned successfully");
    sqlite3_busy_timeout(database.get(), BUSY_TIMEOUT_MILLISECONDS);

    // Any failure from here on closes the connection again,
    // so a later call retries the whole open instead of using a database with an incomplete schema.
    utils::logDebug("Analysis cache startup: applying SQLite pragmas");
    if (!sqlite::execute(*database, "PRAGMA journal_mode=WAL;")
        || !sqlite::execute(*database, "PRAGMA synchronous=NORMAL;"))
    {
        closeUnlocked();
        return false;
    }

    utils::logDebug("Analysis cache startup: ensuring schema");
    const auto prepareSchema = [this] {
        sqlite::Transaction transaction(*database);
        if (!transaction.isActive()) {
            return false;
        }
        if (!sqlite::execute(*database, R"SQL(
        CREATE TABLE IF NOT EXISTS file_analysis (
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
            true_peak_left REAL NOT NULL DEFAULT 0,
            true_peak_right REAL NOT NULL DEFAULT 0,
            overall_true_peak REAL NOT NULL DEFAULT 0,
            max_short_term_lufs REAL NOT NULL DEFAULT -1000,
            integrated_lufs REAL NOT NULL DEFAULT -1000,
            short_term_loudness BLOB,
            overload_history BLOB,
            sample_rate INTEGER NOT NULL,
            channels INTEGER NOT NULL,
            bits_per_sample INTEGER NOT NULL,
            custom_gain_db REAL NOT NULL DEFAULT 0,
            has_custom_gain INTEGER NOT NULL DEFAULT 0,
            status INTEGER NOT NULL,
            error_message TEXT,
            waveform_data BLOB,
            waveform_version INTEGER NOT NULL DEFAULT 0,
            analysis_version INTEGER NOT NULL,
            analysis_producer TEXT NOT NULL DEFAULT 'cpp',
            updated_at_ms INTEGER NOT NULL
        );
    )SQL"))
        {
            return false;
        }

        if (!addMissingColumns()) {
            return false;
        }

        if (!sqlite::execute(*database, R"SQL(
        CREATE TABLE IF NOT EXISTS serato_tag_cache (
            file_path TEXT NOT NULL,
            tag_kind INTEGER NOT NULL,
            file_size INTEGER NOT NULL,
            modified_time_ms INTEGER NOT NULL,
            parser_version INTEGER NOT NULL,
            result_state INTEGER NOT NULL,
            decoded_data BLOB,
            updated_at_ms INTEGER NOT NULL,
            PRIMARY KEY (file_path, tag_kind)
        );
    )SQL") || !sqlite::execute(*database, R"SQL(
        CREATE TABLE IF NOT EXISTS rust_waveform_cache (
            file_path TEXT PRIMARY KEY,
            file_size INTEGER NOT NULL,
            modified_time_ms INTEGER NOT NULL,
            sample_rate INTEGER NOT NULL,
            num_channels INTEGER NOT NULL,
            duration_seconds REAL NOT NULL,
            waveform_version INTEGER NOT NULL,
            waveform_data BLOB NOT NULL
        );
    )SQL") || !sqlite::execute(*database, R"SQL(
        CREATE TABLE IF NOT EXISTS spectrogram_cache (
            file_path TEXT NOT NULL,
            algorithm_version INTEGER NOT NULL,
            serialization_version INTEGER NOT NULL,
            file_size INTEGER NOT NULL,
            modified_time_ms INTEGER NOT NULL,
            sample_rate INTEGER NOT NULL,
            num_channels INTEGER NOT NULL,
            length_in_samples INTEGER NOT NULL,
            producer TEXT NOT NULL,
            spectrogram_data BLOB NOT NULL,
            PRIMARY KEY (file_path, algorithm_version, serialization_version)
        );
    )SQL") || !sqlite::execute(*database, R"SQL(
        CREATE TABLE IF NOT EXISTS cache_settings (
            name TEXT PRIMARY KEY,
            value INTEGER NOT NULL
        );
    )SQL"))
        {
            return false;
        }
        // Every file has one path in all tables before the statements below match the rows of a path.
        // Native AAC reconstruction changes old Rust MP4 previews, not source identity, gains, tags, or PCM previews.
        if ((IGNORES_COMPOSITION && !mergePathSpellings(*database, cachePathKey)) || !sqlite::execute(*database, R"SQL(
            DELETE FROM rust_waveform_cache WHERE file_path IN (
                SELECT file_path FROM file_analysis WHERE analysis_version < 16
                    AND format_name = 'M4A file' AND bits_per_sample = 16);
            DELETE FROM spectrogram_cache WHERE producer = 'rust' AND file_path IN (
                SELECT file_path FROM file_analysis WHERE analysis_version < 16
                    AND format_name = 'M4A file' AND bits_per_sample = 16);
        )SQL"))
        {
            return false;
        }
        // The reader closed the gap of a missing FLAC frame, so an old preview of a damaged file is shifted.
        // The length stayed the same, so nothing in the row tells these files from the undamaged ones.
        if (!sqlite::execute(*database, R"SQL(
            DELETE FROM spectrogram_cache WHERE producer = 'cpp' AND file_path IN (
                SELECT file_path FROM file_analysis WHERE analysis_version < 17 AND format_name = 'FLAC file');
            UPDATE file_analysis SET waveform_data = NULL
                WHERE analysis_version < 17 AND format_name = 'FLAC file' AND waveform_data IS NOT NULL;
        )SQL"))
        {
            return false;
        }
        return transaction.commit();
    };
    if (!prepareSchema()) {
        closeUnlocked();
        return false;
    }

    utils::logDebug("Analysis cache startup: schema ready");
    utils::logDebug(
        "Opened analysis cache at {} ({}) in {:.3f} s",
        databasePath.quoted(),
        databaseFound ? "existing" : "new",
        (juce::Time::getMillisecondCounterHiRes() - startedAtMs) / utils::MILLISECONDS_PER_SECOND
    );

    return true;
}
}  // namespace audiobatch
