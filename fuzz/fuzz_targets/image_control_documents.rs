//! libFuzzer target for the host states and preset files of `ImageControl RS`.
//!
//! The input is one JSON document, which is read as both formats.
//! A rejected state changes nothing, and an accepted document saves to one that reads the same.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    let _ = image_control_plugin_rs::fuzzing::check_state(input);
    let _ = image_control_plugin_rs::fuzzing::check_preset(input);
});
