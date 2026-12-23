//! libFuzzer target for the theme preference file that the C++ and Rust plugins share.
//!
//! The input is the file content, as in the C++ `ThemePreferenceFuzzer`, so the two replay the same corpus.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    plugin_shared_framework::fuzzing::check_theme(input);
});
