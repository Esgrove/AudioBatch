//! libFuzzer target for the messages between a plugin scan and its worker process.
//!
//! The worker loads untrusted plugins, which can print anything to the stdout that carries its replies.
//! Each input line is read as a reply line and as a request.
//! Decoding never panics, allocations stay within the limits of `cargo xtask fuzz`, and accepted messages round-trip.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    audiobatch_plugins::fuzz_support::scan_protocol(input);
});
