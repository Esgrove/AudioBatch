//! Tests of the scope's commands, its settings, and its place in the window, without a window or a GPU.

use ms_control_dsp::scope::{ScopeColors, ScopeDisplay};
use plugin_shared_ui::menu::{MenuEvent, MenuItem};

use super::super::Message;
use super::super::tests::Fixture;
use super::options::{ScopeToggles, shown_display};
use super::*;
use crate::editor_preferences::{DEFAULT_CONTROLS_WIDTH, SCOPE_QUADRANT_COUNT, ScopePreferences, ScopeRendering};
use crate::params::Parameters;

impl Fixture {
    /// Runs a command of the scope.
    pub fn scope(&mut self, message: ScopeMessage) {
        self.send(Message::Scope(message));
    }

    /// Changes a setting of the scope.
    pub fn change(&mut self, change: ScopeChange) {
        self.scope(ScopeMessage::Change(change));
    }

    /// Returns the saved settings of the scope.
    pub fn scope_preferences(&self) -> ScopePreferences {
        self.state.preferences().scope
    }
}

/// The settings belong to the project and change neither the sound nor its history.
#[test]
fn settings_stay_outside_the_sound() {
    let mut editor = Fixture::new(Parameters::new());
    let sound = editor.state.parameters.values();
    editor.change(ScopeChange::Colors(ScopeColors::Phase));
    editor.change(ScopeChange::Rendering(ScopeRendering::Solid));
    assert_eq!(editor.host.changes.get(), 2);
    editor.change(ScopeChange::Rendering(ScopeRendering::Solid));
    assert_eq!(editor.host.changes.get(), 2);
    assert_eq!(editor.scope_preferences().colors, ScopeColors::Phase);
    assert_eq!(editor.state.parameters.values(), sound);
    assert!(editor.host.gestures.borrow().is_empty());
    assert!(!editor.state.parameters.with_editing(|editing, _| editing.can_undo()));
}

/// The switch of Settings, the handle, and a restored project all open the same card, and closing it is exact.
#[test]
fn opening_and_closing_restores_the_width() {
    let mut editor = Fixture::new(Parameters::new());
    editor.resize(873.4);
    let closed = editor.window();
    for _ in 0..2 {
        let toggle = ScopeToggles::new(&editor.scope_preferences()).shown;
        assert!(!toggle.enabled);
        editor.send(toggle.message);
        assert!(editor.window()[0] > closed[0]);
        assert!(editor.state.content_layout().scope.is_some());
        let toggle = ScopeToggles::new(&editor.scope_preferences()).shown;
        assert!(toggle.enabled);
        editor.send(toggle.message);
        assert_eq!(editor.window(), closed);
        assert!(editor.state.content_layout().scope.is_none());
    }
    editor.restore(|preferences| preferences.scope.shown = true);
    assert!(editor.window()[0] > DEFAULT_CONTROLS_WIDTH);
}

/// In the grid every command acts on the selected quadrant, and the others keep their displays.
#[test]
fn commands_act_on_the_selected_quadrant() {
    let mut editor = Fixture::new(Parameters::new());
    editor.change(ScopeChange::Shown(true));
    let size = editor.window();
    editor.change(ScopeChange::Layout(ScopeLayout::Grid));
    assert_eq!(editor.window(), size);
    let before = editor.scope_preferences();
    assert_eq!(
        shown_display(&before, editor.state.scope.selected_quadrant),
        before.grid_displays[0]
    );
    editor.scope(ScopeMessage::Select(2));
    assert_eq!(editor.host.changes.get(), 2, "a selection is not saved");
    let next = options::stepped(&display_choice(&before, 2), true).expect("previous display");
    editor.send(next);
    let after = editor.scope_preferences();
    assert_eq!(before.grid_displays[2], ScopeDisplay::PositionHistogram);
    assert_eq!(after.grid_displays[2], ScopeDisplay::MidSideHistory);
    assert_eq!(after.display, before.display);
    for quadrant in [0, 1, 3] {
        assert_eq!(after.grid_displays[quadrant], before.grid_displays[quadrant]);
    }
}

/// A double click shows one quadrant alone, and another one brings the unchanged grid back.
#[test]
fn a_quadrant_expands_and_returns() {
    let mut editor = Fixture::new(Parameters::new());
    editor.change(ScopeChange::Layout(ScopeLayout::Grid));
    let grid = editor.scope_preferences();
    for quadrant in 0..SCOPE_QUADRANT_COUNT {
        editor.scope(ScopeMessage::Expand(quadrant));
        let single = editor.scope_preferences();
        assert_eq!(single.layout, ScopeLayout::Single);
        assert_eq!(single.display, grid.grid_displays[quadrant]);
        assert_eq!(single.grid_displays, grid.grid_displays);
        editor.scope(ScopeMessage::Expand(0));
        assert_eq!(editor.scope_preferences().layout, ScopeLayout::Grid);
    }
}

/// The name of the display opens a list below it, whose choice belongs to the quadrant that was selected.
#[test]
fn the_name_opens_the_list_of_displays() {
    let mut editor = Fixture::new(Parameters::new());
    editor.scope(ScopeMessage::ListDisplays);
    assert!(editor.state.menu.is_none(), "a closed scope has no list");
    editor.change(ScopeChange::Shown(true));
    editor.change(ScopeChange::Layout(ScopeLayout::Grid));
    editor.scope(ScopeMessage::Select(1));
    editor.scope(ScopeMessage::ListDisplays);
    assert!(editor.state.shortcut_state().menu_shown);
    let menu = editor.state.menu.clone().expect("list of displays");
    let rows: Vec<(&str, bool)> = menu
        .items()
        .iter()
        .filter_map(|item| match item {
            MenuItem::Action { label, checked, .. } => Some((label.as_str(), *checked)),
            _ => None,
        })
        .collect();
    assert_eq!(rows[2], ("Polar level", true));
    assert_eq!(rows.iter().filter(|(_, checked)| *checked).count(), 1);
    let Some(MenuItem::Action { message, .. }) = menu.items().first().cloned() else {
        unreachable!("a list has commands");
    };
    editor.send(Message::Menu(Box::new(MenuEvent::Chosen(message))));
    assert!(editor.state.menu.is_none());
    assert_eq!(editor.scope_preferences().grid_displays[1], ScopeDisplay::Lissajous);
    editor.scope(ScopeMessage::ListDisplays);
    editor.send(Message::Menu(Box::new(MenuEvent::Dismissed)));
    assert!(!editor.state.shortcut_state().menu_shown);
    editor.scope(ScopeMessage::ListDisplays);
    editor.restore(|_| {});
    assert!(editor.state.menu.is_none(), "a restored project closes the list");
}

/// The card of every band count fits its buttons and a plot of a useful size.
#[test]
fn the_card_fits_its_title_row() {
    let mut editor = Fixture::new(Parameters::new());
    editor.change(ScopeChange::Shown(true));
    for choice in [0.0, 1.0, 2.0] {
        editor.automate(crate::params::BAND_COUNT_PARAMETER, choice);
        let card = editor.state.content_layout().scope.expect("open scope");
        let layout = ScopeCardLayout::new(card);
        assert!(layout.display.width >= 100.0);
        assert!(layout.plot.width >= 300.0 && layout.plot.height >= 300.0);
        assert!(layout.plot.is_within(&card) && layout.rendering.is_within(&card));
    }
}
