/// Chooses one spelling of each path for the cache tables, and moves the rows with another spelling to it.

#include "analysis/AnalysisCachePaths.h"

#include "analysis/Sqlite.h"

#include <algorithm>
#include <array>
#include <sqlite3.h>
#include <utility>
#include <vector>

namespace audiobatch
{
namespace
{
/// Statements that merge the rows of the path in the first parameter into the rows of the path in the second.
/// A gain survives when both rows describe the same version of the file, and otherwise the newer row does.
/// The previews and tags of a path that already has its own can be read again, so they are dropped.
constexpr std::array MERGE_STATEMENTS {
    R"SQL(
        UPDATE file_analysis SET has_custom_gain = 1, custom_gain_db = (
            SELECT other.custom_gain_db FROM file_analysis AS other
            WHERE other.file_path IN (?1, ?2) AND other.has_custom_gain = 1)
        WHERE file_path IN (?1, ?2) AND has_custom_gain = 0 AND EXISTS (
            SELECT 1 FROM file_analysis AS other
            WHERE other.file_path IN (?1, ?2) AND other.has_custom_gain = 1
                AND other.file_size = file_analysis.file_size
                AND other.modified_time_ms = file_analysis.modified_time_ms);
    )SQL",
    R"SQL(
        DELETE FROM file_analysis WHERE file_path = ?2
            AND updated_at_ms < (SELECT updated_at_ms FROM file_analysis WHERE file_path = ?1);
    )SQL",
    "UPDATE OR IGNORE file_analysis SET file_path = ?2 WHERE file_path = ?1;",
    "DELETE FROM file_analysis WHERE file_path = ?1 AND ?1 <> ?2;",
    "UPDATE OR IGNORE serato_tag_cache SET file_path = ?2 WHERE file_path = ?1;",
    "DELETE FROM serato_tag_cache WHERE file_path = ?1 AND ?1 <> ?2;",
    "UPDATE OR IGNORE rust_waveform_cache SET file_path = ?2 WHERE file_path = ?1;",
    "DELETE FROM rust_waveform_cache WHERE file_path = ?1 AND ?1 <> ?2;",
    "UPDATE OR IGNORE spectrogram_cache SET file_path = ?2 WHERE file_path = ?1;",
    "DELETE FROM spectrogram_cache WHERE file_path = ?1 AND ?1 <> ?2;",
};
}  // namespace

/// Returns the cache key of a path, which is the same in both applications.
/// The key has composed letters on macOS, and everywhere else the path is the key.
juce::String cachePathKey(const juce::String& path)
{
#if JUCE_MAC
    return path.convertToPrecomposedUnicode();
#else
    return path;
#endif
}

/// Moves every row whose path has another spelling to the one that the callback returns.
/// Only paths with letters outside ASCII are looked at, because the others have a single spelling.
/// The caller owns the transaction. Returns false when a statement fails.
bool mergePathSpellings(sqlite3& database, const PathSpelling& spelling)
{
    std::vector<std::pair<juce::String, juce::String>> movedPaths;
    {
        const auto statement = sqlite::prepare(database, R"SQL(
            SELECT file_path FROM file_analysis WHERE file_path GLOB '*[^ -~]*'
            UNION SELECT file_path FROM serato_tag_cache WHERE file_path GLOB '*[^ -~]*'
            UNION SELECT file_path FROM rust_waveform_cache WHERE file_path GLOB '*[^ -~]*'
            UNION SELECT file_path FROM spectrogram_cache WHERE file_path GLOB '*[^ -~]*';
        )SQL");
        if (statement == nullptr) {
            return false;
        }
        while (sqlite3_step(statement.get()) == SQLITE_ROW) {
            const auto path = sqlite::columnText(*statement, 0);
            if (const auto key = spelling(path); key != path) {
                movedPaths.emplace_back(path, key);
            }
        }
    }
    return std::ranges::all_of(movedPaths, [&database](const auto& movedPath) {
        return std::ranges::all_of(MERGE_STATEMENTS, [&](const char* const sql) {
            const auto statement = sqlite::prepare(database, sql);
            return statement != nullptr && sqlite::bindText(*statement, 1, movedPath.first)
                && sqlite::bindText(*statement, 2, movedPath.second) && sqlite::stepToCompletion(*statement);
        });
    });
}
}  // namespace audiobatch
