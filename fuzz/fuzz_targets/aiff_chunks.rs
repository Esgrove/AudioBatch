//! libFuzzer target for the AIFF chunks that processed output takes over from its source.
//!
//! The input is read as an AIFF file.
//! Its descriptive chunks must read back unchanged from a file they are appended to.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    audiobatch_core::fuzz_support::aiff_chunks(input);
});
