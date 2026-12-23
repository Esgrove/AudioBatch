//! The stereo scope beside the controls: its picture, its card, its settings, and its commands.

mod card;
mod card_layout;
mod feed;
mod geometry;
mod guides;
mod histogram_line;
mod history_lanes;
pub mod options;
mod picture;
mod plot;
mod step_area;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use iced::Point;
use iced_baseview as iced;
use ms_control_dsp::scope::{LevelRange, ScopeSettings};
use plugin_shared_ui::menu::MenuItem;
use plugin_shared_ui::particles::ParticleAppearance;
use plugin_shared_ui::theme;

use self::card_layout::ScopeCardLayout;
pub use self::card_layout::quadrant_at;
use self::feed::{FeedSettings, ScopeFeed};
use self::options::{ScopeChange, display_choice};
use super::EditorState;
use crate::editor_preferences::{ScopeLayout, ScopeRendering};

/// State of the scope that belongs to the open editor.
#[derive(Default)]
pub struct Scope {
    /// Analysis and picture, which exist only while the scope is open.
    pub feed: Option<Rc<RefCell<ScopeFeed>>>,
    /// Quadrant that the title row, the keys, and the menus act on in the grid. A project never remembers it.
    pub selected_quadrant: usize,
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

    /// Starts, stops, or closes the analysis as the saved settings, the channels, and the theme ask for.
    /// The picture moves while the scope is open, not paused, and has a stereo output to show.
    pub fn follow_scope(&mut self) {
        let preferences = self.preferences();
        let scope = preferences.scope;
        let Some(card) = self.content_layout().scope.filter(|_| scope.shown) else {
            if let Some(feed) = self.scope.feed.take() {
                feed.borrow_mut().stop();
            }
            return;
        };
        let [red, green, blue, _] = theme::palette(&self.theme.current().iced_theme()).alert.into_linear();
        let analysis = ScopeSettings {
            panes: geometry::panes(&scope, ScopeCardLayout::new(card).plot.size()),
            colors: scope.colors,
            alert_color: [red, green, blue],
            trace: scope.trace,
            gain: scope.gain,
            persistence_seconds: scope.persistence_seconds,
            level_range: LevelRange {
                minimum_decibels: preferences.meter_range.bottom().into(),
                maximum_decibels: preferences.meter_range.top().into(),
            },
        };
        let appearance = ParticleAppearance {
            persistence_seconds: scope.persistence_seconds as f32,
            solid_rendering: scope.rendering == ScopeRendering::Solid,
        };
        let running = !scope.paused && self.effects().has_stereo_output();
        let feed = self.scope.feed.get_or_insert_with(|| {
            let feed = ScopeFeed::new(Arc::clone(&self.shared), analysis.clone(), appearance);
            Rc::new(RefCell::new(feed))
        });
        feed.borrow_mut().follow(FeedSettings {
            analysis,
            appearance,
            running,
        });
    }

    /// Opens the list of displays, whose choice acts on the quadrant that is selected now.
    fn list_displays(&mut self) {
        let Some(card) = self.content_layout().scope else {
            return;
        };
        let button = ScopeCardLayout::new(card).display;
        let displays = display_choice(&self.preferences().scope, self.scope.selected_quadrant);
        let anchor = Point::new(button.x, button.y + button.height);
        self.show_menu(anchor, |_| MenuItem::options(displays));
    }
}
