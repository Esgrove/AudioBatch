//! Plugin chain presets: named copies of a chain, with each plugin's settings, that can be loaded back later.
//!
//! Each preset is a JSON file named after the preset in the `chain-presets` folder of the data directory,
//! replaced atomically, so a failed save never leaves a partial preset behind.
//! A preset holds the same slots as the saved chain, so loading one restores the plugins,
//! their order, whether each one is enabled, and the component and controller state of each.
//! Its format is separate from the C++ application's XML presets, which identify plugins by JUCE descriptions.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

use audiobatch_core::atomic_write::{AtomicWriteError, write_atomically};
use audiobatch_core::sorting::compare_natural;
use serde::{Deserialize, Serialize};

use crate::chain::{ChainSlot, PluginChain, deserialize_slots_skipping_damaged};

/// Version of the preset file format, raised when a change would make older versions misread a file.
pub(crate) const PRESET_FORMAT_VERSION: u32 = 2;

/// File extension of the preset files.
const PRESET_EXTENSION: &str = "json";

/// Characters that are not allowed in a preset name, because some file system rejects them in a file name.
const ILLEGAL_NAME_CHARACTERS: &[char] = &['"', '#', '@', ',', ';', ':', '<', '>', '*', '^', '|', '?', '\\', '/'];

/// Longest preset name in characters, which keeps the file name within every platform's limit.
const MAXIMUM_NAME_CHARACTERS: usize = 128;

/// Device names that Windows reserves in every folder, whatever the extension,
/// so a preset with one of these names could never be saved there.
/// The C++ application refuses the same names, so presets of both stay portable.
const RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// A saved plugin chain with its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainPreset {
    /// Display name, which is also the file name without the extension.
    pub name: String,
    /// Format version of the file.
    pub version: u32,
    /// The slots, in processing order. A damaged slot is skipped when the preset is read.
    #[serde(default, deserialize_with = "deserialize_slots_skipping_damaged")]
    pub slots: Vec<ChainSlot>,
}

/// A preset file found in the preset folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetInfo {
    /// Name of the preset.
    pub name: String,
    /// Path of the preset file.
    pub path: PathBuf,
}

/// The folder of saved presets, and the operations on the presets in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetStore {
    /// Folder of the preset files, created by the first save.
    folder: PathBuf,
}

/// Failures while naming, finding, or persisting a chain preset.
#[derive(Debug, thiserror::Error)]
pub enum PresetError {
    /// No usable name was supplied.
    #[error("Enter a preset name")]
    EmptyName,
    /// The name is a device name that Windows reserves.
    #[error("{name} is reserved by Windows, enter another preset name")]
    ReservedName {
        /// The sanitized name that was refused.
        name: String,
    },
    /// The preset folder could not be enumerated.
    #[error("Could not read the preset folder {}", path.display())]
    List {
        /// Folder containing the preset files.
        path: PathBuf,
        /// The file system failure.
        #[source]
        source: std::io::Error,
    },
    /// The requested preset does not exist.
    #[error("The preset {} does not exist", path.display())]
    Missing {
        /// Location of the requested preset.
        path: PathBuf,
        /// The missing-file failure.
        #[source]
        source: std::io::Error,
    },
    /// A preset could not be read.
    #[error("Could not read the preset {}", path.display())]
    Read {
        /// Location of the requested preset.
        path: PathBuf,
        /// The file system failure.
        #[source]
        source: std::io::Error,
    },
    /// The preset's contents could not be decoded.
    #[error("{} is not a plugin chain preset", path.display())]
    Invalid {
        /// Location of the malformed preset.
        path: PathBuf,
        /// The JSON decoding failure.
        #[source]
        source: serde_json::Error,
    },
    /// The preset requires a newer reader.
    #[error("{} was saved by a newer version of AudioBatch", path.display())]
    NewerVersion {
        /// Location of the newer preset.
        path: PathBuf,
        /// Format version found in the preset.
        version: u32,
    },
    /// The chain could not be serialized.
    #[error(transparent)]
    Serialize(#[from] serde_json::Error),
    /// The preset could not be atomically replaced.
    #[error("Could not save the preset {}", path.display())]
    Save {
        /// Location of the preset being saved.
        path: PathBuf,
        /// The atomic replacement failure.
        #[source]
        source: AtomicWriteError,
    },
    /// The preset could not be removed.
    #[error("Could not delete the preset {}", path.display())]
    Delete {
        /// Location of the preset being deleted.
        path: PathBuf,
        /// The file system failure.
        #[source]
        source: std::io::Error,
    },
}

impl ChainPreset {
    /// Creates a preset of a chain with the current format version.
    #[must_use]
    pub fn new(name: String, chain: &PluginChain) -> Self {
        Self {
            name,
            version: PRESET_FORMAT_VERSION,
            slots: chain.slots.clone(),
        }
    }

