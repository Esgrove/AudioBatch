//! The saved plugin chain: which plugins process files, in which order, and with which settings.
//!
//! The chain is saved as `plugin-chain.json` in the data directory, replaced atomically.
//! Each slot keeps the plugin's description and its format-specific opaque state streams,
//! stored as base64 text, so the settings come back with the chain on the next start.

use std::fs;
use std::path::Path;

use crate::host::HostState;
use crate::identity::PluginFormat;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::library::{
    PluginDataError, PluginDescription, RecoveredData, load_recovering, read_versioned_json, write_versioned_json,
};

/// Format version of `plugin-chain.json`, raised when a change cannot be read by older versions.
pub(crate) const CHAIN_FORMAT_VERSION: u32 = 2;

/// One plugin of the chain.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "ChainSlotFields")]
pub struct ChainSlot {
    /// The plugin.
    pub plugin: PluginDescription,
    /// Whether the plugin processes files, so a slot can be bypassed without losing its settings.
    pub enabled: bool,
    /// Saved state of the plugin's audio component, empty for the plugin's defaults.
    pub component_state: Vec<u8>,
    /// Saved state of the plugin's edit controller, empty for the plugin's defaults.
    pub controller_state: Vec<u8>,
    /// Saved opaque CLAP state, separate from the VST3 component and controller streams.
    pub clap_state: Vec<u8>,
}

/// State that does not belong to the slot's declared plugin format.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("The saved state does not belong to this slot's {format} plugin")]
pub struct StateFormatError {
    /// Format that owns this slot's state.
    pub format: PluginFormat,
}

/// The plugins files are processed with, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginChain {
    /// The slots, in processing order. A damaged slot is skipped when the chain is read.
    #[serde(default, deserialize_with = "deserialize_slots_skipping_damaged")]
    pub slots: Vec<ChainSlot>,
}

/// Decoded fields validated together before they can become a saved slot.
#[derive(Deserialize)]
struct ChainSlotFields {
    plugin: PluginDescription,
    enabled: bool,
    #[serde(default, deserialize_with = "deserialize_base64")]
    component_state: Vec<u8>,
    #[serde(default, deserialize_with = "deserialize_base64")]
    controller_state: Vec<u8>,
    #[serde(default, deserialize_with = "deserialize_base64")]
    clap_state: Vec<u8>,
}

/// Borrowed view used to serialize a format-validated chain slot.
#[derive(Serialize)]
struct SerializedChainSlot<'a> {
    plugin: &'a PluginDescription,
    enabled: bool,
    #[serde(serialize_with = "serialize_base64")]
    component_state: &'a [u8],
    #[serde(serialize_with = "serialize_base64")]
    controller_state: &'a [u8],
    #[serde(skip_serializing_if = "<[u8]>::is_empty", serialize_with = "serialize_base64")]
    clap_state: &'a [u8],
}

impl ChainSlot {
    /// Creates an enabled slot with the plugin's default settings.
    #[must_use]
    pub const fn new(plugin: PluginDescription) -> Self {
        Self {
            plugin,
            enabled: true,
            component_state: Vec::new(),
            controller_state: Vec::new(),
            clap_state: Vec::new(),
        }
    }

    /// Returns the saved settings as a plugin state.
    #[must_use]
    pub fn state(&self) -> HostState {
        match self.plugin.format {
            PluginFormat::Vst3 => HostState::Vst3(vst3_host::PluginState {
                component: self.component_state.clone(),
                controller: self.controller_state.clone(),
            }),
            PluginFormat::Clap => HostState::Clap(self.clap_state.clone()),
        }
    }

    /// Replaces settings only when the opaque stream belongs to the slot's declared format.
    /// A mismatched stream leaves the last valid state unchanged.
    ///
    /// # Errors
    /// Returns a format mismatch before changing any saved stream.
    pub fn set_state(&mut self, state: impl Into<HostState>) -> Result<(), StateFormatError> {
        let state = state.into();
        if !matches!(
            (&state, self.plugin.format),
            (HostState::Vst3(_), PluginFormat::Vst3) | (HostState::Clap(_), PluginFormat::Clap)
        ) {
            return Err(StateFormatError {
                format: self.plugin.format,
            });
        }
        match state {
            HostState::Vst3(state) => {
                self.component_state = state.component;
                self.controller_state = state.controller;
                self.clap_state.clear();
            }
            HostState::Clap(state) => {
                self.clap_state = state;
                self.component_state.clear();
                self.controller_state.clear();
            }
        }
        Ok(())
    }

