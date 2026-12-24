//! Entry points for the cargo-fuzz targets in `fuzz` that reach the private readers of this crate.
//!
//! The module only exists with the `fuzzing` feature and is hidden from the documentation,
//! so the readers keep their narrow visibility in every other build.
//! Each entry point takes arbitrary bytes, never touches the file system, and panics when an invariant breaks.

use std::io::Cursor;

use lofty::prelude::Accessor as _;

use crate::aiff_chunks::{append_chunks, read_descriptive_chunks};
use crate::tags::{ordered_geob_objects, parse_serato_objects, read_raw_id3_from, salvage_frames};

/// Selector bit that reads the input as an MP3 stream instead of a WAV or AIFF one.
const MPEG_BIT: u8 = 0x01;

/// Frame ids that the salvage check gives the arbitrary frame, none of them the title or artist frame it checks.
const SALVAGE_FRAME_IDS: [[u8; 4]; 6] = [*b"TXXX", *b"APIC", *b"GEOB", *b"COMM", *b"PRIV", *b"TALB"];

/// Largest frame body the checks build, well inside the 28-bit syncsafe size of an `ID3v2.4` frame.
const MAXIMUM_FRAME_BODY_BYTES: usize = 1 << 20;

/// Title of the frame that a rejected neighbour must not remove.
const TITLE: &str = "Fuzz Title";

/// Artist of the frame that a rejected neighbour must not remove.
const ARTIST: &str = "Fuzz Artist";

/// A valid Serato Autotags payload, whose parsed kind an unrelated GEOB must not change.
const AUTOTAGS_PAYLOAD: &[u8] = b"\x01\x01128.00\x00-3.257\x000.000\x00";

/// Collects the descriptive chunks of arbitrary bytes and appends them to an empty AIFF file.
///
/// The collected chunks are never larger than their source,
/// and the written file covers them with its size and reads back with the same chunks.
///
/// # Panics
///
/// Panics when a read or write in memory fails or the chunks change.
pub fn aiff_chunks(input: &[u8]) {
    let chunks = read_descriptive_chunks(&mut Cursor::new(input)).expect("memory is readable");
    assert!(
        chunks.len() <= input.len() + 1,
        "more bytes than the source and its padding"
    );
    let mut output = Cursor::new(b"FORM\0\0\0\x04AIFF".to_vec());
    append_chunks(&mut output, &chunks).expect("the chunks fit into a file");
    let read = read_descriptive_chunks(&mut output).expect("memory is readable");
    assert_eq!(read, chunks, "the copied chunks changed");
}

/// Reads arbitrary bytes as the ordered GEOB read and the frame salvage do,
/// then checks two invariants on `ID3v2.4` tags built around the same bytes.
///
/// The first byte chooses the container and the id and flags of the arbitrary frame.
/// An unrelated GEOB frame, whose body is the remaining bytes, never changes the Serato data read next to it,
/// and an arbitrary frame that lofty rejects never removes the title and artist frames around it.
///
/// # Panics
///
/// Panics when an unrelated GEOB changes the Serato data or a rejected frame removes another frame.
pub fn geob_frames(input: &[u8]) {
    let Some((&selector, rest)) = input.split_first() else {
        return;
    };
    if let Ok(Some(raw)) = read_raw_id3_from(&mut Cursor::new(rest), rest.len() as u64, selector & MPEG_BIT != 0) {
        let _ = ordered_geob_objects(&raw);
        let _ = salvage_frames(&raw, true);
    }
    if rest.len() > MAXIMUM_FRAME_BODY_BYTES {
        return;
    }
    check_unrelated_geob(rest);
    check_salvage(selector, rest);
}

