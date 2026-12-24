//! libFuzzer target for the hand-editable plugin data files.
//!
//! The first byte selects `plugins.json`, `plugin-chain.json`, or a strict or lenient chain preset,
//! and the remaining bytes are the file, whose text need not be UTF-8.
//! Accepted files round-trip, and VST3 and CLAP state never cross formats.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    audiobatch_plugins::fuzz_support::plugin_data(input);
});
