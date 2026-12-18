//! libFuzzer target for the `moduleinfo.json` reader, which reads the files of untrusted VST3 bundles.
//!
//! The input is the file text. Reading never panics, and accepted class ids round-trip.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    vst3_host::fuzz_support::module_info(input);
});
