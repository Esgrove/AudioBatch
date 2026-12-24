//! Runs the contracts of the fuzz targets on the committed documents and on mutations of them.
//!
//! cargo-fuzz does not run on Windows, so these tests also keep the targets working there.

use image_control_plugin_rs::fuzzing::{check_preset, check_state};
use plugin_shared_framework::fuzzing::check_theme;
use proptest::collection::vec;
use proptest::prelude::*;

/// Committed host states of every version.
const STATES: [&[u8]; 5] = [
    include_bytes!("documents/state-v4.json"),
    include_bytes!("documents/state-v1.json"),
    include_bytes!("documents/state-v2.json"),
    include_bytes!("documents/state-v3.json"),
    include_bytes!("documents/state-v3-profile-range.json"),
];
/// Committed presets of every version.
const PRESETS: [&[u8]; 4] = [
    include_bytes!("documents/preset-v4.json"),
    include_bytes!("documents/preset-v1.json"),
    include_bytes!("documents/preset-v2.json"),
    include_bytes!("documents/preset-v3.json"),
];
/// Malformed documents of the fuzz corpus.
const MALFORMED: [&[u8]; 4] = [
    include_bytes!("../../../fuzz/corpus/image_control_documents/future-state"),
    include_bytes!("../../../fuzz/corpus/image_control_documents/state-out-of-range"),
    include_bytes!("../../../fuzz/corpus/image_control_documents/state-with-unknown-field"),
    include_bytes!("../../../fuzz/corpus/image_control_documents/truncated-state"),
];

/// One replaced span of a document.
#[derive(Clone, Debug)]
struct Mutation {
    /// Start of the span, taken modulo the length of the document.
    start: usize,
    /// Length of the removed span.
    removed: usize,
    /// Bytes in its place.
    inserted: Vec<u8>,
}

impl Mutation {
    /// Applies the mutation to a document.
    fn apply(&self, document: &mut Vec<u8>) {
        let start = self.start % (document.len() + 1);
        let end = (start + self.removed).min(document.len());
        document.splice(start..end, self.inserted.iter().copied());
    }
}

/// Generates mutations that change digits, structure, or arbitrary bytes.
fn mutation() -> impl Strategy<Value = Mutation> {
    let inserted = prop_oneof![
        vec(b'0'..=b'9', 0..4),
        vec(any::<u8>(), 0..4),
        prop::sample::select(vec!["null", "true", "-1", "1e999", "[]", "{}", "\"\"", ",", "0.5"])
            .prop_map(|text| text.as_bytes().to_vec()),
    ];
    (any::<usize>(), 0_usize..6, inserted).prop_map(|(start, removed, inserted)| Mutation {
        start,
        removed,
        inserted,
    })
}

#[test]
fn committed_documents_keep_the_fuzzed_contracts() {
    for state in STATES {
        assert!(check_state(state) && !check_preset(state));
    }
    for preset in PRESETS {
        assert!(check_preset(preset) && !check_state(preset));
    }
    for malformed in MALFORMED {
        assert!(!check_state(malformed) && !check_preset(malformed));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Mutated documents are restored completely or change nothing.
    #[test]
    fn mutated_documents_keep_the_fuzzed_contracts(
        document in prop::sample::select([STATES.as_slice(), PRESETS.as_slice()].concat()),
        mutations in vec(mutation(), 1..4),
    ) {
        let mut document = document.to_vec();
        for mutation in &mutations {
            mutation.apply(&mut document);
        }
        let _ = check_state(&document);
        let _ = check_preset(&document);
    }

    /// Any bytes are a readable theme preference.
    #[test]
    fn theme_preferences_keep_the_fuzzed_contracts(
        lines in vec(prop_oneof![
            vec(any::<u8>(), 0..12),
            "[ \t]?theme[ \t]?=[ \t]?(light|dark|)[ \t\r]?".prop_map(String::into_bytes),
        ], 0..5),
    ) {
        check_theme(&lines.join(&b'\n'));
    }
}