    /// Rejects cross-format state streams before serialization or deserialization.
    const fn validate_state_format(&self) -> Result<(), StateFormatError> {
        let foreign = match self.plugin.format {
            PluginFormat::Vst3 => !self.clap_state.is_empty(),
            PluginFormat::Clap => !self.component_state.is_empty() || !self.controller_state.is_empty(),
        };
        if foreign {
            Err(StateFormatError {
                format: self.plugin.format,
            })
        } else {
            Ok(())
        }
    }
}

impl Serialize for ChainSlot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.validate_state_format().map_err(serde::ser::Error::custom)?;
        SerializedChainSlot {
            plugin: &self.plugin,
            enabled: self.enabled,
            component_state: &self.component_state,
            controller_state: &self.controller_state,
            clap_state: &self.clap_state,
        }
        .serialize(serializer)
    }
}

impl TryFrom<ChainSlotFields> for ChainSlot {
    type Error = StateFormatError;

    fn try_from(fields: ChainSlotFields) -> Result<Self, Self::Error> {
        let slot = Self {
            plugin: fields.plugin,
            enabled: fields.enabled,
            component_state: fields.component_state,
            controller_state: fields.controller_state,
            clap_state: fields.clap_state,
        };
        slot.validate_state_format()?;
        Ok(slot)
    }
}

impl PluginChain {
    /// Reads the chain from a file. A missing file gives an empty chain, and damaged slots are skipped.
    ///
    /// # Errors
    ///
    /// Returns an error when the file exists but cannot be read or parsed.
    pub fn load_from(path: &Path) -> Result<Self, PluginDataError> {
        match fs::read(path) {
            Ok(bytes) => {
                read_versioned_json(&bytes, CHAIN_FORMAT_VERSION, path).map_err(|source| PluginDataError::Invalid {
                    description: "plugin chain",
                    path: path.to_path_buf(),
                    source,
                })
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(PluginDataError::Read {
                description: "plugin chain",
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    /// Reads the chain from a file, recovering from a file that cannot be parsed.
    /// Such a file is moved aside, so saving the empty chain that replaces it cannot destroy it,
    /// and the returned message says where it went.
    ///
    /// # Errors
    ///
    /// Returns an error when the file exists but cannot be read.
    pub fn load_recovering(path: &Path) -> Result<RecoveredData<Self>, PluginDataError> {
        load_recovering(path, Self::load_from, "plugin chain")
    }

    /// Writes the chain to a file, replacing it atomically and creating its directory when needed.
    ///
    /// # Errors
    ///
    /// Returns an error when the directory or the file cannot be written.
    pub fn save_to(&self, path: &Path) -> Result<(), PluginDataError> {
        write_versioned_json(path, CHAIN_FORMAT_VERSION, self)
    }

    /// Returns the slots that process files, in order.
    pub(crate) fn enabled_slots(&self) -> impl Iterator<Item = &ChainSlot> {
        self.slots.iter().filter(|slot| slot.enabled)
    }

    /// Returns true when at least one slot processes files.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn has_enabled_slots(&self) -> bool {
        self.slots.iter().any(|slot| slot.enabled)
    }
}

/// Reads the slots of a chain or preset, leaving out every slot that cannot be read,
/// such as one with invalid base64 state, so one damaged slot does not lose the whole chain.
pub(crate) fn deserialize_slots_skipping_damaged<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<ChainSlot>, D::Error> {
    let values = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(values
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect())
}

/// Writes bytes as base64 text.
fn serialize_base64<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&BASE64.encode(bytes))
}

/// Reads bytes from base64 text.
fn deserialize_base64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
    let text = String::deserialize(deserializer)?;
    BASE64.decode(text.as_bytes()).map_err(serde::de::Error::custom)
}

#[cfg(test)]
mod test_plugin_chain {
    use std::path::PathBuf;

    use tempfile::TempDir;
    use vst3_host::{ClassId, PluginState};

    use super::*;

