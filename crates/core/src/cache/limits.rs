//! Size limits of the shared cache database, and the maintenance that keeps the file within them.
//!
//! The limits are stored in the database itself, so both applications and their CLIs follow the same choice.
//! Rows are removed in the order they were added, which their rowids keep without reading any payload.
//! Files with a custom gain are never removed, since a gain set by the user cannot be measured again.

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::{AnalysisCache, Result};
use crate::spectrogram::SERIALIZATION_VERSION;

/// Bytes of one mebibyte.
const MEBIBYTE: u64 = 1024 * 1024;
/// Bytes of one gibibyte.
const GIBIBYTE: u64 = 1024 * MEBIBYTE;

/// Stored name of the spectrogram limit.
const SPECTROGRAM_LIMIT_NAME: &str = "spectrogram_limit_bytes";
/// Stored name of the limit of the whole database.
const TOTAL_LIMIT_NAME: &str = "total_limit_bytes";

/// Part of the total limit freed below it, so a full cache does not remove rows again for every new file.
const TOTAL_LIMIT_MARGIN_DIVISOR: u64 = 20;
/// Measurement rows removed between two checks of the database size.
const EVICTION_BATCH_ROWS: i64 = 256;
/// Rows of an older spectrogram revision removed in one transaction, which keeps other cache calls responsive.
const OBSOLETE_BATCH_ROWS: i64 = 32;
/// Unused space below which rewriting the database is not worth the work.
const COMPACTION_MINIMUM_BYTES: u64 = 64 * MEBIBYTE;
/// The database is rewritten when at least one part in this many is unused.
const COMPACTION_UNUSED_DIVISOR: u64 = 5;

/// Shared table of the limits.
pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS cache_settings (
    name TEXT PRIMARY KEY,
    value INTEGER NOT NULL
);";

/// Largest sizes of the cached spectrograms and of the whole cache database, in bytes.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheLimits {
    /// Limit of all stored spectrograms, where zero stores none.
    pub spectrogram_bytes: u64,
    /// Limit of everything in the database, including the spectrograms.
    pub total_bytes: u64,
}

/// Pages of the database file, telling the space in use from the space that SQLite keeps for later rows.
struct DatabaseSize {
    used_bytes: u64,
    unused_bytes: u64,
}

impl CacheLimits {
    /// Spectrogram limits that both applications offer, in ascending order.
    pub const SPECTROGRAM_CHOICES: [u64; 7] = [
        0,
        256 * MEBIBYTE,
        512 * MEBIBYTE,
        GIBIBYTE,
        2 * GIBIBYTE,
        5 * GIBIBYTE,
        10 * GIBIBYTE,
    ];
    /// Limits of the whole database that both applications offer, in ascending order.
    pub const TOTAL_CHOICES: [u64; 6] = [
        GIBIBYTE,
        2 * GIBIBYTE,
        5 * GIBIBYTE,
        10 * GIBIBYTE,
        20 * GIBIBYTE,
        50 * GIBIBYTE,
    ];

    /// Creates limits from sizes in bytes.
    #[must_use]
    pub const fn new(spectrogram_bytes: u64, total_bytes: u64) -> Self {
        Self {
            spectrogram_bytes,
            total_bytes,
        }
    }

    /// Returns the display label of a limit, for example "512 MB", "1 GB", or "Off" for zero.
    #[must_use]
    pub fn label(bytes: u64) -> String {
        if bytes == 0 {
            String::from("Off")
        } else if bytes.is_multiple_of(GIBIBYTE) {
            format!("{} GB", bytes / GIBIBYTE)
        } else {
            format!("{} MB", bytes / MEBIBYTE)
        }
    }
}

impl Default for CacheLimits {
    fn default() -> Self {
        Self::new(GIBIBYTE, 5 * GIBIBYTE)
    }
}

impl AnalysisCache {
    /// Returns the size limits stored in the database, with the default for each one never changed.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read.
    pub fn limits(&self) -> Result<CacheLimits> {
        self.with_connection(|connection| Ok(read(connection)?))
    }

