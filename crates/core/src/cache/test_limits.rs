//! Size limits of the shared cache: stored choices, eviction order, protected gains, and returned disk space.

use std::path::PathBuf;

use rusqlite::{Connection, params};
use tempfile::TempDir;

use super::test_spectrogram::{artifact, artifact_count};
use super::{AnalysisCache, CacheLimits};
use crate::record::AnalysisRecord;
use crate::test_helpers::{ready_fixture_copy, temporary_cache, temporary_cache_path};

/// A limit that no test database reaches.
const UNLIMITED: u64 = u64::MAX;

/// Stores the measurements of copies of one fixture, in the order of their names.
fn stored_records(directory: &TempDir, cache: &AnalysisCache, count: usize) -> Vec<AnalysisRecord> {
    (0..count)
        .map(|index| {
            let record = ready_fixture_copy(directory, "sine_mono_24000_16.wav", &format!("{index:03}.wav"));
            cache.store_analysis(&record).expect("measurements");
            record
        })
        .collect()
}

/// Returns the paths with a cached spectrogram, in the order of the records.
fn cached_spectrograms(cache: &AnalysisCache, records: &[AnalysisRecord]) -> Vec<PathBuf> {
    records
        .iter()
        .filter(|record| cache.get_spectrogram(&record.path).is_some())
        .map(|record| record.path.clone())
        .collect()
}

/// An untouched database uses the defaults, and both applications read a stored choice at their next access.
#[test]
fn limits_default_persist_and_ignore_invalid_values() {
    let directory = TempDir::new().expect("temporary directory");
    let cache = temporary_cache(&directory);
    let defaults = CacheLimits::default();
    assert_eq!(defaults, CacheLimits::new(1 << 30, 5 << 30));
    assert!(CacheLimits::SPECTROGRAM_CHOICES.contains(&defaults.spectrogram_bytes));
    assert!(CacheLimits::TOTAL_CHOICES.contains(&defaults.total_bytes));
    assert_eq!(cache.limits().expect("default limits"), defaults);
    let chosen = CacheLimits::new(0, 2 << 30);
    cache.set_limits(chosen).expect("stores limits");
    let other = AnalysisCache::with_path(temporary_cache_path(&directory));
    assert_eq!(other.limits().expect("shared limits"), chosen);
    let connection = Connection::open(temporary_cache_path(&directory)).expect("independent connection");
    for value in ["-1", "'text'", "1.5"] {
        connection
            .execute_batch(&format!("UPDATE cache_settings SET value = {value}"))
            .expect("invalid limits");
        assert_eq!(cache.limits().expect("fallback limits"), defaults, "{value}");
    }
}

/// Labels use whole binary units and name the disabled choice.
#[test]
fn labels_name_every_choice() {
    assert_eq!(
        CacheLimits::SPECTROGRAM_CHOICES.map(CacheLimits::label),
        ["Off", "256 MB", "512 MB", "1 GB", "2 GB", "5 GB", "10 GB"]
    );
    assert_eq!(
        CacheLimits::TOTAL_CHOICES.map(CacheLimits::label),
        ["1 GB", "2 GB", "5 GB", "10 GB", "20 GB", "50 GB"]
    );
}

/// A new spectrogram takes the place of the one stored first, and storing one again makes it the newest.
#[test]
fn spectrogram_limit_removes_the_oldest_stored_artifacts() {
    let directory = TempDir::new().expect("temporary directory");
    let cache = temporary_cache(&directory);
    let records = stored_records(&directory, &cache, 3);
    let size = artifact(&records[0]).to_bytes().len() as u64;
    cache
        .set_limits(CacheLimits::new(2 * size, UNLIMITED))
        .expect("room for two artifacts");
    for index in [0, 1, 0, 2] {
        let record = &records[index];
        assert!(cache.store_spectrogram(record, &artifact(record)).expect("artifact"));
    }
    assert_eq!(
        cached_spectrograms(&cache, &records),
        [records[0].path.clone(), records[2].path.clone()]
    );
    assert!(records.iter().all(|record| cache.get_analysis(&record.path).is_some()));
}

/// Turning spectrogram storage off refuses new artifacts, and maintenance removes the stored ones.
#[test]
fn zero_spectrogram_limit_stores_nothing_and_clears_existing_artifacts() {
    let directory = TempDir::new().expect("temporary directory");
    let cache = temporary_cache(&directory);
    let records = stored_records(&directory, &cache, 2);
    assert!(
        cache
            .store_spectrogram(&records[0], &artifact(&records[0]))
            .expect("artifact")
    );
    cache.set_limits(CacheLimits::new(0, UNLIMITED)).expect("off");
    assert!(
        !cache
            .store_spectrogram(&records[1], &artifact(&records[1]))
            .expect("refused artifact")
    );
    cache.maintain(&|| false).expect("maintenance");
    assert_eq!(cached_spectrograms(&cache, &records), [] as [PathBuf; 0]);
    assert!(cache.get_analysis(&records[0].path).is_some());
}

