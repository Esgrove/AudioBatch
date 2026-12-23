//! Contracts of the saved formats that hold for any input, for the fuzz targets and the tests of their seeds.
//!
//! Every check panics when an input breaks its contract.

use crate::description::PluginDescription;
use crate::presets;
use crate::runtime::Instance;
use crate::schema::SoundSchema;
use crate::theme_file::{theme_file_name, theme_file_text};

/// Restores a host state.
/// A rejected one changes nothing, and an accepted one saves to a document
/// that another instance restores and saves to the same bytes.
/// Returns whether the state was accepted.
///
/// # Panics
///
/// Panics when the state breaks this contract.
#[must_use]
pub fn check_state<P: PluginDescription>(bytes: &[u8]) -> bool {
    let instance = Instance::<P>::new();
    let initial = P::save_state(&instance).expect("the default state saves");
    let accepted = P::restore_state(&instance, bytes).is_ok();
    let saved = P::save_state(&instance).expect("a restored state saves");
    if accepted {
        let other = Instance::<P>::new();
        P::restore_state(&other, &saved).expect("a saved state restores");
        let repeated = P::save_state(&other).expect("a restored state saves");
        assert!(saved == repeated, "a saved state changes when it is restored");
    } else {
        assert!(saved == initial, "a rejected state changes the instance");
    }
    accepted
}

/// Reads a preset file. An accepted one encodes to a document with the same sound, name, and identities.
/// Returns whether the preset was accepted.
///
/// # Panics
///
/// Panics when the preset breaks this contract.
#[must_use]
pub fn check_preset(schema: &SoundSchema, bytes: &[u8]) -> bool {
    presets::check_document(schema, bytes)
}

/// Reads a theme preference. The name has no blanks at its ends,
/// and a written name reads back in front of any other text.
///
/// # Panics
///
/// Panics when the preference breaks this contract.
pub fn check_theme(bytes: &[u8]) {
    if let Some(name) = theme_file_name(bytes) {
        let is_blank = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\r' | b'\n');
        assert!(!name.first().is_some_and(is_blank) && !name.last().is_some_and(is_blank));
    }
    for name in ["dark", "light"] {
        let mut text = theme_file_text(name).into_bytes();
        text.extend_from_slice(bytes);
        assert_eq!(theme_file_name(&text), Some(name.as_bytes()));
    }
}