/// Requires a GEOB frame that reads as no Serato data on its own to leave the Serato data unchanged,
/// before or after the Serato frame.
fn check_unrelated_geob(body: &[u8]) {
    let serato = frame(*b"GEOB", 0, &geob_body("Serato Autotags", AUTOTAGS_PAYLOAD));
    let unrelated = frame(*b"GEOB", 0, body);
    let read = |frames: &[&[u8]]| {
        let tag = id3v24_tag(frames);
        let raw = read_raw_id3_from(&mut Cursor::new(&tag), tag.len() as u64, true)
            .expect("a built tag frames")
            .expect("a built tag is found");
        ordered_geob_objects(&raw).map(|objects| parse_serato_objects(&objects))
    };
    let expected = read(&[&serato]).expect("the Serato frame decodes");
    assert!(expected.is_some(), "the Serato frame parses");
    // A body that decodes to Serato data of its own may change the data, and one lofty rejects fails the read.
    if !matches!(read(&[&unrelated]), Ok(None)) {
        return;
    }
    for frames in [[&unrelated[..], &serato[..]], [&serato[..], &unrelated[..]]] {
        assert_eq!(
            read(&frames).ok(),
            Some(expected.clone()),
            "an unrelated GEOB frame changed the Serato data"
        );
    }
}

/// Requires the salvage to keep the title and artist frames around an arbitrary frame that lofty may reject.
fn check_salvage(selector: u8, body: &[u8]) {
    let id = SALVAGE_FRAME_IDS
        .get(usize::from(selector >> 1) % SALVAGE_FRAME_IDS.len())
        .copied()
        .unwrap_or(*b"TXXX");
    let format_flags = selector & 0xf0;
    let title = frame(*b"TIT2", 0, &text_body(TITLE));
    let arbitrary = frame(id, format_flags, body);
    let artist = frame(*b"TPE1", 0, &text_body(ARTIST));
    let tag = id3v24_tag(&[&title, &arbitrary, &artist]);
    let raw = read_raw_id3_from(&mut Cursor::new(&tag), tag.len() as u64, true)
        .expect("a built tag frames")
        .expect("a built tag is found");
    let salvaged = salvage_frames(&raw, true);
    assert_eq!(
        salvaged.title().as_deref(),
        Some(TITLE),
        "a rejected frame removed the title"
    );
    assert_eq!(
        salvaged.artist().as_deref(),
        Some(ARTIST),
        "a rejected frame removed the artist"
    );
}

/// Builds the body of a GEOB frame in ISO-8859-1 with the given description and object data.
fn geob_body(description: &str, data: &[u8]) -> Vec<u8> {
    let mut body = vec![0];
    body.extend_from_slice(b"application/octet-stream\0\0");
    body.extend_from_slice(description.as_bytes());
    body.push(0);
    body.extend_from_slice(data);
    body
}

/// Builds the body of a text frame in UTF-8.
fn text_body(text: &str) -> Vec<u8> {
    let mut body = vec![3];
    body.extend_from_slice(text.as_bytes());
    body
}

/// Builds an `ID3v2.4` frame with the given id, format flags, and body.
fn frame(id: [u8; 4], format_flags: u8, body: &[u8]) -> Vec<u8> {
    let mut bytes = id.to_vec();
    bytes.extend_from_slice(&syncsafe(body.len()));
    bytes.extend_from_slice(&[0, format_flags]);
    bytes.extend_from_slice(body);
    bytes
}

/// Builds a complete `ID3v2.4` tag from frames, as found at the start of an MP3 stream.
fn id3v24_tag(frames: &[&[u8]]) -> Vec<u8> {
    let body: Vec<u8> = frames.concat();
    let mut tag = b"ID3\x04\x00\x00".to_vec();
    tag.extend_from_slice(&syncsafe(body.len()));
    tag.extend_from_slice(&body);
    tag
}

/// Encodes a size below 2^28 as four syncsafe bytes.
fn syncsafe(size: usize) -> [u8; 4] {
    let size = u32::try_from(size).expect("a bounded frame size");
    [21, 14, 7, 0].map(|shift| ((size >> shift) & 0x7f) as u8)
}
