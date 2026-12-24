//! The committed preset file, which pins the saved format independently of the code that writes it.

use std::fs;

use ms_control_plugin_rs::SOUND_SCHEMA;
use plugin_shared_framework::{PresetLibrary, SoundSnapshot, UserPreset};
use proptest::prelude::*;

/// Committed preset of version 1.
const VERSION_ONE: &[u8] = include_bytes!("../documents/preset-v1.json");

/// Current preset with channel switches.
const CURRENT: &[u8] = include_bytes!("../documents/preset-v2.json");

/// Temporary library that never touches the real one.
struct IsolatedLibrary {
    /// Owner of the temporary folder.
    directory: tempfile::TempDir,
    /// Library in that folder.
    library: PresetLibrary,
}

impl IsolatedLibrary {
    /// Creates an empty library below a canonical root, because the library rejects symbolic links.
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("temporary folder");
        let root = directory.path().canonicalize().expect("canonical folder");
        Self {
            directory,
            library: PresetLibrary::new(&SOUND_SCHEMA, root),
        }
    }

    /// Returns the only preset of the library.
    fn only_preset(&self) -> UserPreset {
        let [preset] = <[UserPreset; 1]>::try_from(self.library.list().expect("list")).expect("one preset");
        preset
    }
}

/// Returns the committed document as JSON.
fn document(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).expect("document JSON")
}

/// The committed preset loads with its identity and exact sound.
#[test]
fn the_literal_preset_loads() {
    let isolated = IsolatedLibrary::new();
    let document = document(VERSION_ONE);
    let identity = document["id"].as_str().expect("identity");
    let path = isolated.directory.path().join(format!("{identity}.json"));
    fs::write(path, VERSION_ONE).expect("preset file");
    let preset = isolated.only_preset();
    assert_eq!(preset.id, identity);
    assert_eq!(preset.name, "Pinned");
    assert_eq!(preset.revision, document["revision"]);
    let mut expected: Vec<f64> = serde_json::from_value(document["sound"]["values"].clone()).expect("values");
    assert_eq!(expected.len(), 28);
    expected.extend([0.0; 12]);
    assert_eq!(preset.sound.values[..], expected[..]);
}

/// Saving the sound of the committed preset writes the same bytes, apart from the random identities.
#[test]
fn a_saved_preset_matches_the_literal_document() {
    let isolated = IsolatedLibrary::new();
    let document = document(CURRENT);
    let sound: SoundSnapshot = serde_json::from_value(document["sound"].clone()).expect("sound");
    let saved = isolated.library.create("Pinned", sound).expect("save");
    let path = isolated.directory.path().join(format!("{}.json", saved.id));
    let text = fs::read_to_string(path)
        .expect("preset file")
        .replace(&saved.id, document["id"].as_str().expect("identity"))
        .replace(&saved.revision, document["revision"].as_str().expect("revision"));
    assert_eq!(text, String::from_utf8_lossy(CURRENT).replace("\r\n", "\n"));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Every sound survives its file bit for bit.
    #[test]
    fn sounds_round_trip_through_files(values in prop::collection::vec(0.0..=1.0_f64, 40)) {
        let isolated = IsolatedLibrary::new();
        let sound = SoundSnapshot { values: values.into_iter().collect() };
        isolated.library.create("Generated", sound).expect("save");
        prop_assert!(isolated.only_preset().sound.values.has_same_bits(&sound.values));
    }
}
