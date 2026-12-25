//! One cache key for every spelling of a file name that the file system takes for the same,
//! and the merge of rows that were stored before under another one.

use std::path::Path;

use rusqlite::{Connection, params};
use tempfile::TempDir;

use super::path_key;
use super::path_spelling::{composed, merge_path_spellings};
use crate::test_helpers::{analyze_fixture_copy, temporary_cache, temporary_cache_path};

/// A name whose accented letter is one character.
const COMPOSED: &str = "/music/Caf\u{e9}.wav";
/// The same name with the accent as a character of its own.
const DECOMPOSED: &str = "/music/Cafe\u{301}.wav";

/// The row of one path before a merge.
struct Row {
    path: &'static str,
    modified_time_ms: i64,
    updated_at_ms: i64,
    custom_gain_db: Option<f64>,
}

/// The row of one path after a merge.
#[derive(Debug, PartialEq)]
struct MergedRow {
    path: String,
    modified_time_ms: i64,
    custom_gain_db: Option<f64>,
}

impl MergedRow {
    /// Describes the only row that is left, which has the composed name.
    fn composed(modified_time_ms: i64, custom_gain_db: Option<f64>) -> Self {
        Self {
            path: COMPOSED.to_owned(),
            modified_time_ms,
            custom_gain_db,
        }
    }
}

/// Fills the cache tables with the rows, merges their paths, and returns the rows that are left.
fn merged(rows: &[Row]) -> Vec<MergedRow> {
    let directory = TempDir::new().expect("temporary directory");
    let cache = temporary_cache(&directory);
    let record = analyze_fixture_copy(&directory, "sine_mono_24000_16.wav");
    cache.store_analysis(&record).expect("measurements");
    let connection = Connection::open(temporary_cache_path(&directory)).expect("independent connection");
    connection
        .execute_batch(
            "CREATE TEMP TABLE template AS SELECT * FROM file_analysis;
             DELETE FROM file_analysis; DELETE FROM rust_waveform_cache;",
        )
        .expect("template row");
    for row in rows {
        connection
            .execute(
                "UPDATE template SET file_path = ?1, modified_time_ms = ?2, updated_at_ms = ?3,
                    custom_gain_db = ?4, has_custom_gain = ?5",
                params![
                    row.path,
                    row.modified_time_ms,
                    row.updated_at_ms,
                    row.custom_gain_db.unwrap_or_default(),
                    row.custom_gain_db.is_some()
                ],
            )
            .and_then(|_| connection.execute("INSERT INTO file_analysis SELECT * FROM template", []))
            .and_then(|_| {
                connection.execute(
                    "INSERT INTO rust_waveform_cache VALUES (?1, 1, ?2, 1, 1, 1, 1, x'00')",
                    params![row.path, row.modified_time_ms],
                )
            })
            .expect("row");
    }
    merge_path_spellings(&connection, composed).expect("merge");
    merge_path_spellings(&connection, composed).expect("nothing left to merge");
    let waveforms: Vec<String> = connection
        .prepare("SELECT file_path FROM rust_waveform_cache")
        .and_then(|mut statement| statement.query_map([], |row| row.get(0))?.collect())
        .expect("waveforms");
    assert_eq!(waveforms, [COMPOSED]);
    connection
        .prepare(
            "SELECT file_path, modified_time_ms, CASE has_custom_gain WHEN 1 THEN custom_gain_db END
             FROM file_analysis",
        )
        .and_then(|mut statement| {
            statement
                .query_map([], |row| {
                    Ok(MergedRow {
                        path: row.get(0)?,
                        modified_time_ms: row.get(1)?,
                        custom_gain_db: row.get(2)?,
                    })
                })?
                .collect()
        })
        .expect("measurements")
}

/// The macOS file systems take both spellings for one name, and the others keep them apart.
#[test]
fn composed_and_decomposed_names_have_one_key_on_macos() {
    assert_eq!(composed(DECOMPOSED), COMPOSED);
    assert_eq!(composed(COMPOSED), COMPOSED);
    assert_eq!(path_key(Path::new(COMPOSED)), COMPOSED);
    assert_eq!(path_key(Path::new(DECOMPOSED)) == COMPOSED, cfg!(target_os = "macos"));
}

/// A row that is the only one of its file moves to the composed name with everything in it.
#[test]
fn a_single_row_moves_to_the_composed_name() {
    let row = Row {
        path: DECOMPOSED,
        modified_time_ms: 1,
        updated_at_ms: 1,
        custom_gain_db: Some(-2.5),
    };
    assert_eq!(merged(&[row]), [MergedRow::composed(1, Some(-2.5))]);
}

/// Each application stored the same version of the file under its own spelling, and the user set a gain in one.
#[test]
fn a_gain_of_either_row_survives_for_the_same_version() {
    for (decomposed_gain, composed_gain, decomposed_updated_at_ms, expected) in [
        (Some(-2.5), None, 1, -2.5),
        (None, Some(4.0), 9, 4.0),
        (Some(-2.5), Some(4.0), 1, 4.0),
        (Some(-2.5), Some(4.0), 9, -2.5),
    ] {
        let rows = [
            Row {
                path: DECOMPOSED,
                modified_time_ms: 1,
                updated_at_ms: decomposed_updated_at_ms,
                custom_gain_db: decomposed_gain,
            },
            Row {
                path: COMPOSED,
                modified_time_ms: 1,
                updated_at_ms: 5,
                custom_gain_db: composed_gain,
            },
        ];
        assert_eq!(merged(&rows), [MergedRow::composed(1, Some(expected))]);
    }
}

/// A gain belongs to one version of a file, so the newer row wins as it is when the versions differ.
#[test]
fn the_newer_row_wins_when_the_versions_differ() {
    for (decomposed_updated_at_ms, expected) in [
        (1, MergedRow::composed(2, None)),
        (9, MergedRow::composed(1, Some(-2.5))),
    ] {
        let rows = [
            Row {
                path: DECOMPOSED,
                modified_time_ms: 1,
                updated_at_ms: decomposed_updated_at_ms,
                custom_gain_db: Some(-2.5),
            },
            Row {
                path: COMPOSED,
                modified_time_ms: 2,
                updated_at_ms: 5,
                custom_gain_db: None,
            },
        ];
        assert_eq!(merged(&rows), [expected]);
    }
}