    /// Returns the chain of the preset.
    #[must_use]
    pub fn chain(&self) -> PluginChain {
        PluginChain {
            slots: self.slots.clone(),
        }
    }
}

impl PresetStore {
    /// Creates a store for the presets in a folder.
    #[must_use]
    pub const fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Returns the folder of the preset files.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Returns true when a preset with the name exists.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.path_for(name).is_some_and(|path| path.is_file())
    }

    /// Lists the presets in natural order by name, ignoring case.
    /// The files are not parsed, so a damaged preset is listed and reports its problem when it is loaded.
    ///
    /// # Errors
    ///
    /// Returns an error when the folder exists but cannot be read. A missing folder gives an empty list.
    pub fn list(&self) -> Result<Vec<PresetInfo>, PresetError> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => {
                return Err(PresetError::List {
                    path: self.folder.clone(),
                    source: error,
                });
            }
        };
        let mut presets: Vec<PresetInfo> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_file() && path.extension().is_some_and(|extension| extension == PRESET_EXTENSION))
            .filter_map(|path| {
                let name = path.file_stem()?.to_string_lossy().into_owned();
                Some(PresetInfo { name, path })
            })
            .collect();
        presets.sort_by(|first, second| compare_names(&first.name, &second.name));
        Ok(presets)
    }

    /// Saves a chain as the named preset, replacing a preset of the same name, and returns the preset file.
    ///
    /// # Errors
    ///
    /// Returns an error when the name has no usable characters or is reserved by Windows,
    /// or the folder or the file cannot be written.
    pub fn save(&self, name: &str, chain: &PluginChain) -> Result<PathBuf, PresetError> {
        let Some(path) = self.path_for(name) else {
            return Err(PresetError::EmptyName);
        };
        let name = sanitize_preset_name(name);
        if is_reserved_preset_name(&name) {
            return Err(PresetError::ReservedName { name });
        }
        let preset = ChainPreset::new(name, chain);
        write_atomically(&path, serde_json::to_string_pretty(&preset)?.as_bytes()).map_err(|source| {
            PresetError::Save {
                path: path.clone(),
                source,
            }
        })?;
        Ok(path)
    }

    /// Reads the named preset.
    ///
    /// # Errors
    ///
    /// Returns an error when the preset does not exist, cannot be parsed, or was saved by a newer version.
    pub fn load(&self, name: &str) -> Result<ChainPreset, PresetError> {
        let Some(path) = self.path_for(name) else {
            return Err(PresetError::EmptyName);
        };
        load_preset_file(&path)
    }

    /// Reads a named preset without discarding damaged slots or state.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid names, missing, malformed, damaged, or newer presets.
    pub fn load_strict(&self, name: &str) -> Result<ChainPreset, PresetError> {
        let path = self.path_for(name).ok_or(PresetError::EmptyName)?;
        load_preset_file_strict(&path)
    }

    /// Deletes the named preset. Returns true when a file was removed.
    ///
    /// # Errors
    ///
    /// Returns an error when the preset exists but cannot be deleted.
    pub fn delete(&self, name: &str) -> Result<bool, PresetError> {
        let Some(path) = self.path_for(name) else {
            return Ok(false);
        };
        match fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(PresetError::Delete { path, source }),
        }
    }

    /// Returns the path of the named preset, or `None` when the name has no usable characters.
    #[must_use]
    pub(crate) fn path_for(&self, name: &str) -> Option<PathBuf> {
        let name = sanitize_preset_name(name);
        (!name.is_empty()).then(|| self.folder.join(format!("{name}.{PRESET_EXTENSION}")))
    }
}