    /// Stores new size limits for both applications.
    /// `maintain` applies them to the rows already stored.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails, in which case neither limit changes.
    pub fn set_limits(&self, limits: CacheLimits) -> Result<()> {
        self.with_connection(|connection| {
            let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            for (name, bytes) in [
                (SPECTROGRAM_LIMIT_NAME, limits.spectrogram_bytes),
                (TOTAL_LIMIT_NAME, limits.total_bytes),
            ] {
                transaction.execute(
                    "INSERT OR REPLACE INTO cache_settings (name, value) VALUES (?1, ?2)",
                    params![name, i64::try_from(bytes).unwrap_or(i64::MAX)],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })
    }

    /// Removes spectrograms of older revisions, applies the size limits, and returns unused space to the disk.
    ///
    /// Rewriting the database blocks other cache calls, so it only runs when a large part of the file is unused.
    /// Run it on a background thread. `should_stop` ends it between its steps.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read or written, for example when the disk is full.
    pub fn maintain(&self, should_stop: &dyn Fn() -> bool) -> Result<()> {
        while !should_stop() && self.with_connection(|connection| Ok(remove_obsolete_spectrograms(connection)?))? > 0 {}
        if should_stop() {
            return Ok(());
        }
        self.with_connection(|connection| {
            enforce(connection)?;
            if should_stop() {
                return Ok(());
            }
            let size = database_size(connection)?;
            let file_bytes = size.used_bytes + size.unused_bytes;
            if size.unused_bytes >= COMPACTION_MINIMUM_BYTES
                && size.unused_bytes >= file_bytes / COMPACTION_UNUSED_DIVISOR
            {
                compact(connection)?;
                tracing::info!("Returned {} MB of unused cache space", size.unused_bytes / MEBIBYTE);
            }
            Ok(())
        })
    }
}

/// Reads the limits with the caller's connection, so a change by the other application applies to the next write.
pub(super) fn read(connection: &Connection) -> rusqlite::Result<CacheLimits> {
    let stored = |name: &str, default: u64| -> rusqlite::Result<u64> {
        Ok(connection
            .prepare_cached("SELECT value FROM cache_settings WHERE name = ?1 AND typeof(value) = 'integer'")?
            .query_row([name], |row| row.get::<_, i64>(0))
            .optional()?
            .and_then(|value| u64::try_from(value).ok())
            .unwrap_or(default))
    };
    let CacheLimits {
        spectrogram_bytes,
        total_bytes,
    } = CacheLimits::default();
    Ok(CacheLimits::new(
        stored(SPECTROGRAM_LIMIT_NAME, spectrogram_bytes)?,
        stored(TOTAL_LIMIT_NAME, total_bytes)?,
    ))
}

/// Applies a limit after a committed write.
/// A cache over its limit only takes more space, so a failure never undoes or fails the write.
pub(super) fn enforce_best_effort(
    connection: &mut Connection,
    enforce: impl FnOnce(&mut Connection) -> rusqlite::Result<()>,
) {
    if let Err(error) = enforce(connection) {
        tracing::warn!(%error, "Could not apply the cache size limits");
    }
}

/// Applies the limits only when the whole database is too large, which reads nothing but the page counts.
pub(super) fn enforce_total(connection: &mut Connection) -> rusqlite::Result<()> {
    if database_size(connection)?.used_bytes > read(connection)?.total_bytes {
        enforce(connection)?;
    }
    Ok(())
}

/// Applies both limits in one transaction, removing the rows that were added first.
/// Spectrograms go before measurements, since they are large and quickly rebuilt.
pub(super) fn enforce(connection: &mut Connection) -> rusqlite::Result<()> {
    let limits = read(connection)?;
    if spectrogram_bytes(connection)? <= limits.spectrogram_bytes
        && database_size(connection)?.used_bytes <= limits.total_bytes
    {
        return Ok(());
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let excess = spectrogram_bytes(&transaction)?.saturating_sub(limits.spectrogram_bytes);
    let mut spectrograms = remove_oldest_spectrograms(&transaction, excess)?;
    let mut files = 0;
    if database_size(&transaction)?.used_bytes > limits.total_bytes {
        let target = limits.total_bytes - limits.total_bytes / TOTAL_LIMIT_MARGIN_DIVISOR;
        let excess = database_size(&transaction)?.used_bytes.saturating_sub(target);
        spectrograms += remove_oldest_spectrograms(&transaction, excess)?;
        while database_size(&transaction)?.used_bytes > target {
            let removed = remove_oldest_files(&transaction)?;
            if removed == 0 {
                break;
            }
            files += removed;
        }
    }
    transaction.commit()?;
    if spectrograms > 0 || files > 0 {
        tracing::info!("Removed {spectrograms} spectrograms and {files} files from the cache to keep its size limits");
    }
    Ok(())
}

/// Returns the payload bytes of all spectrograms.
/// SQLite reads the length of a blob from its row header, so this never loads the payloads.
fn spectrogram_bytes(connection: &Connection) -> rusqlite::Result<u64> {
    connection
        .prepare_cached("SELECT COALESCE(SUM(length(spectrogram_data)), 0) FROM spectrogram_cache")?
        .query_row([], |row| row.get::<_, i64>(0))
        .map(i64::unsigned_abs)
}

/// Removes the spectrograms stored first until at least the given number of payload bytes is gone.
fn remove_oldest_spectrograms(connection: &Connection, excess: u64) -> rusqlite::Result<usize> {
    if excess == 0 {
        return Ok(0);
    }
    let mut last_row = None;
    let mut freed = 0;
    {
        let mut statement = connection
            .prepare_cached("SELECT rowid, length(spectrogram_data) FROM spectrogram_cache ORDER BY rowid")?;
        let mut rows = statement.query([])?;
        while freed < excess
            && let Some(row) = rows.next()?
        {
            last_row = Some(row.get::<_, i64>(0)?);
            freed += row.get::<_, i64>(1)?.unsigned_abs();
        }
    }
    let Some(last_row) = last_row else {
        return Ok(0);
    };
    connection
        .prepare_cached("DELETE FROM spectrogram_cache WHERE rowid <= ?1")?
        .execute([last_row])
}

/// Removes one batch of the files analyzed first from every table, keeping those with a custom gain.
/// The paths stay inside SQLite, because JUCE can store one that is not valid UTF-8 and cannot be read as text.
fn remove_oldest_files(connection: &Connection) -> rusqlite::Result<usize> {
    let rows: Vec<i64> = connection
        .prepare_cached(
            "SELECT rowid FROM file_analysis WHERE has_custom_gain = 0 AND typeof(file_path) = 'text'
            ORDER BY rowid LIMIT ?1",
        )?
        .query_map([EVICTION_BATCH_ROWS], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for row in &rows {
        // The row that holds the path goes last, since the other tables are matched through it.
        for query in [
            "DELETE FROM serato_tag_cache WHERE file_path = (SELECT file_path FROM file_analysis WHERE rowid = ?1)",
            "DELETE FROM rust_waveform_cache WHERE file_path = (SELECT file_path FROM file_analysis WHERE rowid = ?1)",
            "DELETE FROM spectrogram_cache WHERE file_path = (SELECT file_path FROM file_analysis WHERE rowid = ?1)",
            "DELETE FROM file_analysis WHERE rowid = ?1",
        ] {
            connection.prepare_cached(query)?.execute([row])?;
        }
    }
    Ok(rows.len())
}

/// Removes one batch of uncompressed spectrograms, which earlier versions stored for every analyzed file.
/// Revisions newer than this one are left alone.
fn remove_obsolete_spectrograms(connection: &Connection) -> rusqlite::Result<usize> {
    connection
        .prepare_cached(
            "DELETE FROM spectrogram_cache WHERE rowid IN (
                SELECT rowid FROM spectrogram_cache WHERE serialization_version < ?1 LIMIT ?2)",
        )?
        .execute(params![SERIALIZATION_VERSION, OBSOLETE_BATCH_ROWS])
}

/// Reads the page counts, which also see the pages freed by the current transaction.
fn database_size(connection: &Connection) -> rusqlite::Result<DatabaseSize> {
    let value = |sql: &str| {
        connection
            .prepare_cached(sql)?
            .query_row([], |row| row.get::<_, i64>(0))
            .map(i64::unsigned_abs)
    };
    let page_bytes = value("PRAGMA page_size")?;
    let unused_bytes = value("PRAGMA freelist_count")? * page_bytes;
    Ok(DatabaseSize {
        used_bytes: (value("PRAGMA page_count")? * page_bytes).saturating_sub(unused_bytes),
        unused_bytes,
    })
}

/// Rewrites the database without its unused pages.
/// The checkpoint then shrinks the file, and empties the write-ahead log that held the whole copy.
fn compact(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch("VACUUM")?;
    connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
}
