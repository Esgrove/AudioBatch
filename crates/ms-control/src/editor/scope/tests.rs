//! Tests of the scope's commands, its settings, and its place in the window, without a window or a GPU.

use ms_control_dsp::StripLayout;
use ms_control_dsp::scope::{ScopeColors, ScopeDisplay};
use plugin_shared_ui::interface::InterfaceChange;
use plugin_shared_ui::menu::{MenuEvent, MenuItem};
use plugin_shared_ui::particles::ParticleSource;
use plugin_shared_ui::theme_preference::EditorTheme;

use super::super::Message;
use super::super::tests::Fixture;
use super::options::{ScopeToggles, shown_display};
use super::*;
use crate::editor_preferences::{SCOPE_QUADRANT_COUNT, ScopePlacement, ScopePreferences, ScopeRendering};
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

/// The switch of Settings, the handle, and a restored project all open the same card.
#[test]
fn every_switch_opens_the_same_card() {
    let mut editor = Fixture::new(Parameters::new());
    for shown in [true, false, true, false] {
        let toggle = ScopeToggles::new(&editor.scope_preferences()).shown;
        assert_eq!(toggle.enabled, !shown);
        editor.send(toggle.message);
        assert_eq!(editor.state.content_layout().scope.is_some(), shown);
    }
    editor.restore(|preferences| preferences.scope.shown = true);
    assert!(editor.state.content_layout().scope.is_some());
}

/// The setting moves the open scope at once and is saved, and a closed scope only remembers it.
#[test]
fn the_placement_moves_the_open_scope() {
    let mut editor = Fixture::new(Parameters::new());
    editor.resize(1080.0, 760.0);
    editor.change(ScopeChange::Placement(ScopePlacement::Left));
    assert_eq!(editor.state.content_layout().scope, None);
    editor.change(ScopeChange::Shown(true));
    let mut places = Vec::new();
    for placement in [
        ScopePlacement::Left,
        ScopePlacement::Right,
        ScopePlacement::Below,
        ScopePlacement::Above,
    ] {
        editor.change(ScopeChange::Placement(placement));
        assert_eq!(editor.scope_preferences().placement, placement);
        let layout = editor.state.content_layout();
        assert!(layout.controls.is_some());
        let scope = layout.scope.expect("open scope");
        assert!(!places.contains(&scope), "{placement:?}");
        places.push(scope);
    }
}

/// In the grid every command acts on the selected quadrant, and the others keep their displays.
#[test]
fn commands_act_on_the_selected_quadrant() {
    let mut editor = Fixture::new(Parameters::new());
    editor.change(ScopeChange::Shown(true));
    editor.change(ScopeChange::Layout(ScopeLayout::Grid));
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

/// The card fits its buttons and a plot of a useful size in every window.
#[test]
fn the_card_fits_its_title_row() {
    let mut editor = Fixture::new(Parameters::new());
    editor.change(ScopeChange::Shown(true));
    for (width, height) in [(740.0, 512.0), (1026.0, 512.0), (740.0, 760.0), (2040.0, 1200.0)] {
        editor.resize(width, height);
        let card = editor.state.content_layout().scope.expect("open scope");
        let layout = ScopeCardLayout::new(card);
        assert!(layout.display.width >= 114.0);
        assert!(layout.plot.width >= 300.0 && layout.plot.height >= 190.0);
        assert!(layout.plot.is_within(&card) && layout.grid.is_within(&card));
    }
}

/// The audio thread copies its output only while an open scope moves, and the analysis exists only while it is open.
#[test]
fn a_scope_works_only_while_its_picture_moves() {
    let mut editor = Fixture::new(Parameters::new());
    let is_capturing = |editor: &Fixture| editor.state.shared.scope_stream().is_capturing();
    let is_running = |editor: &Fixture| editor.state.scope.feed.as_ref().map(|feed| feed.borrow().is_running());
    assert_eq!((is_capturing(&editor), is_running(&editor)), (false, None));
    editor.change(ScopeChange::Shown(true));
    assert_eq!((is_capturing(&editor), is_running(&editor)), (true, Some(true)));
    editor.change(ScopeChange::Paused(true));
    assert_eq!((is_capturing(&editor), is_running(&editor)), (false, Some(false)));
    editor.change(ScopeChange::Paused(false));
    editor.processor.set_layout(StripLayout::Mono);
    editor.send(Message::Refresh);
    assert_eq!((is_capturing(&editor), is_running(&editor)), (false, Some(false)));
    editor.processor.set_layout(StripLayout::MonoToStereo);
    editor.send(Message::Refresh);
    assert_eq!((is_capturing(&editor), is_running(&editor)), (true, Some(true)));
    editor.change(ScopeChange::Shown(false));
    assert_eq!((is_capturing(&editor), is_running(&editor)), (false, None));
}

/// The project decides whether the scope of a new editor is open.
#[test]
fn the_analysis_follows_the_project() {
    let parameters = Parameters::new();
    let mut preferences = parameters.editor.snapshot();
    preferences.scope.shown = true;
    assert!(parameters.editor.publish(preferences));
    let mut editor = Fixture::new(parameters);
    assert!(editor.state.shared.scope_stream().is_capturing());
    editor.restore(|preferences| preferences.scope.shown = false);
    assert!(editor.state.scope.feed.is_none());
    assert!(!editor.state.shared.scope_stream().is_capturing());
}

/// The analysis takes over the settings, the range of the meters, and the theme without a new picture.
#[test]
fn the_analysis_follows_the_settings() {
    let mut editor = Fixture::new(Parameters::new());
    editor.change(ScopeChange::Shown(true));
    let feed = Rc::clone(editor.state.scope.feed.as_ref().expect("open scope"));
    let settings = || feed.borrow().analysis().settings().clone();
    let dark = settings();
    assert_eq!(dark.panes.len(), 1);
    editor.change(ScopeChange::Layout(ScopeLayout::Grid));
    editor.change(ScopeChange::Colors(ScopeColors::Frequency));
    editor.send(Message::Interface(InterfaceChange::MeterTop(0)));
    editor.send(Message::Interface(InterfaceChange::Theme(EditorTheme::Light)));
    let light = settings();
    assert_eq!(light.panes.len(), SCOPE_QUADRANT_COUNT);
    assert_eq!(light.colors, ScopeColors::Frequency);
    assert_eq!(light.level_range.maximum_decibels.to_bits(), 0.0_f32.to_bits());
    assert_ne!(light.alert_color, dark.alert_color);
    editor.change(ScopeChange::Rendering(ScopeRendering::Solid));
    editor.change(ScopeChange::Persistence(2.0));
    let picture = feed.borrow().picture().configuration();
    assert!(picture.appearance.solid_rendering);
    assert_eq!(picture.appearance.persistence_seconds.to_bits(), 2.0_f32.to_bits());
}
