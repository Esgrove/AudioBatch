//! Committed preset files, which pin the saved format independently of the code that writes it.

use std::fs;

use image_control_plugin_rs::params::SOUND_SCHEMA;
use plugin_shared_framework::{PresetLibrary, SoundSnapshot, UserPreset};

/// First committed preset, from before the full-band controls.
const VERSION_ONE: &[u8] = include_bytes!("documents/preset-v1.json");
/// Second committed preset, from before Phase and Slope.
const VERSION_TWO: &[u8] = include_bytes!("documents/preset-v2.json");
/// Third preset, before the band channel switches.
const VERSION_THREE: &[u8] = include_bytes!("documents/preset-v3.json");

/// Current preset with channel switches.
const CURRENT: &[u8] = include_bytes!("documents/preset-v4.json");

/// Temporary library that never touches the real one.
struct IsolatedLibrary {
    /// Owner of the temporary folder.
    directory: tempfile::TempDir,
    /// Library in that folder.
    library: PresetLibrary,
}

impl IsolatedLibrary {
    /// Creates an empty library folder below a canonical root, because the library rejects symbolic links.
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("temporary folder");
        let root = directory.path().canonicalize().expect("canonical folder");
        Self {
            directory,
            library: PresetLibrary::new(&SOUND_SCHEMA, root),
        }
    }

    /// Returns the bytes of a preset file.
    fn file(&self, identity: &str) -> Vec<u8> {
        fs::read(self.directory.path().join(format!("{identity}.json"))).expect("preset file")
    }
}

/// Parses a committed document.
fn document(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).expect("document JSON")
}

/// Every version loads with its identity and exact sound.
/// The first one gains neutral full-band controls, and both older ones linear phase and 24 dB per octave.
#[test]
fn literal_preset_documents_keep_loading() {
    for (bytes, added) in [
        (VERSION_ONE, &[5.0 / 6.0, 5.0 / 6.0, 0.5, 0.0, 0.0][..]),
        (VERSION_TWO, &[0.0, 0.0]),
        (VERSION_THREE, &[]),
    ] {
        let isolated = IsolatedLibrary::new();
        let document = document(bytes);
        let identity = document["id"].as_str().expect("identity");
        fs::write(isolated.directory.path().join(format!("{identity}.json")), bytes).expect("preset file");
        let [preset] = <[UserPreset; 1]>::try_from(isolated.library.list().expect("list")).expect("one preset");
        assert_eq!(preset.id, identity);
        assert_eq!(preset.name, "Pinned");
        assert_eq!(preset.revision, document["revision"]);
        let mut expected: Vec<f64> = serde_json::from_value(document["sound"]["values"].clone()).expect("sound values");
        expected.extend(added);
        expected.extend([0.0; 12]);
        assert_eq!(preset.sound.values[..], expected[..]);
    }
}

/// Saving the sound of the committed current preset writes the same bytes, apart from the random identities.
#[test]
fn a_saved_preset_matches_the_literal_document() {
    let isolated = IsolatedLibrary::new();
    let document = document(CURRENT);
    let sound: SoundSnapshot = serde_json::from_value(document["sound"].clone()).expect("sound");
    let saved = isolated.library.create("Pinned", sound).expect("save");
    let text = String::from_utf8(isolated.file(&saved.id)).expect("UTF-8");
    let text = text
        .replace(&saved.id, document["id"].as_str().expect("identity"))
        .replace(&saved.revision, document["revision"].as_str().expect("revision"));
    assert_eq!(text, String::from_utf8_lossy(CURRENT).replace("\r\n", "\n"));
}
