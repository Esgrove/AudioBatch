//! Editor state that decides which keys an editor claims from its host.

use std::sync::atomic::{AtomicU8, Ordering};

/// Bit of [`ShortcutState::sound_shortcuts_enabled`] in [`SharedShortcutState`].
const SOUND_SHORTCUTS_BIT: u8 = 1;
/// Bit of [`ShortcutState::modal_shown`] in [`SharedShortcutState`].
const MODAL_SHOWN_BIT: u8 = 2;
/// Bit of [`ShortcutState::band_hovered`] in [`SharedShortcutState`].
const BAND_HOVERED_BIT: u8 = 4;
/// Bit of [`ShortcutState::menu_shown`] in [`SharedShortcutState`].
const MENU_SHOWN_BIT: u8 = 8;

/// Editor state that decides which keys the editor claims from the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortcutState {
    /// Sound commands are allowed, because no dialog or text draft suppresses them.
    pub sound_shortcuts_enabled: bool,
    /// A dialog or overlay is open, so Escape closes it.
    pub modal_shown: bool,
    /// The pointer is over a band, so Solo has a target.
    pub band_hovered: bool,
    /// A context menu is open, so it alone handles the keys.
    pub menu_shown: bool,
}

/// Publishes the editor's latest [`ShortcutState`] to the window's key claim,
/// which baseview evaluates outside the Iced program.
///
/// The program and the claim run on the same GUI thread,
/// but the window settings require a `Send + Sync` claim, so the state is one atomic byte.
#[derive(Debug)]
pub struct SharedShortcutState(AtomicU8);

impl Default for ShortcutState {
    /// Matches a freshly opened editor, before its first update publishes the real state.
    fn default() -> Self {
        Self {
            sound_shortcuts_enabled: true,
            modal_shown: false,
            band_hovered: false,
            menu_shown: false,
        }
    }
}

impl Default for SharedShortcutState {
    /// Starts from the state of a freshly opened editor.
    fn default() -> Self {
        let shared = Self(AtomicU8::new(0));
        shared.store(ShortcutState::default());
        shared
    }
}

impl SharedShortcutState {
    /// Returns the most recently published state.
    #[must_use]
    pub fn load(&self) -> ShortcutState {
        let bits = self.0.load(Ordering::Relaxed);
        ShortcutState {
            sound_shortcuts_enabled: bits & SOUND_SHORTCUTS_BIT != 0,
            modal_shown: bits & MODAL_SHOWN_BIT != 0,
            band_hovered: bits & BAND_HOVERED_BIT != 0,
            menu_shown: bits & MENU_SHOWN_BIT != 0,
        }
    }

    /// Publishes the state after an editor update.
    pub fn store(&self, state: ShortcutState) {
        let bits = (u8::from(state.sound_shortcuts_enabled) * SOUND_SHORTCUTS_BIT)
            | (u8::from(state.modal_shown) * MODAL_SHOWN_BIT)
            | (u8::from(state.band_hovered) * BAND_HOVERED_BIT)
            | (u8::from(state.menu_shown) * MENU_SHOWN_BIT);
        self.0.store(bits, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_state_starts_like_a_fresh_editor_and_keeps_every_flag() {
        let shared = SharedShortcutState::default();
        assert_eq!(shared.load(), ShortcutState::default());
        for bits in 0..16_u8 {
            let state = ShortcutState {
                sound_shortcuts_enabled: bits & 1 != 0,
                modal_shown: bits & 2 != 0,
                band_hovered: bits & 4 != 0,
                menu_shown: bits & 8 != 0,
            };
            shared.store(state);
            assert_eq!(shared.load(), state);
        }
    }
}
