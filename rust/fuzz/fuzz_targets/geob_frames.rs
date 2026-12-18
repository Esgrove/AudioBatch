//! libFuzzer target for the ordered GEOB read and the frame salvage, which share one ID3 frame walker.
//!
//! The first byte selects the MP3 or WAV and AIFF container, and the id and flags of a built frame,
//! and the remaining bytes are both a file image and the body of the frames built around it.
//! The reads never panic, an unrelated GEOB never changes the Serato data,
//! and a frame lofty rejects never removes another frame.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    audiobatch_core::fuzz_support::geob_frames(input);
});
