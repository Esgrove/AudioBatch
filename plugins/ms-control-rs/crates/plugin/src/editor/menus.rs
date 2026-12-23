//! The menu that is open over the editor.

use iced::{Point, Task};
use iced_baseview as iced;
use plugin_shared_ui::menu::{ContextMenu, MenuEvent, MenuItem};

use super::{EditorState, Message};

impl EditorState {
    /// Opens a menu at a place, after finishing any other edit.
    pub fn show_menu(&mut self, items: Vec<MenuItem<Message>>, anchor: Point) {
        if !self.sound.modal_shown() && self.sound.prepare_command().is_some() {
            self.menu = ContextMenu::new(items, anchor);
        }
    }

    /// Closes the menu and runs the chosen command.
    pub fn finish_menu(&mut self, event: MenuEvent<Message>) -> Task<Message> {
        self.menu = None;
        match event {
            MenuEvent::Chosen(message) => self.apply(message),
            MenuEvent::Dismissed => Task::none(),
        }
    }
}
