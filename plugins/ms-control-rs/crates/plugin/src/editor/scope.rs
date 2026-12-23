//! The stereo scope beside the controls: its card, its settings, and its commands.

mod card;
mod card_layout;
pub mod options;
mod plot;
mod step_area;
#[cfg(test)]
mod tests;

use iced::Point;
use iced_baseview as iced;
use plugin_shared_ui::menu::MenuItem;

use self::card_layout::ScopeCardLayout;
use self::options::{ScopeChange, display_choice};
use super::EditorState;
use crate::editor_preferences::ScopeLayout;

/// State of the scope that belongs to the open editor.
#[derive(Default)]
pub struct Scope {
    /// Quadrant that the title row, the keys, and the menus act on in the grid. A project never remembers it.
    selected_quadrant: usize,
}

/// Commands of the scope.
#[derive(Clone, Copy, Debug)]
pub enum ScopeMessage {
    /// Changes a saved setting.
    Change(ScopeChange),
    /// Selects a quadrant of the grid.
    Select(usize),
    /// Shows the display of a quadrant alone, or returns from the single display to the grid.
    Expand(usize),
    /// Opens the list of displays below their button.
    ListDisplays,
}

impl EditorState {
    /// Runs a command of the scope. Its settings belong to the project, and change neither the sound nor its history.
    pub fn update_scope(&mut self, message: ScopeMessage) {
        match message {
            ScopeMessage::Change(change) => self.edit_preferences(|preferences| change.apply(&mut preferences.scope)),
            ScopeMessage::Select(quadrant) => self.scope.selected_quadrant = quadrant,
            ScopeMessage::Expand(quadrant) => self.edit_preferences(|preferences| {
                let scope = &mut preferences.scope;
                scope.layout = match scope.layout {
                    ScopeLayout::Single => ScopeLayout::Grid,
                    ScopeLayout::Grid => {
                        scope.display = options::shown_display(scope, quadrant);
                        ScopeLayout::Single
                    }
                };
            }),
            ScopeMessage::ListDisplays => self.list_displays(),
        }
    }

    /// Opens the list of displays, whose choice acts on the quadrant that is selected now.
    fn list_displays(&mut self) {
        let Some(card) = self.content_layout().scope else {
            return;
        };
        let button = ScopeCardLayout::new(card).display;
        let displays = display_choice(&self.preferences().scope, self.scope.selected_quadrant);
        self.show_menu(
            MenuItem::options(displays),
            Point::new(button.x, button.y + button.height),
        );
    }
}
