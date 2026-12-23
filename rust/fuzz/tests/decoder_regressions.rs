//! Regression tests for malformed WAV files whose fields overflow the arithmetic of the container reader.
//!
//! The crate builds them with overflow checks, as cargo-fuzz builds the `decode_audio` target,
//! so an unchecked product or shift panics here instead of wrapping silently.
//! Every file must open or fail as an ordinary decoder error.

use audiobatch_core::analysis::analyze_file_catching_panics;
use audiobatch_core::decode::{AudioFileDecoder, DecodeError};
use audiobatch_core::record::{AnalysisError, AnalysisStatus};

/// Committed `decode_audio` inputs whose frame width overflows 16 bits, including their extension selector.
const OVERFLOWING_INPUTS: [&[u8]; 2] = [
    include_bytes!("../corpus/decode_audio/wav-block-align-overflow"),
    include_bytes!("../corpus/decode_audio/wav-block-align-overflow-short"),
];

/// Writes the file to a temporary folder and opens it with the production decoder.
fn open(file: &[u8]) -> Result<AudioFileDecoder, DecodeError> {
    let directory = tempfile::tempdir().expect("temporary folder");
    let path = directory.path().join("input.wav");
    std::fs::write(&path, file).expect("writes the input");
    AudioFileDecoder::open(&path)
}

/// Requires the file to be rejected as unsupported audio.
fn assert_unsupported(file: &[u8]) {
    let error = open(file).err().expect("malformed input is rejected");
    assert_eq!(error.analysis_kind(), AnalysisError::Unsupported);
}

/// Returns the file of a fuzz input, without the byte that selects its extension.
fn input_file(input: &[u8]) -> &[u8] {
    input.get(1..).expect("selector byte")
}

/// Builds a minimal WAVE container from format fields without depending on either decoder.
fn wave(format: u16, channels: u16, bits: u16, extension: &[u8]) -> Vec<u8> {
    let mut body = Vec::from(b"WAVEfmt ");
    body.extend_from_slice(&(16 + u32::try_from(extension.len()).expect("small extension")).to_le_bytes());
    body.extend_from_slice(&format.to_le_bytes());
    body.extend_from_slice(&channels.to_le_bytes());
    body.extend_from_slice(&8000_u32.to_le_bytes());
    body.extend_from_slice(&16_000_u32.to_le_bytes());
    body.extend_from_slice(&2_u16.to_le_bytes());
    body.extend_from_slice(&bits.to_le_bytes());
    body.extend_from_slice(extension);
    body.extend_from_slice(b"data");
    body.extend_from_slice(&2_u32.to_le_bytes());
    body.extend_from_slice(&0_i16.to_le_bytes());
    let mut file = Vec::from(b"RIFF");
    file.extend_from_slice(&u32::try_from(body.len()).expect("small RIFF body").to_le_bytes());
    file.extend_from_slice(&body);
    file
}

/// Builds an extended fmt chunk whose ADPCM extra-data count leaves the parser inside its declared body.
fn wave_with_divergent_cursor() -> Vec<u8> {
    // IMA ADPCM accepts cbSize = 2, consumes the sample count, and leaves the remaining fmt bytes unread.
    let mut extension = Vec::from([2, 0, 1, 0]);
    extension.extend_from_slice(b"fmt ");
    extension.extend_from_slice(&16_u32.to_le_bytes());
    let overflowing = wave(1, 32_768, 16, &[]);
    extension.extend_from_slice(overflowing.get(20..36).expect("PCM format fields"));
    extension.extend_from_slice(&[0; 32]);
    let mut file = wave(0x11, 1, 4, &extension);
    // Streaming RIFF has no parent bound, so the dependency continues at its actual parse cursor.
    file.get_mut(4..8)
        .expect("RIFF size")
        .copy_from_slice(&u32::MAX.to_le_bytes());
    file.get_mut(32..34)
        .expect("ADPCM block size")
        .copy_from_slice(&4_u16.to_le_bytes());
    file
}

/// Builds valid extensible PCM fields with more channels than the 32 bits of a channel mask can name.
fn wave_with_oversized_channel_mask() -> Vec<u8> {
    let mut extension = Vec::from(22_u16.to_le_bytes());
    extension.extend_from_slice(&16_u16.to_le_bytes());
    extension.extend_from_slice(&0_u32.to_le_bytes());
    extension.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]);
    wave(0xfffe, 33, 16, &extension)
}

#[test]
fn committed_overflowing_inputs_are_unsupported() {
    for input in OVERFLOWING_INPUTS {
        assert_unsupported(input_file(input));
    }
}

#[test]
fn an_overflowing_container_after_junk_is_unsupported() {
    for input in OVERFLOWING_INPUTS {
        let mut prefixed = Vec::from(b"junk before the probed container");
        prefixed.extend_from_slice(input_file(input));
        assert_unsupported(&prefixed);
    }
}

#[test]
fn a_frame_width_beyond_16_bits_is_unsupported() {
    // A 16-bit sample occupies two bytes, so the first count is the largest whose frame width fits 16 bits.
    for channels in [u16::MAX / 2, u16::MAX / 2 + 1, u16::MAX] {
        assert_unsupported(&wave(1, channels, 16, &[]));
    }
}

#[test]
fn an_oversized_extensible_channel_count_is_unsupported() {
    assert_unsupported(&wave_with_oversized_channel_mask());
}

#[test]
fn an_overflowing_format_inside_another_chunk_never_panics() {
    // The reader may skip the inner chunk or reject it, and neither may overflow.
    let _ = open(&wave_with_divergent_cursor());
}

#[test]
fn a_zero_channel_count_is_unsupported() {
    assert_unsupported(&wave(1, 0, 16, &[]));
}

#[test]
fn a_valid_file_decodes() {
    let mut decoder = open(&wave(1, 1, 16, &[])).expect("valid input opens");
    assert_eq!(decoder.info().channels, 1);
    assert_eq!(decoder.info().sample_rate, 8000);
    assert!(decoder.next_chunk().expect("decodes silent sample").is_some());
}

#[test]
fn the_analysis_records_an_overflowing_file_as_unsupported() {
    for input in OVERFLOWING_INPUTS {
        let directory = tempfile::tempdir().expect("temporary folder");
        let path = directory.path().join("input.wav");
        std::fs::write(&path, input_file(input)).expect("writes the input");
        let record = analyze_file_catching_panics(&path, &|| false, &mut |_| {});
        assert_eq!(record.status, AnalysisStatus::Failed);
        assert_eq!(record.error, Some(AnalysisError::Unsupported));
    }
}