/// Turns a preset name into one that is valid as a file name on every platform.
///
/// Characters that file systems reject are removed, along with surrounding spaces and dots,
/// and the name is shortened to a length every platform accepts.
/// Returns an empty string when nothing usable is left.
#[must_use]
pub fn sanitize_preset_name(name: &str) -> String {
    let legal: String = name
        .chars()
        .filter(|character| !character.is_control() && !ILLEGAL_NAME_CHARACTERS.contains(character))
        .take(MAXIMUM_NAME_CHARACTERS)
        .collect();
    legal
        .trim_matches(|character: char| character == '.' || character.is_whitespace())
        .to_owned()
}

/// Returns true when a sanitized preset name is a device name that Windows reserves,
/// compared without case and ignoring anything after the first dot, as Windows does.
#[must_use]
pub fn is_reserved_preset_name(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or_default().trim_end();
    RESERVED_NAMES
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(base))
}

/// Reads a preset file.
///
/// # Errors
///
/// Returns an error when the file does not exist, cannot be parsed, or was saved by a newer version.
pub fn load_preset_file(path: &Path) -> Result<ChainPreset, PresetError> {
    load_preset_file_with_policy(path, false)
}

/// Reads every slot without GUI recovery, rejecting damaged descriptions or plugin state.
///
/// # Errors
///
/// Returns an error for missing, malformed, damaged, or newer presets.
pub fn load_preset_file_strict(path: &Path) -> Result<ChainPreset, PresetError> {
    load_preset_file_with_policy(path, true)
}

/// Parses the text of a preset file under the requested recovery policy.
/// The strict policy rejects a preset with a damaged slot, which the lenient one skips.
///
/// # Errors
///
/// Returns an error for malformed, damaged, or newer presets.
pub(crate) fn parse_preset_text(text: &str, path: &Path, strict: bool) -> Result<ChainPreset, PresetError> {
    let mut value: serde_json::Value = serde_json::from_str(text).map_err(|source| PresetError::Invalid {
        path: path.to_path_buf(),
        source,
    })?;
    if let Some(version) = value.get("version").and_then(serde_json::Value::as_u64)
        && version > u64::from(PRESET_FORMAT_VERSION)
    {
        return Err(PresetError::NewerVersion {
            path: path.to_path_buf(),
            version: u32::try_from(version).unwrap_or(u32::MAX),
        });
    }
    if strict {
        let raw_slots = value
            .as_object_mut()
            .and_then(|object| object.remove("slots"))
            .unwrap_or(serde_json::Value::Null);
        let slots: Vec<ChainSlot> = serde_json::from_value(raw_slots).map_err(|source| PresetError::Invalid {
            path: path.to_path_buf(),
            source,
        })?;
        let preset: ChainPreset = serde_json::from_value(value).map_err(|source| PresetError::Invalid {
            path: path.to_path_buf(),
            source,
        })?;
        return Ok(ChainPreset { slots, ..preset });
    }
    serde_json::from_value(value).map_err(|source| PresetError::Invalid {
        path: path.to_path_buf(),
        source,
    })
}

