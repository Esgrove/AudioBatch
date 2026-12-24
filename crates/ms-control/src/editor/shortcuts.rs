//! Keyboard shortcuts and raw input events of the editor.

use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::{Event, Subscription, event, keyboard};
use iced_baseview as iced;
use plugin_shared_ui::ShortcutState;
use plugin_shared_ui::menu::{menu_uses_key, opens_menu};
use plugin_shared_ui::sound_editor::{ControlMessage, held_input_message};

use super::Message;
use crate::params::BYPASS_PARAMETER;

/// Listens to the shortcuts that no control used, to every release, and to the size of the window.
pub fn subscription() -> Subscription<Message> {
    Subscription::batch([
        iced::window_resized().map(|()| Message::Resize),
        event::listen_raw(|event, status, _| {
            if status == event::Status::Ignored {
                key_message(&event).or_else(|| release_message(&event))
            } else {
                release_message(&event)
            }
        }),
    ])
}

/// Returns whether the editor handles this key press, so the window keeps it from the host.
///
/// It reads the same table as the subscription,
/// with Tab for the focus and Escape while a dialog can close.
/// Keys that a focused control uses, such as digits in a value entry, stay in the editor without a claim.
/// The keys that open a menu do so unless a dialog is open, and an open menu alone takes its keys.
pub fn claims_key(key: &Key, modifiers: Modifiers, state: ShortcutState) -> bool {
    if state.menu_shown {
        return menu_uses_key(key);
    }
    if opens_menu(key, modifiers) {
        return !state.modal_shown;
    }
    match key {
        Key::Named(Named::Tab) => true,
        Key::Named(Named::Escape) => state.modal_shown,
        _ => shortcut_message(key, modifiers)
            .is_some_and(|message| !message.is_sound_shortcut() || state.sound_shortcuts_enabled),
    }
}

/// Returns the command of a key press that no control used.
fn key_message(event: &Event) -> Option<Message> {
    let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    if matches!(key, Key::Named(Named::Tab)) {
        return Some(Message::FocusNext(modifiers.shift()));
    }
    shortcut_message(key, *modifiers).map(|message| Message::Shortcut(Box::new(message)))
}

/// Returns the command of a shortcut.
fn shortcut_message(key: &Key, modifiers: Modifiers) -> Option<Message> {
    let Key::Character(character) = key else {
        return None;
    };
    if !modifiers.command() || modifiers.alt() {
        return None;
    }
    match (character.to_lowercase().as_str(), modifiers.shift()) {
        ("z", false) => Some(Message::Control(ControlMessage::Undo)),
        ("z", true) | ("y", false) => Some(Message::Control(ControlMessage::Redo)),
        ("b", false) => Some(Message::Control(ControlMessage::Toggle(BYPASS_PARAMETER))),
        ("d", false) => Some(Message::Delta),
        (",", false) => Some(Message::Settings),
        _ => None,
    }
}

/// Keeps gestures open while a button or key is held, and closes them after its release,
/// even when a control used the event.
fn release_message(event: &Event) -> Option<Message> {
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            ..
        }) => Some(Message::CloseDialog),
        _ => held_input_message(event).map(Message::Control),
    }
}

#[cfg(test)]
mod tests {
    use iced::mouse;

    use super::super::tests::Fixture;
    use super::*;
    use crate::params::{MID_PARAMETER, Parameters};

    /// Modifiers of a shortcut with the platform's command key.
    fn command(shift: bool) -> Modifiers {
        if shift {
            Modifiers::COMMAND | Modifiers::SHIFT
        } else {
            Modifiers::COMMAND
        }
    }

