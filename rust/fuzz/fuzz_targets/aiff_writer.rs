//! libFuzzer target for the AIFF writer that normalization and plugin processing write their output with.
//!
//! The first byte selects the channel count, the bit depth, and the block length,
//! the next four bytes are the gain, and the remaining bytes are big-endian `f32` samples.
//! The written header must describe the written frames,
//! and every written sample must be the independently quantized product of the sample and the gain,
//! the same value the writer reports to the measurement while writing.

#![no_main]

use std::io::Cursor;

use audiobatch_core::aiff::AiffWriter;
use libfuzzer_sys::fuzz_target;

/// Sample rate of the written files, which the header records but the samples do not depend on.
const SAMPLE_RATE: u32 = 44_100;

/// Bytes of the header before the sample data, from the FORM chunk to the SSND block size.
const HEADER_BYTES: usize = 54;

/// Most samples written per input, which keeps each input fast.
const MAXIMUM_SAMPLES: usize = 1 << 14;

fuzz_target!(|input: &[u8]| {
    let Some((&selector, rest)) = input.split_first() else {
        return;
    };
    let Some((gain, samples)) = rest.split_first_chunk::<4>() else {
        return;
    };
    let channel_count = u32::from(selector & 1) + 1;
    let channels = channel_count as usize;
    let bits: u32 = if selector & 2 == 0 { 16 } else { 24 };
    let block_frames = usize::from(selector >> 2) + 1;
    let gain = f32::from_be_bytes(*gain);
    let samples: Vec<f32> = samples
        .as_chunks::<4>()
        .0
        .iter()
        .take(MAXIMUM_SAMPLES)
        .map(|bytes| f32::from_be_bytes(*bytes))
        .collect();
    let frames = samples.len() / channels;
    let planes: Vec<Vec<f32>> = (0..channels)
        .map(|channel| {
            samples
                .iter()
                .skip(channel)
                .step_by(channels)
                .take(frames)
                .copied()
                .collect()
        })
        .collect();

    let mut writer = AiffWriter::new(Cursor::new(Vec::new()), channel_count, SAMPLE_RATE, bits).expect("valid format");
    let mut observed = Vec::with_capacity(frames * channels);
    for start in (0..frames).step_by(block_frames) {
        let end = (start + block_frames).min(frames);
        let block: Vec<&[f32]> = planes
            .iter()
            .map(|plane| plane.get(start..end).unwrap_or_default())
            .collect();
        writer
            .write_planar_with_gain(&block, gain, |_, sample| observed.push(sample))
            .expect("a short block fits");
    }
    let bytes = writer.finish().expect("an in-memory file finishes").into_inner();

    check_header(&bytes, channels, frames, bits);
    let bytes_per_sample = bits as usize / 8;
    let data = bytes.get(HEADER_BYTES..).expect("sample data follows the header");
    let mut written = data.chunks_exact(bytes_per_sample);
    for frame in 0..frames {
        for plane in &planes {
            let source = plane.get(frame).copied().expect("a sample per frame");
            let value = written
                .next()
                .map(|bytes| pcm_value(bytes, bits))
                .expect("a written sample");
            assert_eq!(
                value,
                quantize(source * gain, bits),
                "the written sample is not the quantized one"
            );
        }
    }
    let decoded: Vec<f32> = data
        .chunks_exact(bytes_per_sample)
        .take(frames * channels)
        .map(|bytes| pcm_to_float(pcm_value(bytes, bits), bits))
        .collect();
    let same_bits = decoded
        .iter()
        .map(|sample| sample.to_bits())
        .eq(observed.iter().map(|sample| sample.to_bits()));
    assert!(same_bits, "the reported samples are not the written ones");
});

/// Requires the FORM, COMM, and SSND fields to describe the written channels, frames, and bit depth.
fn check_header(bytes: &[u8], channels: usize, frames: usize, bits: u32) {
    let field = |range: std::ops::Range<usize>| bytes.get(range).expect("a complete header");
    let u32_at = |offset: usize| u32::from_be_bytes(field(offset..offset + 4).try_into().expect("four bytes"));
    let u16_at = |offset: usize| u16::from_be_bytes(field(offset..offset + 2).try_into().expect("two bytes"));
    let data_bytes = frames * channels * (bits as usize / 8);
    let padding = data_bytes % 2;
    assert_eq!(field(0..4), b"FORM");
    assert_eq!(
        u32_at(4) as usize,
        bytes.len() - 8,
        "the FORM size is not the file size"
    );
    assert_eq!(field(8..16), b"AIFFCOMM");
    assert_eq!(usize::from(u16_at(20)), channels);
    assert_eq!(u32_at(22) as usize, frames);
    assert_eq!(u32::from(u16_at(26)), bits);
    assert_eq!(field(38..42), b"SSND");
    assert_eq!(u32_at(42) as usize, 8 + data_bytes);
    assert_eq!(
        bytes.len(),
        HEADER_BYTES + data_bytes + padding,
        "the sample data length is not the frame count"
    );
}

/// Reads one big-endian signed PCM value of the bit depth.
fn pcm_value(bytes: &[u8], bits: u32) -> i32 {
    let mut aligned = [0; 4];
    aligned
        .get_mut(..bytes.len())
        .expect("at most four bytes")
        .copy_from_slice(bytes);
    i32::from_be_bytes(aligned) >> (32 - bits)
}

/// Converts a PCM value to the float an AIFF decoder reads, dividing by full scale.
#[expect(
    clippy::cast_precision_loss,
    reason = "PCM values and full scales of at most 24 bits are exact in f32"
)]
fn pcm_to_float(value: i32, bits: u32) -> f32 {
    value as f32 / (1_u32 << (bits - 1)) as f32
}

/// Quantizes a float sample as JUCE's integer conversion does, clipping at full scale and rounding half to even,
/// then keeps the high bits of the bit depth.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the product of a sample inside full scale fits in i32"
)]
fn quantize(sample: f32, bits: u32) -> i32 {
    let sample = f64::from(sample);
    let full_scale = if sample <= -1.0 {
        i32::MIN
    } else if sample >= 1.0 {
        i32::MAX
    } else {
        (f64::from(i32::MAX) * sample).round_ties_even() as i32
    };
    full_scale >> (32 - bits)
}