/// The total limit removes the files analyzed first with their previews, but never a gain set by the user.
#[test]
fn total_limit_removes_oldest_files_and_keeps_custom_gains() {
    let directory = TempDir::new().expect("temporary directory");
    let cache = temporary_cache(&directory);
    let records = stored_records(&directory, &cache, 2);
    cache
        .store_custom_gain_for_record(&records[0], Some(-2.5))
        .expect("custom gain");
    assert!(
        cache
            .store_spectrogram(&records[1], &artifact(&records[1]))
            .expect("artifact")
    );
    cache.set_limits(CacheLimits::new(UNLIMITED, 1)).expect("tiny total");
    cache.maintain(&|| false).expect("maintenance");
    let kept = cache.get_analysis(&records[0].path).expect("file with a gain");
    assert_eq!(kept.custom_gain_db, Some(-2.5));
    assert!(cache.get_analysis(&records[1].path).is_none());
    assert!(cache.get_waveform(&records[1].path).is_none());
    assert_eq!(cached_spectrograms(&cache, &records), [] as [PathBuf; 0]);
    let new = stored_records(&directory, &cache, 3).pop().expect("later file");
    assert!(
        cache.get_analysis(&new.path).is_none(),
        "storing measurements applies the total limit too"
    );
}

/// JUCE stores a Windows name with half of a surrogate pair as bytes that are not valid UTF-8.
/// The total limit removes such rows from every table like any other.
#[test]
fn total_limit_removes_rows_whose_path_is_not_utf8() {
    let directory = TempDir::new().expect("temporary directory");
    let cache = temporary_cache(&directory);
    let record = stored_records(&directory, &cache, 1).remove(0);
    assert!(cache.store_spectrogram(&record, &artifact(&record)).expect("artifact"));
    let connection = Connection::open(temporary_cache_path(&directory)).expect("independent connection");
    let tables = ["file_analysis", "rust_waveform_cache", "spectrogram_cache"];
    for table in tables {
        let moved = connection
            .execute(
                &format!("UPDATE {table} SET file_path = CAST(x'433A5CEDB2802E776176' AS TEXT)"),
                [],
            )
            .expect("path with an encoded surrogate");
        assert_eq!(moved, 1, "{table}");
    }
    cache.set_limits(CacheLimits::new(UNLIMITED, 1)).expect("tiny total");
    cache.maintain(&|| false).expect("maintenance");
    for table in tables {
        let rows: i64 = connection
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0))
            .expect("row count");
        assert_eq!(rows, 0, "{table}");
    }
}

/// Removal stops below the limit, so files analyzed last stay cached.
#[test]
fn total_limit_keeps_the_newest_files_that_fit() {
    let directory = TempDir::new().expect("temporary directory");
    let cache = temporary_cache(&directory);
    let source = stored_records(&directory, &cache, 1).remove(0);
    let connection = Connection::open(temporary_cache_path(&directory)).expect("independent connection");
    let columns: Vec<String> = connection
        .prepare("SELECT name FROM pragma_table_info('file_analysis') WHERE name <> 'file_path'")
        .expect("column names")
        .query_map([], |row| row.get(0))
        .expect("column rows")
        .collect::<rusqlite::Result<_>>()
        .expect("columns");
    let columns = columns.join(", ");
    for index in 0..1000 {
        connection
            .execute(
                &format!("INSERT INTO file_analysis (file_path, {columns}) SELECT ?1, {columns} FROM file_analysis WHERE file_path = ?2"),
                params![format!("copy {index:04}"), source.path.to_string_lossy()],
            )
            .expect("synthetic row");
    }
    let pages: i64 = connection
        .query_row("PRAGMA page_count", [], |row| row.get(0))
        .expect("page count");
    let used = pages.unsigned_abs() * 4096;
    cache
        .set_limits(CacheLimits::new(UNLIMITED, used - used / 10))
        .expect("limit below the current size");
    cache.maintain(&|| false).expect("maintenance");
    let (rows, oldest, newest): (i64, String, String) = connection
        .query_row(
            "SELECT COUNT(*), MIN(file_path), MAX(file_path) FROM file_analysis",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("remaining rows");
    assert!((1..1000).contains(&rows), "{rows} rows");
    assert_ne!(oldest, "copy 0000");
    assert_eq!(newest, "copy 0999");
}

/// Maintenance drops the uncompressed artifacts of earlier versions and shrinks the file, but keeps newer revisions.
#[test]
fn maintenance_removes_obsolete_revisions_and_returns_their_space() {
    let directory = TempDir::new().expect("temporary directory");
    let cache = temporary_cache(&directory);
    let record = stored_records(&directory, &cache, 1).remove(0);
    assert!(cache.store_spectrogram(&record, &artifact(&record)).expect("artifact"));
    let path = temporary_cache_path(&directory);
    let connection = Connection::open(&path).expect("independent connection");
    for index in 0..40 {
        connection
            .execute(
                "INSERT INTO spectrogram_cache VALUES (?1, 1, 1, 1, 1, 44100, 2, 1, 'rust', zeroblob(2000000))",
                [format!("old {index}")],
            )
            .expect("artifact of an earlier version");
    }
    connection
        .execute(
            "INSERT INTO spectrogram_cache VALUES ('future', 1, 99, 1, 1, 44100, 2, 1, 'rust', x'01')",
            [],
        )
        .expect("artifact of a later version");
    cache.maintain(&|| true).expect("stopped maintenance");
    assert_eq!(artifact_count(&connection), 42);
    cache.maintain(&|| false).expect("maintenance");
    assert_eq!(artifact_count(&connection), 2);
    assert!(cache.get_spectrogram(&record.path).is_some());
    assert!(cache.get_analysis(&record.path).is_some());
    let size = std::fs::metadata(&path).expect("database").len();
    assert!(size < 4_000_000, "{size} bytes remain");
}