    /// Returns the press and the release of a named key without modifiers.
    fn key_events(named: Named) -> [Event; 2] {
        let key = Key::Named(named);
        let physical_key = keyboard::key::Physical::Unidentified(keyboard::key::NativeCode::Unidentified);
        [
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key.clone(),
                physical_key,
                location: keyboard::Location::Standard,
                modifiers: Modifiers::empty(),
                text: None,
                repeat: false,
            }),
            Event::Keyboard(keyboard::Event::KeyReleased {
                key: key.clone(),
                modified_key: key,
                physical_key,
                location: keyboard::Location::Standard,
                modifiers: Modifiers::empty(),
            }),
        ]
    }

    /// Key of a letter or sign.
    fn character(text: &str) -> Key {
        Key::Character(text.into())
    }

    /// Dialogs and value entry suppress the sound commands, and everything else reaches the host.
    #[test]
    fn claims_follow_the_state_of_the_editor() {
        let free = ShortcutState::default();
        let modal = ShortcutState {
            modal_shown: true,
            sound_shortcuts_enabled: false,
            ..free
        };
        for (key, shift) in [("z", false), ("Z", true), ("y", false), ("b", false), ("d", false)] {
            assert!(claims_key(&character(key), command(shift), free), "{key}");
            assert!(!claims_key(&character(key), command(shift), modal), "{key}");
            assert!(!claims_key(&character(key), Modifiers::empty(), free), "{key}");
        }
        for state in [free, modal] {
            assert!(claims_key(&character(","), command(false), state));
            assert!(claims_key(&Key::Named(Named::Tab), Modifiers::empty(), state));
        }
        for (key, shift) in [("y", true), ("b", true), ("d", true), ("s", false), (" ", false)] {
            assert!(!claims_key(&character(key), command(shift), free), "{key}");
        }
        assert!(!claims_key(&character("d"), command(false) | Modifiers::ALT, free));
        assert!(claims_key(&Key::Named(Named::Escape), Modifiers::empty(), modal));
        assert!(!claims_key(&Key::Named(Named::Escape), Modifiers::empty(), free));
        assert!(!claims_key(&Key::Named(Named::Space), Modifiers::empty(), free));
    }

    /// An open menu takes the keys that move and choose, and leaves every shortcut to the host.
    #[test]
    fn an_open_menu_takes_only_its_own_keys() {
        let menu = ShortcutState {
            menu_shown: true,
            ..ShortcutState::default()
        };
        for key in [Named::ArrowDown, Named::Enter, Named::Escape] {
            assert!(claims_key(&Key::Named(key), Modifiers::empty(), menu));
        }
        assert!(!claims_key(&character("z"), command(false), menu));
    }

    /// A key that is released while a button drags, such as Shift after a fine step, leaves the gesture to the button.
    #[test]
    fn a_released_key_leaves_a_drag_to_its_button() {
        let mut editor = Fixture::new(Parameters::new());
        for named in [Named::Shift, Named::Space] {
            editor.host.gestures.borrow_mut().clear();
            let [key_press, key_release] = key_events(named);
            editor.send(Message::Control(ControlMessage::Change(MID_PARAMETER, 0.25)));
            for (event, value) in [
                (Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), 0.5),
                (key_press, 0.6),
                (key_release, 0.7),
            ] {
                if let Some(message) = release_message(&event) {
                    editor.send(message);
                }
                editor.send(Message::Control(ControlMessage::Change(MID_PARAMETER, value)));
            }
            assert_eq!(*editor.host.gestures.borrow(), [MID_PARAMETER], "{named:?}");
            let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
            editor.send(release_message(&release).expect("release of the button"));
            assert!(!editor.state.sound.is_editing());
        }
    }

    /// The keys that open a menu have nothing to open over a dialog.
    #[test]
    fn the_menu_keys_open_no_menu_over_a_dialog() {
        let free = ShortcutState::default();
        let modal = ShortcutState {
            modal_shown: true,
            ..free
        };
        let key = Key::Named(Named::F10);
        assert!(claims_key(&key, Modifiers::SHIFT, free) && !claims_key(&key, Modifiers::empty(), free));
        assert!(!claims_key(&key, Modifiers::SHIFT, modal));
    }
}
