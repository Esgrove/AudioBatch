//! One spelling of each path for the cache tables, and the move of rows with another spelling to it.

use rusqlite::{Connection, params};
use unicode_normalization::UnicodeNormalization;

/// Statements that merge the rows of the first path into the rows of the second.
///
/// A gain survives when both rows describe the same version of the file, and otherwise the newer row does.
/// The previews and tags of a path that already has its own can be read again, so they are dropped.
const MERGE_STATEMENTS: [&str; 10] = [
    "UPDATE file_analysis SET has_custom_gain = 1, custom_gain_db = (
        SELECT other.custom_gain_db FROM file_analysis AS other
        WHERE other.file_path IN (?1, ?2) AND other.has_custom_gain = 1)
     WHERE file_path IN (?1, ?2) AND has_custom_gain = 0 AND EXISTS (
        SELECT 1 FROM file_analysis AS other
        WHERE other.file_path IN (?1, ?2) AND other.has_custom_gain = 1
            AND other.file_size = file_analysis.file_size
            AND other.modified_time_ms = file_analysis.modified_time_ms)",
    "DELETE FROM file_analysis WHERE file_path = ?2
        AND updated_at_ms < (SELECT updated_at_ms FROM file_analysis WHERE file_path = ?1)",
    "UPDATE OR IGNORE file_analysis SET file_path = ?2 WHERE file_path = ?1",
    "DELETE FROM file_analysis WHERE file_path = ?1 AND ?1 <> ?2",
    "UPDATE OR IGNORE serato_tag_cache SET file_path = ?2 WHERE file_path = ?1",
    "DELETE FROM serato_tag_cache WHERE file_path = ?1 AND ?1 <> ?2",
    "UPDATE OR IGNORE rust_waveform_cache SET file_path = ?2 WHERE file_path = ?1",
    "DELETE FROM rust_waveform_cache WHERE file_path = ?1 AND ?1 <> ?2",
    "UPDATE OR IGNORE spectrogram_cache SET file_path = ?2 WHERE file_path = ?1",
    "DELETE FROM spectrogram_cache WHERE file_path = ?1 AND ?1 <> ?2",
];

/// Returns the path with composed letters, such as one character for an accented letter instead of two.
///
/// The macOS file systems ignore the difference,
/// so a file can be listed with another spelling of its name than the one it was opened with.
pub fn composed(path: &str) -> String {
    path.nfc().collect()
}

/// Moves every row whose path has another spelling to the one that `spelling` returns.
///
/// Only paths with letters outside ASCII are looked at, because the others have a single spelling.
/// The caller owns the transaction.
pub(super) fn merge_path_spellings(connection: &Connection, spelling: impl Fn(&str) -> String) -> rusqlite::Result<()> {
    let paths: Vec<String> = connection
        .prepare(
            "SELECT file_path FROM (
                SELECT file_path FROM file_analysis UNION SELECT file_path FROM serato_tag_cache
                UNION SELECT file_path FROM rust_waveform_cache UNION SELECT file_path FROM spectrogram_cache)
            WHERE typeof(file_path) = 'text' AND file_path GLOB '*[^ -~]*'",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for path in paths {
        let key = spelling(&path);
        if key != path {
            for statement in MERGE_STATEMENTS {
                connection.execute(statement, params![path, key])?;
            }
        }
    }
    Ok(())
}
