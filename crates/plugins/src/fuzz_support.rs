//! Entry points for the cargo-fuzz targets in `fuzz` that reach the private readers of this crate.
//!
//! The module only exists with the `fuzzing` feature and is hidden from the documentation,
//! so the readers keep their narrow visibility in every other build.
//! Each entry point takes arbitrary bytes, never touches the file system, and panics when an invariant breaks.

use std::path::Path;

use crate::chain::{CHAIN_FORMAT_VERSION, ChainSlot, PluginChain};
use crate::identity::PluginFormat;
use crate::library::{KNOWN_PLUGINS_FORMAT_VERSION, KnownPlugins, read_versioned_json, versioned_json_text};
use crate::presets::{ChainPreset, parse_preset_text};
use crate::scan_protocol::{ScanReply, ScanRequest};

/// Path the readers name in their errors, since the fuzzed text comes from no file.
const FUZZ_PATH: &str = "fuzz.json";

/// Number of plugin data readers that the selector byte chooses from.
const PLUGIN_DATA_READERS: u8 = 4;

/// Reads arbitrary bytes as `plugins.json`, `plugin-chain.json`, or a strict or lenient chain preset,
/// chosen by the first byte.
/// The preset reader takes text, so it only sees bytes that are UTF-8.
///
/// An accepted file must write back to text that reads as the same value,
/// and no accepted slot may hold state of the other plugin format.
///
/// # Panics
///
/// Panics when an accepted file does not round-trip, or a slot holds state of the other format.
pub fn plugin_data(input: &[u8]) {
    let Some((&selector, bytes)) = input.split_first() else {
        return;
    };
    let path = Path::new(FUZZ_PATH);
    match selector % PLUGIN_DATA_READERS {
        0 => {
            if let Ok(known) = read_versioned_json::<KnownPlugins>(bytes, KNOWN_PLUGINS_FORMAT_VERSION, path) {
                let written =
                    versioned_json_text(KNOWN_PLUGINS_FORMAT_VERSION, &known).expect("serializable plugin list");
                let reread: KnownPlugins = read_versioned_json(written.as_bytes(), KNOWN_PLUGINS_FORMAT_VERSION, path)
                    .expect("a written plugin list reads back");
                assert_eq!(reread, known, "the plugin list does not round-trip");
            }
        }
        1 => {
            if let Ok(chain) = read_versioned_json::<PluginChain>(bytes, CHAIN_FORMAT_VERSION, path) {
                check_slot_formats(&chain.slots);
                let written = versioned_json_text(CHAIN_FORMAT_VERSION, &chain).expect("serializable chain");
                let reread: PluginChain = read_versioned_json(written.as_bytes(), CHAIN_FORMAT_VERSION, path)
                    .expect("a written chain reads back");
                assert_eq!(reread, chain, "the plugin chain does not round-trip");
            }
        }
        strictness => {
            let strict = strictness == 2;
            let Ok(text) = std::str::from_utf8(bytes) else {
                return;
            };
            if let Ok(preset) = parse_preset_text(text, path, strict) {
                check_slot_formats(&preset.slots);
                let written = serde_json::to_string_pretty(&preset).expect("serializable preset");
                let reread: ChainPreset =
                    parse_preset_text(&written, path, true).expect("a written preset reads back strictly");
                assert_eq!(reread, preset, "the chain preset does not round-trip");
            }
        }
    }
}

/// Reads arbitrary text as scan worker requests and reply lines, as the worker and the scanning parent do.
///
/// The worker loads untrusted plugins that can print anything to its stdout,
/// so every line must parse to a reply or be ignored, and an accepted reply must write back to the same reply.
///
/// # Panics
///
/// Panics when an accepted request or reply does not round-trip.
pub fn scan_protocol(input: &[u8]) {
    let text = String::from_utf8_lossy(input);
    for line in text.lines() {
        if let Some(reply) = ScanReply::from_line(line) {
            let written = reply.to_line();
            assert_eq!(
                ScanReply::from_line(&written).as_ref(),
                Some(&reply),
                "the scan reply does not round-trip"
            );
        }
        if let Ok(request) = serde_json::from_str::<ScanRequest>(line) {
            let written = serde_json::to_string(&request).expect("serializable scan request");
            let reread: ScanRequest = serde_json::from_str(&written).expect("a written scan request reads back");
            assert_eq!(reread, request, "the scan request does not round-trip");
        }
    }
}

/// Requires every slot to hold only the state streams of its own plugin format.
fn check_slot_formats(slots: &[ChainSlot]) {
    for slot in slots {
        match slot.plugin.format {
            PluginFormat::Vst3 => assert!(slot.clap_state.is_empty(), "a VST3 slot holds CLAP state"),
            PluginFormat::Clap => assert!(
                slot.component_state.is_empty() && slot.controller_state.is_empty(),
                "a CLAP slot holds VST3 state"
            ),
        }
    }
}
