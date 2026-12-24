//! Shared-schema adoption, simultaneous initialization, and platform cache-location contracts.

use std::sync::{Arc, Barrier};

use rusqlite::{Connection, params};
use tempfile::TempDir;

use super::{ANALYSIS_VERSION, AnalysisCache, default_database_path};
use crate::record::{MeasurementProducer, same_custom_gain};
use crate::tags::SeratoOverviewState;
use crate::test_helpers::{analyze_fixture_copy, temporary_cache, temporary_cache_path, update_cached_measurements};

/// Refills legacy measurements for source statistics without losing persisted gain or independent tag outcomes.
#[test]
fn current_cpp_schema_migrates_only_known_successes_and_preserves_gain_and_tags() {
    let directory = TempDir::new().expect("temporary directory");
    let record = analyze_fixture_copy(&directory, "sine_mono_24000_16.wav");
    let database = temporary_cache_path(&directory);
    {
        let cache = temporary_cache(&directory);
        cache.store_analysis(&record).expect("seed");
        cache.store_custom_gain_for_record(&record, Some(3.0)).expect("gain");
        cache
            .store_serato_overview(&record.path, &SeratoOverviewState::Absent)
            .expect("tags");
    }
    Connection::open(&database)
        .expect("connection")
        .execute_batch(
            "ALTER TABLE file_analysis DROP COLUMN analysis_producer; UPDATE file_analysis SET analysis_version = 12;",
        )
        .expect("known C++ v12 schema");
    let cache = AnalysisCache::with_path(&database);
    assert!(cache.get_analysis(&record.path).is_none());
    cache.store_analysis(&record).expect("refill source statistics");
    let cached = cache.get_analysis(&record.path).expect("refilled measurements");
    assert_eq!(cached.measurement_producer, MeasurementProducer::Rust);
    assert!(same_custom_gain(cached.custom_gain_db, Some(3.0)));
    assert_eq!(
        cache.get_serato_overview(&record.path),
        Some(SeratoOverviewState::Absent)
    );
    assert_eq!(ANALYSIS_VERSION, 17);
    cache.open().expect("idempotent migration");
}

/// Invalidates old AAC reconstruction and its native previews while preserving same-identity gains and tag outcomes.
#[test]
fn old_rust_aac_previews_are_invalidated_without_losing_gain_or_tags() {
    for (gain, producer) in [(Some(3.0), "rust"), (None, "cpp")] {
        let directory = TempDir::new().expect("temporary directory");
        let record = analyze_fixture_copy(&directory, test_fixtures::AAC_FIXTURE);
        let database = temporary_cache_path(&directory);
        {
            let cache = temporary_cache(&directory);
            cache.store_analysis(&record).expect("seed AAC");
            cache.store_custom_gain_for_record(&record, gain).expect("gain");
            cache
                .store_serato_overview(&record.path, &SeratoOverviewState::Absent)
                .expect("tags");
            assert!(cache.get_waveform(&record.path).is_some());
        }
        let connection = Connection::open(&database).expect("connection");
        connection
            .execute_batch(
                "UPDATE file_analysis SET analysis_version = 15;
             INSERT INTO spectrogram_cache SELECT file_path, 1, 1, file_size, modified_time_ms,
                 sample_rate, channels, length_in_samples, 'rust', x'010203' FROM file_analysis;",
            )
            .expect("old decoder artifacts");
        connection
            .execute("UPDATE file_analysis SET analysis_producer = ?1", [producer])
            .expect("measurement producer");
        let cache = AnalysisCache::with_path(&database);
        assert!(cache.get_analysis(&record.path).is_none());
        assert!(cache.get_waveform(&record.path).is_none());
        let previews: i64 = connection
            .query_row("SELECT COUNT(*) FROM spectrogram_cache", [], |row| row.get(0))
            .expect("spectrogram count");
        assert_eq!(previews, 0);
        assert_eq!(
            cache.get_serato_overview(&record.path),
            Some(SeratoOverviewState::Absent)
        );
        cache.store_analysis(&record).expect("native refill");
        let loaded = cache.get_analysis(&record.path).expect("refilled");
        assert!(same_custom_gain(loaded.custom_gain_db, gain));
        assert!(cache.get_waveform(&record.path).is_some());
        cache.open().expect("idempotent");
        assert!(cache.get_waveform(&record.path).is_some());
    }
}