    /// Returns a description of a plugin.
    fn description(name: &str) -> PluginDescription {
        PluginDescription {
            name: name.to_owned(),
            vendor: "Vendor".to_owned(),
            version: "1.0".to_owned(),
            category: "Fx".to_owned(),
            class_id: ClassId([3; 16]).into(),
            format: PluginFormat::Vst3,
            sdk_version: "VST 3.8.0".to_owned(),
            bundle: PathBuf::from("/plugins/Effect.vst3"),
            bundle_modified_ms: 0,
            is_instrument: false,
            main_input_channels: Some(2),
            main_output_channels: Some(2),
        }
    }

    #[test]
    fn round_trips_through_a_file_with_binary_state() {
        let folder = TempDir::new().expect("temp dir");
        let path = folder.path().join("nested").join("plugin-chain.json");
        let mut first = ChainSlot::new(description("First"));
        first
            .set_state(PluginState {
                component: vec![0, 1, 2, 255, 128],
                controller: b"controller".to_vec(),
            })
            .expect("matching VST3 state");
        let mut second = ChainSlot::new(description("Second"));
        second.enabled = false;
        let chain = PluginChain {
            slots: vec![first, second],
        };
        chain.save_to(&path).expect("saved");
        assert_eq!(PluginChain::load_from(&path).expect("loaded"), chain);
    }

    #[test]
    fn stores_state_as_base64_text() {
        let mut slot = ChainSlot::new(description("Effect"));
        slot.component_state = vec![0, 255];
        let json = serde_json::to_value(&slot).expect("serialized");
        assert_eq!(json["component_state"], "AP8=");
        assert_eq!(json["controller_state"], "");
    }

    #[test]
    fn missing_file_is_an_empty_chain_and_a_damaged_slot_is_skipped() {
        let folder = TempDir::new().expect("temp dir");
        let path = folder.path().join("plugin-chain.json");
        assert_eq!(PluginChain::load_from(&path).expect("loaded"), PluginChain::default());
        let mut json = serde_json::to_value(PluginChain {
            slots: vec![
                ChainSlot::new(description("Damaged")),
                ChainSlot::new(description("Kept")),
            ],
        })
        .expect("serialized");
        json["slots"][0]["component_state"] = "not base64!".into();
        fs::write(&path, json.to_string()).expect("written");
        let loaded = PluginChain::load_from(&path).expect("loaded");
        let names: Vec<&str> = loaded.slots.iter().map(|slot| slot.plugin.name.as_str()).collect();
        assert_eq!(names, ["Kept"]);
    }

    #[test]
    fn a_file_that_cannot_be_parsed_is_moved_aside() {
        for damaged in [b"{ not json".as_slice(), b"{ \"slots\": [], \"name\": \"\xFF\" }"] {
            let folder = TempDir::new().expect("temp dir");
            let path = folder.path().join("plugin-chain.json");
            fs::write(&path, damaged).expect("written");

            let RecoveredData {
                value: chain,
                warning: message,
            } = PluginChain::load_recovering(&path).expect("recovers");

            assert_eq!(chain, PluginChain::default());
            let moved = folder.path().join("plugin-chain.invalid.json");
            assert_eq!(fs::read(&moved).expect("moved aside"), damaged);
            assert!(!path.exists());
            assert!(
                message.is_some_and(|message| message.contains("plugin-chain.invalid.json")),
                "the message names the moved file"
            );
        }
    }

    #[test]
    fn a_second_damaged_file_keeps_the_first_one_aside() {
        let folder = TempDir::new().expect("temp dir");
        let path = folder.path().join("plugin-chain.json");
        fs::write(&path, b"{ first").expect("written");
        PluginChain::load_recovering(&path).expect("recovers");
        fs::write(&path, b"{ second").expect("written");
        PluginChain::load_recovering(&path).expect("recovers");
        assert_eq!(
            fs::read(folder.path().join("plugin-chain.invalid.json")).expect("first"),
            b"{ first"
        );
        assert_eq!(
            fs::read(folder.path().join("plugin-chain.invalid-2.json")).expect("second"),
            b"{ second"
        );
    }

    #[test]
    fn only_enabled_slots_process_files() {
        let mut bypassed = ChainSlot::new(description("Bypassed"));
        bypassed.enabled = false;
        let mut chain = PluginChain {
            slots: vec![bypassed, ChainSlot::new(description("Active"))],
        };
        let names: Vec<&str> = chain.enabled_slots().map(|slot| slot.plugin.name.as_str()).collect();
        assert_eq!(names, ["Active"]);
        assert!(chain.has_enabled_slots());
        chain.slots.pop();
        assert!(!chain.has_enabled_slots());
    }