/// Applies the requested recovery policy before a preset can be used.
fn load_preset_file_with_policy(path: &Path, strict: bool) -> Result<ChainPreset, PresetError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(PresetError::Missing {
                path: path.to_path_buf(),
                source: error,
            });
        }
        Err(source) => {
            return Err(PresetError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    parse_preset_text(&text, path, strict)
}

/// Orders preset names naturally, ignoring case, and by the exact name when they differ only in case.
fn compare_names(first: &str, second: &str) -> Ordering {
    compare_natural(&first.to_lowercase(), &second.to_lowercase()).then_with(|| first.cmp(second))
}

#[cfg(test)]
mod test_presets {
    use std::error::Error as _;

    use tempfile::TempDir;
    use vst3_host::{ClassId, PluginState};

    use super::*;
    use crate::library::PluginDescription;

    /// Returns a slot of a plugin with a component state and an enabled flag.
    fn slot(name: &str, component: &[u8], enabled: bool) -> ChainSlot {
        let mut slot = ChainSlot::new(PluginDescription {
            name: name.to_owned(),
            vendor: "Vendor".to_owned(),
            version: "1.0".to_owned(),
            category: "Fx".to_owned(),
            class_id: ClassId([5; 16]).into(),
            format: crate::PluginFormat::Vst3,
            sdk_version: "VST 3.8.0".to_owned(),
            bundle: PathBuf::from(format!("/plugins/{name}.vst3")),
            bundle_modified_ms: 0,
            is_instrument: false,
            main_input_channels: Some(2),
            main_output_channels: Some(2),
        });
        slot.set_state(PluginState {
            component: component.to_vec(),
            controller: b"controller".to_vec(),
        })
        .expect("matching VST3 state");
        slot.enabled = enabled;
        slot
    }

    /// Returns a store in a nested folder of the temporary directory, which the first save creates.
    fn store(directory: &TempDir) -> PresetStore {
        PresetStore::new(directory.path().join("data").join("chain-presets"))
    }

    #[test]
    fn strict_loading_rejects_damaged_slots_and_state_without_gui_recovery() {
        let folder = TempDir::new().expect("temp dir");
        let store = PresetStore::new(folder.path().to_path_buf());
        let chain = PluginChain {
            slots: vec![slot("Kept", &[], true), slot("Damaged", &[1], true)],
        };
        for damage_state in [true, false] {
            let path = store.save("Strict", &chain).expect("save");
            let mut value = serde_json::to_value(ChainPreset::new("Strict".into(), &chain)).expect("json");
            if damage_state {
                value["slots"][1]["component_state"] = "not base64!".into();
            } else {
                value["slots"][1]["plugin"] = serde_json::Value::Null;
            }
            fs::write(&path, value.to_string()).expect("write");
            assert_eq!(store.load("Strict").expect("GUI recovery").slots.len(), 1);
            assert!(matches!(store.load_strict("Strict"), Err(PresetError::Invalid { .. })));
            assert!(matches!(
                load_preset_file_strict(&path),
                Err(PresetError::Invalid { .. })
            ));
        }
    }

    #[test]
    fn strict_presets_reject_foreign_format_state_instead_of_rendering_defaults() {
        let directory = TempDir::new().expect("temp dir");
        let store = store(&directory);
        let chain = PluginChain {
            slots: vec![slot("Effect", &[1], true)],
        };
        let path = store.save("Foreign", &chain).expect("preset");
        for clap in [false, true] {
            let mut value = serde_json::to_value(ChainPreset::new("Foreign".into(), &chain)).expect("JSON");
            if clap {
                value["slots"][0]["plugin"]["format"] = "CLAP".into();
                value["slots"][0]["plugin"]["class_id"] = "org.example.effect".into();
            } else {
                value["slots"][0]["clap_state"] = "AQ==".into();
            }
            fs::write(&path, value.to_string()).expect("foreign streams");
            assert!(matches!(store.load_strict("Foreign"), Err(PresetError::Invalid { .. })));
            assert_eq!(
                store.load("Foreign").expect("GUI recovers").slots,
                Vec::<ChainSlot>::new()
            );
        }
    }

    #[test]
    fn names_are_sanitized_into_file_names() {
        assert_eq!(sanitize_preset_name("  Mastering  "), "Mastering");
        assert_eq!(sanitize_preset_name("Bus: A/B"), "Bus AB");
        assert_eq!(sanitize_preset_name(" .hidden. "), "hidden");
        assert_eq!(sanitize_preset_name(" ... "), "");
        assert_eq!(sanitize_preset_name("tab\tname\n"), "tabname");
        assert_eq!(
            sanitize_preset_name(&"x".repeat(300)).chars().count(),
            MAXIMUM_NAME_CHARACTERS
        );
        let presets = PresetStore::new(PathBuf::from("/presets"));
        assert_eq!(presets.path_for("  "), None);
        assert_eq!(presets.path_for("Master"), Some(PathBuf::from("/presets/Master.json")));
    }

    #[test]
    fn windows_reserved_names_are_refused_on_every_platform() {
        for name in ["CON", "con", "Nul", "aux.txt", "COM1", "lpt9 ", "PRN.backup"] {
            assert!(is_reserved_preset_name(name), "{name}");
        }
        for name in ["CONSOLE", "Mastering", "COM10", "LPT0", "NULL", "my con"] {
            assert!(!is_reserved_preset_name(name), "{name}");
        }
        let directory = TempDir::new().expect("temp dir");
        let presets = store(&directory);
        let chain = PluginChain {
            slots: vec![slot("Gain", &[], true)],
        };
        let error = presets.save(" nul. ", &chain).expect_err("reserved");
        assert!(matches!(&error, PresetError::ReservedName { name } if name == "nul"));
        assert_eq!(
            error.to_string(),
            "nul is reserved by Windows, enter another preset name"
        );
        assert!(!presets.folder().exists());
        assert!(presets.save("Console", &chain).is_ok());
    }

    #[test]
    fn a_saved_preset_loads_back_with_its_order_flags_and_states() {
        let directory = TempDir::new().expect("temp dir");
        let presets = store(&directory);
        let chain = PluginChain {
            slots: vec![slot("Width", &[0, 1, 255], false), slot("Gain", &[], true)],
        };
        let path = presets.save(" Two Slots ", &chain).expect("saved");
        assert_eq!(path, presets.folder().join("Two Slots.json"));
        assert!(presets.contains("Two Slots"));

        let loaded = presets.load("Two Slots").expect("loaded");
        assert_eq!(loaded.name, "Two Slots");
        assert_eq!(loaded.version, PRESET_FORMAT_VERSION);
        assert_eq!(loaded.chain(), chain);
    }

    #[test]
    fn presets_are_listed_in_natural_order_and_replaced_by_name() {
        let directory = TempDir::new().expect("temp dir");
        let presets = store(&directory);
        assert_eq!(presets.list().expect("listed"), Vec::new());

        let first = PluginChain {
            slots: vec![slot("Gain", b"one", true)],
        };
        let second = PluginChain {
            slots: vec![slot("Gain", b"two", true), slot("Width", b"three", true)],
        };
        for name in ["preset 10", "preset 9", "alpha", "Beta"] {
            presets.save(name, &first).expect("saved");
        }
        fs::write(presets.folder().join("notes.txt"), "not a preset").expect("written");
        let names: Vec<String> = presets
            .list()
            .expect("listed")
            .into_iter()
            .map(|preset| preset.name)
            .collect();
        assert_eq!(names, ["alpha", "Beta", "preset 9", "preset 10"]);

        presets.save("alpha", &second).expect("replaced");
        assert_eq!(presets.list().expect("listed").len(), 4);
        assert_eq!(presets.load("alpha").expect("loaded").chain(), second);
    }

    #[test]
    fn deleting_removes_the_file_once() {
        let directory = TempDir::new().expect("temp dir");
        let presets = store(&directory);
        presets.save("Gone", &PluginChain::default()).expect("saved");
        assert!(presets.delete("Gone").expect("deleted"));
        assert!(!presets.delete("Gone").expect("already gone"));
        assert!(!presets.delete(" ").expect("no usable name"));
        assert!(!presets.contains("Gone"));
    }

    #[test]
    fn unusable_names_and_files_are_refused_with_a_reason() {
        let directory = TempDir::new().expect("temp dir");
        let presets = store(&directory);
        let error = presets
            .save(" / ", &PluginChain::default())
            .expect_err("no usable name");
        assert_eq!(error.to_string(), "Enter a preset name");
        assert!(matches!(error, PresetError::EmptyName));
        let missing = presets.load("Missing").expect_err("missing");
        assert!(missing.to_string().contains("does not exist"), "{missing}");
        assert!(matches!(&missing, PresetError::Missing { .. }));
        assert!(
            missing
                .source()
                .and_then(|source| source.downcast_ref::<std::io::Error>())
                .is_some()
        );

        fs::create_dir_all(presets.folder()).expect("folder");
        fs::write(presets.folder().join("Broken.json"), "not json").expect("written");
        let broken = presets.load("Broken").expect_err("broken");
        assert!(broken.to_string().contains("is not a plugin chain preset"), "{broken}");
        assert!(matches!(&broken, PresetError::Invalid { .. }));
        assert!(
            broken
                .source()
                .and_then(|source| source.downcast_ref::<serde_json::Error>())
                .is_some()
        );

        let newer = serde_json::json!({"name": "Newer", "version": PRESET_FORMAT_VERSION + 1, "slots": []});
        fs::write(presets.folder().join("Newer.json"), newer.to_string()).expect("written");
        let newer = presets.load("Newer").expect_err("newer");
        assert!(newer.to_string().contains("newer version"), "{newer}");
        assert!(matches!(newer, PresetError::NewerVersion { version, .. } if version == PRESET_FORMAT_VERSION + 1));
    }
}