/// Refills measurements of the previous decoders with their gains.
/// Only the C++ previews of FLAC files are dropped, whose geometry stayed the same when frames were missing.
#[test]
fn old_cpp_flac_previews_are_invalidated_without_losing_gain_or_other_previews() {
    for (fixture, gain, dropped) in [
        ("sine_stereo_44100_16.flac", Some(3.0), true),
        ("sine_stereo_44100_16.flac", None, true),
        ("sine_stereo_44100_16.wav", Some(3.0), false),
        ("sine_stereo_44100_16.wav", None, false),
    ] {
        let directory = TempDir::new().expect("temporary directory");
        let record = analyze_fixture_copy(&directory, fixture);
        let database = temporary_cache_path(&directory);
        {
            let cache = temporary_cache(&directory);
            cache.store_analysis(&record).expect("seed");
            cache.store_custom_gain_for_record(&record, gain).expect("gain");
        }
        let connection = Connection::open(&database).expect("connection");
        connection
            .execute_batch(
                "UPDATE file_analysis SET analysis_version = 16, analysis_producer = 'cpp', waveform_data = x'010203';
                 DELETE FROM spectrogram_cache;
                 INSERT INTO spectrogram_cache SELECT file_path, 1, 1, file_size, modified_time_ms,
                     sample_rate, channels, length_in_samples, 'cpp', x'010203' FROM file_analysis;
                 INSERT INTO spectrogram_cache SELECT file_path, 2, 1, file_size, modified_time_ms,
                     sample_rate, channels, length_in_samples, 'rust', x'010203' FROM file_analysis;",
            )
            .expect("old decoder artifacts");
        let count = |sql: &str| -> i64 { connection.query_row(sql, [], |row| row.get(0)).expect("count") };
        let kept = i64::from(!dropped);
        let cache = AnalysisCache::with_path(&database);
        assert!(cache.get_analysis(&record.path).is_none(), "{fixture}");
        assert_eq!(
            count("SELECT COUNT(waveform_data) FROM file_analysis"),
            kept,
            "{fixture}"
        );
        assert_eq!(
            count("SELECT COUNT(*) FROM spectrogram_cache WHERE producer = 'cpp'"),
            kept,
            "{fixture}"
        );
        assert_eq!(
            count("SELECT COUNT(*) FROM spectrogram_cache WHERE producer = 'rust'"),
            1
        );
        assert_eq!(count("SELECT COUNT(*) FROM rust_waveform_cache"), 1, "{fixture}");
        cache.store_analysis(&record).expect("refill");
        let refilled = cache.get_analysis(&record.path).expect("refilled");
        assert!(same_custom_gain(refilled.custom_gain_db, gain), "{fixture}");
        assert!(cache.get_waveform(&record.path).is_some(), "{fixture}");
    }
}

/// Invalidates rows whose schema cannot prove their origin even when their version claims compatibility.
#[test]
fn unproven_schema_cannot_adopt_forged_current_or_v12_rows() {
    for version in [12, 13] {
        let directory = TempDir::new().expect("temporary directory");
        let record = analyze_fixture_copy(&directory, "sine_mono_24000_16.wav");
        let database = temporary_cache_path(&directory);
        temporary_cache(&directory).store_analysis(&record).expect("seed");
        let connection = Connection::open(&database).expect("connection");
        connection
            .execute_batch(
                "ALTER TABLE file_analysis DROP COLUMN analysis_producer;
             ALTER TABLE file_analysis DROP COLUMN has_custom_gain;",
            )
            .expect("unproven schema");
        connection
            .execute("UPDATE file_analysis SET analysis_version = ?1", [version])
            .expect("unknown origin");
        let cache = AnalysisCache::with_path(&database);
        assert!(cache.get_analysis(&record.path).is_none());
        cache.store_analysis(&record).expect("native refill");
        assert_eq!(
            cache
                .get_analysis(&record.path)
                .expect("native hit")
                .measurement_producer,
            MeasurementProducer::Rust
        );
    }
}

/// Serializes simultaneous schema creation so a failed initial attempt remains safely retryable.
#[test]
fn concurrent_initialization_is_atomic_and_retryable() {
    let directory = TempDir::new().expect("temporary directory");
    let database = temporary_cache_path(&directory);
    let barrier = Arc::new(Barrier::new(2));
    std::thread::scope(|scope| {
        for _ in 0..2 {
            let barrier = Arc::clone(&barrier);
            let database = &database;
            scope.spawn(move || {
                let cache = AnalysisCache::with_path(database);
                barrier.wait();
                if cache.open().is_err() {
                    cache.open().expect("retry succeeds without partial migration");
                }
            });
        }
    });
    let connection = Connection::open(&database).expect("connection");
    let producers: i64 = connection
        .query_row(
            "SELECT count(*) FROM pragma_table_info('file_analysis') WHERE name = ?1",
            params!["analysis_producer"],
            |row| row.get(0),
        )
        .expect("schema ready");
    assert_eq!(producers, 1);
}

/// Invalidates explicitly identified legacy rows consistently with the other application's migration.
#[test]
fn explicit_cpp_origin_v12_migration_agrees_with_cpp_initialization() {
    let directory = TempDir::new().expect("temporary directory");
    let record = analyze_fixture_copy(&directory, "sine_mono_24000_16.wav");
    {
        let cache = temporary_cache(&directory);
        cache.store_analysis(&record).expect("seed");
    }
    update_cached_measurements(&directory, "analysis_version = 12, analysis_producer = 'cpp'");
    let cache = AnalysisCache::with_path(temporary_cache_path(&directory));
    assert!(cache.get_analysis(&record.path).is_none());
    cache.store_analysis(&record).expect("native refill");
    assert_eq!(
        cache
            .get_analysis(&record.path)
            .expect("current contract")
            .measurement_producer,
        MeasurementProducer::Rust
    );
}

/// Shares measurements at the platform cache path while keeping Rust settings in their own directory.
#[test]
fn default_cache_location_does_not_move_settings() {
    assert!(crate::cache::data_directory().ends_with("AudioBatch-rs"));
    assert!(default_database_path().ends_with("AudioBatch/analysis.db"));
    #[cfg(target_os = "macos")]
    assert_eq!(
        default_database_path(),
        dirs::home_dir().expect("home").join("Library/AudioBatch/analysis.db")
    );
    #[cfg(target_os = "windows")]
    assert_eq!(
        default_database_path(),
        dirs::config_dir()
            .expect("roaming app data")
            .join("AudioBatch/analysis.db")
    );
}