    #[test]
    fn foreign_state_is_rejected_without_mutating_valid_saved_settings() {
        let mut vst3 = ChainSlot::new(description("VST3"));
        vst3.set_state(PluginState {
            component: vec![1, 2],
            controller: vec![3],
        })
        .expect("matching VST3 state");
        let saved = vst3.clone();
        assert!(vst3.set_state(HostState::Clap(vec![4])).is_err());
        assert_eq!(vst3, saved);
        let mut json = serde_json::to_value(&vst3).expect("VST3 slot");
        json["clap_state"] = "BA==".into();
        assert!(serde_json::from_value::<ChainSlot>(json).is_err());

        let mut plugin = description("CLAP");
        plugin.format = PluginFormat::Clap;
        plugin.class_id = crate::PluginId::Clap("org.example.effect".to_owned());
        let mut clap = ChainSlot::new(plugin);
        clap.set_state(HostState::Clap(vec![4])).expect("matching CLAP state");
        let saved = clap.clone();
        assert!(
            clap.set_state(PluginState {
                component: vec![1],
                controller: Vec::new()
            })
            .is_err()
        );
        assert_eq!(clap, saved);
        for field in ["component_state", "controller_state"] {
            let mut json = serde_json::to_value(&clap).expect("CLAP slot");
            json[field] = "AQ==".into();
            assert!(serde_json::from_value::<ChainSlot>(json).is_err());
        }
    }

    #[test]
    fn clap_stream_round_trips_without_vst3_state_and_legacy_slots_keep_defaults() {
        let mut plugin = description("CLAP effect");
        plugin.format = PluginFormat::Clap;
        plugin.class_id = crate::PluginId::Clap("org.example.effect".to_owned());
        let mut slot = ChainSlot::new(plugin);
        slot.set_state(HostState::Clap(vec![0, 255, 128]))
            .expect("matching CLAP state");
        let json = serde_json::to_value(&slot).expect("CLAP slot");
        assert_eq!(json["clap_state"], "AP+A");
        assert_eq!(json["plugin"]["format"], "CLAP");
        assert_eq!(json["plugin"]["class_id"], "org.example.effect");
        assert_eq!(serde_json::from_value::<ChainSlot>(json).expect("CLAP slot"), slot);
        assert!(slot.component_state.is_empty() && slot.controller_state.is_empty());

        let mut legacy = serde_json::to_value(ChainSlot::new(description("Legacy"))).expect("VST3 slot");
        legacy["plugin"].as_object_mut().expect("description").remove("format");
        legacy.as_object_mut().expect("slot").remove("clap_state");
        let slot: ChainSlot = serde_json::from_value(legacy).expect("legacy slot");
        assert_eq!(slot.plugin.format, PluginFormat::Vst3);
        assert!(matches!(slot.state(), HostState::Vst3(_)));
    }

    #[test]
    fn saves_the_format_version_and_reads_files_without_one() {
        let folder = TempDir::new().expect("temp dir");
        let path = folder.path().join("plugin-chain.json");
        let chain = PluginChain {
            slots: vec![ChainSlot::new(description("Versioned"))],
        };
        chain.save_to(&path).expect("saved");
        let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("json");
        assert_eq!(json["version"], CHAIN_FORMAT_VERSION);

        let unversioned = serde_json::json!({"slots": json["slots"]});
        fs::write(&path, unversioned.to_string()).expect("written");
        assert_eq!(PluginChain::load_from(&path).expect("loaded"), chain);
    }

    #[test]
    fn refuses_a_chain_saved_by_a_newer_version_without_moving_it() {
        let folder = TempDir::new().expect("temp dir");
        let path = folder.path().join("plugin-chain.json");
        let newer = serde_json::json!({"version": CHAIN_FORMAT_VERSION + 1, "slots": []});
        fs::write(&path, newer.to_string()).expect("written");
        let error = PluginChain::load_recovering(&path).expect_err("newer");
        assert!(matches!(
            error,
            PluginDataError::Invalid {
                source: crate::library::VersionedJsonError::NewerVersion { version, .. },
                ..
            } if version == u64::from(CHAIN_FORMAT_VERSION + 1)
        ));
        assert!(path.exists());
    }
}
