//! Builders shared by the unit tests of several core modules.
//!
//! They live here rather than in the `test-fixtures` crate, because they call into the core crate,
//! which `test-fixtures` cannot depend on.

use std::fs;
use std::path::{Path, PathBuf};

use crossbeam_channel::{Sender, bounded};
use proptest::test_runner::Config as ProptestConfig;
use rayon::ThreadPool;
use rusqlite::Connection;
use tempfile::TempDir;

use crate::analysis::analyze_file;
use crate::cache::AnalysisCache;
use crate::record::AnalysisRecord;

/// The `ID3v2.4` frame format flag that marks a compressed frame.
pub const ID3_COMPRESSION_FLAG: u8 = 0x08;

/// One raw `ID3v2.4` frame for a hand-built tag, with the frame format flags written as given.
pub struct RawId3Frame<'a> {
    /// Four-character frame id.
    pub id: &'a [u8; 4],
    /// Second flags byte, which holds the format flags such as compression.
    pub format_flags: u8,
    /// Frame body after the header.
    pub body: &'a [u8],
}

/// The property test configuration of the crate, which keeps failures as named unit tests
/// instead of persisted seed files, and honors `PROPTEST_CASES`.
pub fn proptest_config() -> ProptestConfig {
    ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

/// Analyzes a file without cancellation or progress.
pub fn analyze(path: &Path) -> AnalysisRecord {
    analyze_file(path, &|| false, &mut |_| {})
}

/// Copies a fixture into the directory under its own name and analyzes the copy, failed or not.
pub fn analyze_fixture_copy(directory: &TempDir, fixture: &str) -> AnalysisRecord {
    let path = test_fixtures::copy_fixture(directory, fixture, None);
    analyze_file(&path, &|| false, &mut |_| {})
}

/// Copies a fixture into the directory under the given name and analyzes the copy,
/// failing the test when the analysis fails.
pub fn ready_fixture_copy(directory: &TempDir, fixture: &str, copy_name: &str) -> AnalysisRecord {
    let path = test_fixtures::copy_fixture(directory, fixture, Some(copy_name));
    let record = analyze_file(&path, &|| false, &mut |_| {});
    assert!(record.is_ready(), "{}", record.error_message);
    record
}

/// Copies a fixture into the directory under the given name and cuts the copy to `length` bytes,
/// the way an interrupted download or copy leaves a file.
pub fn truncated_fixture_copy(directory: &TempDir, fixture: &str, copy_name: &str, length: u64) -> PathBuf {
    let path = test_fixtures::copy_fixture(directory, fixture, Some(copy_name));
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .and_then(|file| file.set_len(length))
        .expect("truncates the copy");
    path
}

/// Copies a fixture into the directory under the given name and cuts the copy to half its length.
pub fn half_fixture_copy(directory: &TempDir, fixture: &str, copy_name: &str) -> PathBuf {
    let length = fs::metadata(test_fixtures::fixture(fixture))
        .expect("fixture metadata")
        .len();
    truncated_fixture_copy(directory, fixture, copy_name, length / 2)
}

/// Copies a fixture into the directory under the given name
/// and overwrites the middle third of the copy with a fixed pattern of bytes that is not audio data,
/// so the container and the codec meet damaged packets after a valid start.
pub fn scrambled_fixture_copy(directory: &TempDir, fixture: &str, copy_name: &str) -> PathBuf {
    let path = test_fixtures::copy_fixture(directory, fixture, Some(copy_name));
    let mut bytes = fs::read(&path).expect("reads the copy");
    let third = bytes.len() / 3;
    for (index, byte) in bytes.iter_mut().enumerate().skip(third).take(third) {
        *byte = (index * 7919 % 251) as u8;
    }
    fs::write(&path, bytes).expect("writes the copy");
    path
}

/// Opens a cache in a subfolder of the directory, which the cache has to create.
pub fn temporary_cache(directory: &TempDir) -> AnalysisCache {
    let cache = AnalysisCache::with_path(temporary_cache_path(directory));
    cache.open().expect("cache opens");
    cache
}

/// Returns the explicit database path shared by temporary caches and independent test connections.
pub fn temporary_cache_path(directory: &TempDir) -> PathBuf {
    directory.path().join("cache/analysis.db")
}

/// Changes persisted measurements through an independent connection to simulate another cache writer.
pub fn update_cached_measurements(directory: &TempDir, assignments: &str) {
    Connection::open(temporary_cache_path(directory))
        .expect("second connection")
        .execute_batch(&format!("UPDATE file_analysis SET {assignments}"))
        .expect("updates shared row");
}

/// Occupies every worker of the pool until the returned sender is dropped,
/// so jobs queued in the meantime start only once the test lets them.
/// Returns once every worker runs a blocking job.
pub fn block_pool(pool: &ThreadPool) -> Sender<()> {
    let workers = pool.current_num_threads();
    let (release, released) = bounded::<()>(0);
    let (started_sender, started) = bounded(workers);
    for _ in 0..workers {
        let released = released.clone();
        let started_sender = started_sender.clone();
        pool.spawn(move || {
            let _ = started_sender.send(());
            let _ = released.recv();
        });
    }
    for _ in 0..workers {
        started.recv().expect("a worker runs the blocking job");
    }
    release
}

/// Encodes an `ID3v2.4` tag from raw frames without a library, so a test can include frames a writer refuses.
pub fn raw_id3v24_tag(frames: &[RawId3Frame<'_>]) -> Vec<u8> {
    let mut encoded = Vec::new();
    for frame in frames {
        encoded.extend_from_slice(frame.id);
        encoded.extend_from_slice(&syncsafe(frame.body.len()));
        encoded.extend_from_slice(&[0, frame.format_flags]);
        encoded.extend_from_slice(frame.body);
    }
    let mut tag = b"ID3\x04\0\0".to_vec();
    tag.extend_from_slice(&syncsafe(encoded.len()));
    tag.extend_from_slice(&encoded);
    tag
}

/// Encodes an `ID3v2.3` tag from raw frames, whose frame sizes are plain big-endian numbers,
/// so a test can include the frames that `ID3v2.4` dropped.
pub fn raw_id3v23_tag(frames: &[RawId3Frame<'_>]) -> Vec<u8> {
    let mut encoded = Vec::new();
    for frame in frames {
        let length = u32::try_from(frame.body.len()).expect("small test frame");
        encoded.extend_from_slice(frame.id);
        encoded.extend_from_slice(&length.to_be_bytes());
        encoded.extend_from_slice(&[0, frame.format_flags]);
        encoded.extend_from_slice(frame.body);
    }
    let mut tag = b"ID3\x03\0\0".to_vec();
    tag.extend_from_slice(&syncsafe(encoded.len()));
    tag.extend_from_slice(&encoded);
    tag
}

/// Returns the body of a Latin-1 text frame, the encoding every `ID3v2` version reads.
pub fn id3_latin1_text_body(text: &str) -> Vec<u8> {
    let mut body = vec![0];
    body.extend_from_slice(text.as_bytes());
    body
}

/// Returns the body of a UTF-8 `ID3v2.4` text frame.
pub fn id3_text_body(text: &str) -> Vec<u8> {
    let mut body = vec![3];
    body.extend_from_slice(text.as_bytes());
    body
}

/// Copies an MP3 fixture into the directory under the given name, replacing its `ID3v2` tag with the given bytes.
pub fn mp3_with_raw_id3(directory: &TempDir, fixture: &str, copy_name: &str, tag: &[u8]) -> PathBuf {
    let source = fs::read(test_fixtures::fixture(fixture)).expect("reads the fixture");
    let audio_start = if source.starts_with(b"ID3") {
        10 + source[6..10]
            .iter()
            .fold(0, |length, byte| (length << 7) | usize::from(*byte))
    } else {
        0
    };
    let path = directory.path().join(copy_name);
    fs::write(&path, [tag, &source[audio_start..]].concat()).expect("writes the copy");
    path
}

/// Returns a tag holding a title, an artist, and a compressed `TXXX` frame too short for its length indicator,
/// which lofty rejects together with the whole tag in every parsing mode.
pub fn id3_with_undersized_compressed_frame() -> Vec<u8> {
    let title = id3_text_body("Salvaged Title");
    let artist = id3_text_body("Salvaged Artist");
    raw_id3v24_tag(&[
        RawId3Frame {
            id: b"TIT2",
            format_flags: 0,
            body: &title,
        },
        RawId3Frame {
            id: b"TPE1",
            format_flags: 0,
            body: &artist,
        },
        RawId3Frame {
            id: b"TXXX",
            format_flags: ID3_COMPRESSION_FLAG,
            body: &[0],
        },
    ])
}

/// Returns a tag holding a title, a UTF-16 comment, and an artist,
/// where the bytes after the comment text terminator hold a whole title frame of their own.
/// The comment parser stops at the terminator, so a reader
/// that does not skip the rest of the frame reads the hidden title frame in place of the real one.
pub fn id3_with_title_inside_comment() -> Vec<u8> {
    let title = id3_text_body("Real Title");
    let artist = id3_text_body("Real Artist");
    let hidden_title = id3_text_body("Hidden Title");
    let mut comment = b"\x01eng\xfe\xff\0\0\0c\0\0TIT2".to_vec();
    comment.extend_from_slice(&syncsafe(hidden_title.len()));
    comment.extend_from_slice(&[0, 0]);
    comment.extend_from_slice(&hidden_title);
    raw_id3v24_tag(&[
        RawId3Frame {
            id: b"TIT2",
            format_flags: 0,
            body: &title,
        },
        RawId3Frame {
            id: b"COMM",
            format_flags: 0,
            body: &comment,
        },
        RawId3Frame {
            id: b"TPE1",
            format_flags: 0,
            body: &artist,
        },
    ])
}

/// Encodes a size as the four seven-bit bytes of an `ID3v2.4` syncsafe integer.
fn syncsafe(length: usize) -> [u8; 4] {
    let length = u32::try_from(length).expect("small test tag");
    [
        ((length >> 21) & 0x7f) as u8,
        ((length >> 14) & 0x7f) as u8,
        ((length >> 7) & 0x7f) as u8,
        (length & 0x7f) as u8,
    ]
}
