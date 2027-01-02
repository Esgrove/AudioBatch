/// Size limits of the shared cache database, and the maintenance that keeps the file within them.
/// The limits are stored in the database itself, so both applications and their CLIs follow the same choice.
/// Rows are removed in the order they were added, which their rowids keep without reading any payload.
/// Files with a custom gain are never removed, since a gain set by the user cannot be measured again.

#include "analysis/AnalysisCacheLimits.h"

#include "analysis/AnalysisCache.h"
#include "analysis/CacheLimits.h"
#include "analysis/SpectrogramData.h"
#include "analysis/Sqlite.h"
#include "analysis/SqliteTransaction.h"
#include "utils/Log.h"
#include "utils/StringFormat.h"

#include <algorithm>
#include <array>
#include <cstdint>
#include <functional>
#include <optional>
#include <sqlite3.h>
#include <utility>
#include <vector>

namespace audiobatch
{
namespace
{
/// Stored names of the limits, shared with the Rust application.
constexpr auto SPECTROGRAM_LIMIT_NAME {"spectrogram_limit_bytes"};
constexpr auto TOTAL_LIMIT_NAME {"total_limit_bytes"};

/// Part of the total limit freed below it, so a full cache does not remove rows again for every new file.
constexpr std::int64_t TOTAL_LIMIT_MARGIN_DIVISOR {20};
/// Measurement rows removed between two checks of the database size.
constexpr std::int64_t EVICTION_BATCH_ROWS {256};
/// Rows of an older spectrogram revision removed in one transaction, which keeps other cache calls responsive.
constexpr std::int64_t OBSOLETE_BATCH_ROWS {32};
/// Unused space below which rewriting the database is not worth the work.
constexpr std::int64_t COMPACTION_MINIMUM_BYTES {64 * CacheLimits::MEBIBYTE};
/// The database is rewritten when at least one part in this many is unused.
constexpr std::int64_t COMPACTION_UNUSED_DIVISOR {5};

/// Pages of the database file, telling the space in use from the space that SQLite keeps for later rows.
struct DatabaseSize {
    std::int64_t usedBytes {0};
    std::int64_t unusedBytes {0};
};

/// Rows removed to keep the limits.
struct RemovedRows {
    std::int64_t spectrograms {0};
    std::int64_t files {0};
};

/// Reads the single integer of a query, or returns no value when the database refuses it.
std::optional<std::int64_t> readInteger(sqlite3& database, sqlite::StatementCache& statements, const char* sql)
{
    const auto statement = statements.borrow(database, sql);
    if (!statement.isValid() || sqlite3_step(statement.get()) != SQLITE_ROW) {
        return std::nullopt;
    }
    return sqlite3_column_int64(statement.get(), 0);
}

/// Reads the page counts, which also see the pages freed by the current transaction.
std::optional<DatabaseSize> databaseSize(sqlite3& database, sqlite::StatementCache& statements)
{
    const auto pageBytes = readInteger(database, statements, "PRAGMA page_size;");
    const auto pages = readInteger(database, statements, "PRAGMA page_count;");
    const auto freePages = readInteger(database, statements, "PRAGMA freelist_count;");
    if (!pageBytes || !pages || !freePages) {
        return std::nullopt;
    }
    return DatabaseSize {.usedBytes = (*pages - *freePages) * *pageBytes, .unusedBytes = *freePages * *pageBytes};
}

/// Returns the payload bytes of all spectrograms.
/// SQLite reads the length of a blob from its row header, so this never loads the payloads.
std::optional<std::int64_t> spectrogramBytes(sqlite3& database, sqlite::StatementCache& statements)
{
    return readInteger(
        database, statements, "SELECT COALESCE(SUM(length(spectrogram_data)), 0) FROM spectrogram_cache;"
    );
}

/// Removes the spectrograms stored first until at least the given number of payload bytes is gone.
/// Returns the number of removed rows, or no value when the database refused the work.
std::optional<std::int64_t> removeOldestSpectrograms(
    sqlite3& database,
    sqlite::StatementCache& statements,
    const std::int64_t excess
)
{
    if (excess <= 0) {
        return 0;
    }
    std::optional<std::int64_t> lastRow;
    {
        const auto rows = statements.borrow(
            database, "SELECT rowid, length(spectrogram_data) FROM spectrogram_cache ORDER BY rowid;"
        );
        if (!rows.isValid()) {
            return std::nullopt;
        }
        std::int64_t freed = 0;
        while (freed < excess && sqlite3_step(rows.get()) == SQLITE_ROW) {
            lastRow = sqlite3_column_int64(rows.get(), 0);
            freed += sqlite3_column_int64(rows.get(), 1);
        }
    }
    if (!lastRow) {
        return 0;
    }
    const auto removal = statements.borrow(database, "DELETE FROM spectrogram_cache WHERE rowid <= ?1;");
    if (!removal.isValid() || !sqlite::bindInt64(*removal, 1, *lastRow) || !sqlite::stepToCompletion(*removal)) {
        return std::nullopt;
    }
    return sqlite3_changes(&database);
}

/// Removes one batch of the files analyzed first from every table, keeping those with a custom gain.
/// Returns the number of removed files, or no value when the database refused the work.
std::optional<std::int64_t> removeOldestFiles(sqlite3& database, sqlite::StatementCache& statements)
{
    std::vector<juce::String> paths;
    {
        const auto rows = statements.borrow(
            database,
            "SELECT file_path FROM file_analysis WHERE has_custom_gain = 0 AND typeof(file_path) = 'text' "
            "ORDER BY rowid LIMIT ?1;"
        );
        if (!rows.isValid() || !sqlite::bindInt64(*rows, 1, EVICTION_BATCH_ROWS)) {
            return std::nullopt;
        }
        while (sqlite3_step(rows.get()) == SQLITE_ROW) {
            paths.push_back(sqlite::columnText(*rows, 0));
        }
    }
    constexpr std::array removals {
        "DELETE FROM file_analysis WHERE file_path = ?1;",
        "DELETE FROM serato_tag_cache WHERE file_path = ?1;",
        "DELETE FROM rust_waveform_cache WHERE file_path = ?1;",
        "DELETE FROM spectrogram_cache WHERE file_path = ?1;",
    };
    for (const auto& path : paths) {
        for (const auto* sql : removals) {
            const auto removal = statements.borrow(database, sql);
            if (!removal.isValid() || !sqlite::bindText(*removal, 1, path) || !sqlite::stepToCompletion(*removal)) {
                return std::nullopt;
            }
        }
    }
    return static_cast<std::int64_t>(paths.size());
}

/// Removes rows until both limits hold, inside the transaction of the caller.
/// Spectrograms go before measurements, since they are large and quickly rebuilt.
/// Returns no value when the database refused any step.
std::optional<RemovedRows> removeExcessRows(
    sqlite3& database,
    sqlite::StatementCache& statements,
    const CacheLimits& limits
)
{
    const auto stored = spectrogramBytes(database, statements);
    if (!stored) {
        return std::nullopt;
    }
    const auto overLimit = removeOldestSpectrograms(database, statements, *stored - limits.spectrogramBytes);
    auto size = databaseSize(database, statements);
    if (!overLimit || !size) {
        return std::nullopt;
    }
    RemovedRows removed {.spectrograms = *overLimit};
    if (size->usedBytes <= limits.totalBytes) {
        return removed;
    }
    const auto target = limits.totalBytes - limits.totalBytes / TOTAL_LIMIT_MARGIN_DIVISOR;
    const auto forTotal = removeOldestSpectrograms(database, statements, size->usedBytes - target);
    if (!forTotal) {
        return std::nullopt;
    }
    removed.spectrograms += *forTotal;
    for (size = databaseSize(database, statements); size && size->usedBytes > target;
         size = databaseSize(database, statements))
    {
        const auto files = removeOldestFiles(database, statements);
        if (!files) {
            return std::nullopt;
        }
        if (*files == 0) {
            break;
        }
        removed.files += *files;
    }
    return removed;
}

/// Removes one batch of uncompressed spectrograms, which earlier versions stored for every analyzed file.
/// Revisions newer than this one are left alone.
/// Returns the number of removed rows, which is zero after a failure too, so a caller that repeats it always ends.
int removeObsoleteSpectrograms(sqlite3& database, sqlite::StatementCache& statements)
{
    const auto removal = statements.borrow(
        database,
        "DELETE FROM spectrogram_cache WHERE rowid IN ("
        "SELECT rowid FROM spectrogram_cache WHERE serialization_version < ?1 LIMIT ?2);"
    );
    if (!removal.isValid() || !sqlite::bindInt64(*removal, 1, SpectrogramData::SERIALIZATION_VERSION)
        || !sqlite::bindInt64(*removal, 2, OBSOLETE_BATCH_ROWS) || !sqlite::stepToCompletion(*removal))
    {
        return 0;
    }
    return sqlite3_changes(&database);
}

/// Rewrites the database without its unused pages when they take a large part of the file.
/// The checkpoint then shrinks the file, and empties the write-ahead log that held the whole copy.
void compactDatabase(sqlite3& database, sqlite::StatementCache& statements)
{
    const auto size = databaseSize(database, statements);
    if (!size || size->unusedBytes < COMPACTION_MINIMUM_BYTES
        || size->unusedBytes < (size->usedBytes + size->unusedBytes) / COMPACTION_UNUSED_DIVISOR)
    {
        return;
    }
    if (sqlite::execute(database, "VACUUM;") && sqlite::execute(database, "PRAGMA wal_checkpoint(TRUNCATE);")) {
        utils::logInfo("Returned {} MB of unused cache space", size->unusedBytes / CacheLimits::MEBIBYTE);
    }
}
}  // namespace

/// Returns the display label of a limit, for example "512 MB", "1 GB", or "Off" for zero.
juce::String CacheLimits::label(const std::int64_t bytes)
{
    if (bytes == 0) {
        return "Off";
    }
    return bytes % GIBIBYTE == 0 ? utils::format("{} GB", bytes / GIBIBYTE) : utils::format("{} MB", bytes / MEBIBYTE);
}

/// Reads the limits with the caller's connection, so a change by the other application applies to the next write.
/// A missing or invalid value uses its default.
CacheLimits readCacheLimits(sqlite3& database, sqlite::StatementCache& statements)
{
    CacheLimits limits;
    for (const auto& [name, limit] :
         {std::pair {SPECTROGRAM_LIMIT_NAME, &limits.spectrogramBytes},
          std::pair {TOTAL_LIMIT_NAME, &limits.totalBytes}})
    {
        const auto statement = statements.borrow(
            database, "SELECT value FROM cache_settings WHERE name = ?1 AND typeof(value) = 'integer' AND value >= 0;"
        );
        if (statement.isValid() && sqlite::bindText(*statement, 1, name) && sqlite3_step(statement.get()) == SQLITE_ROW)
        {
            *limit = sqlite3_column_int64(statement.get(), 0);
        }
    }
    return limits;
}

/// Applies both limits in one transaction, removing the rows that were added first.
/// A cache over its limit only takes more space, so a failure is logged and never fails the write before it.
void enforceCacheLimits(sqlite3& database, sqlite::StatementCache& statements)
{
    const auto limits = readCacheLimits(database, statements);
    const auto stored = spectrogramBytes(database, statements);
    const auto size = databaseSize(database, statements);
    if (stored && size && *stored <= limits.spectrogramBytes && size->usedBytes <= limits.totalBytes) {
        return;
    }
    sqlite::Transaction transaction(database);
    const auto removed = transaction.isActive() ? removeExcessRows(database, statements, limits) : std::nullopt;
    if (!removed || !transaction.commit()) {
        utils::logWarn("Could not apply the cache size limits");
        return;
    }
    if (removed->spectrograms > 0 || removed->files > 0) {
        utils::logInfo(
            "Removed {} spectrograms and {} files from the cache to keep its size limits",
            removed->spectrograms,
            removed->files
        );
    }
}

/// Applies the limits only when the whole database is too large, which reads nothing but the page counts.
void enforceTotalCacheLimit(sqlite3& database, sqlite::StatementCache& statements)
{
    const auto size = databaseSize(database, statements);
    if (size && size->usedBytes > readCacheLimits(database, statements).totalBytes) {
        enforceCacheLimits(database, statements);
    }
}

/// Returns the size limits stored in the database, with the default for each one never changed.
CacheLimits AnalysisCache::getLimits()
{
    CacheLimits limits;
    withDatabase([&](sqlite3& connection, sqlite::StatementCache& preparedStatements) {
        limits = readCacheLimits(connection, preparedStatements);
    });
    return limits;
}

/// Stores new size limits for both applications, or returns false and changes neither when the write fails.
/// maintain applies them to the rows already stored.
bool AnalysisCache::setLimits(const CacheLimits& limits)
{
    bool stored = false;
    withDatabase([&](sqlite3& connection, sqlite::StatementCache& preparedStatements) {
        sqlite::Transaction transaction(connection);
        if (!transaction.isActive()) {
            return;
        }
        for (const auto& [name, bytes] :
             {std::pair {SPECTROGRAM_LIMIT_NAME, limits.spectrogramBytes},
              std::pair {TOTAL_LIMIT_NAME, limits.totalBytes}})
        {
            const auto statement = preparedStatements.borrow(
                connection, "INSERT OR REPLACE INTO cache_settings (name, value) VALUES (?1, ?2);"
            );
            if (!statement.isValid() || !sqlite::bindText(*statement, 1, name)
                || !sqlite::bindInt64(*statement, 2, bytes) || !sqlite::stepToCompletion(*statement))
            {
                return;
            }
        }
        stored = transaction.commit();
    });
    return stored;
}

/// Removes spectrograms of older revisions, applies the size limits, and returns unused space to the disk.
/// Rewriting the database blocks other cache calls, so it only runs when a large part of the file is unused.
/// Run it on a background thread. It ends between its steps when shouldStop returns true.
void AnalysisCache::maintain(const std::function<bool()>& shouldStop)
{
    const auto stopped = [&shouldStop] { return shouldStop != nullptr && shouldStop(); };
    int removedRows = 1;
    while (removedRows > 0) {
        if (stopped()) {
            return;
        }
        removedRows = 0;
        withDatabase([&](sqlite3& connection, sqlite::StatementCache& preparedStatements) {
            removedRows = removeObsoleteSpectrograms(connection, preparedStatements);
        });
    }
    withDatabase([&](sqlite3& connection, sqlite::StatementCache& preparedStatements) {
        enforceCacheLimits(connection, preparedStatements);
        if (!stopped()) {
            compactDatabase(connection, preparedStatements);
        }
    });
}
}  // namespace audiobatch
