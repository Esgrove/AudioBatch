//! Tests of the context menus through the updates of the editor, without a host or a GPU.

use std::time::Instant;

use iced::{Point, Rectangle, Size};
use iced_baseview as iced;
use ms_control_dsp::scope::ScopeDisplay;
use ms_control_dsp::{StripLayout, StripOffsets};
use plugin_shared_framework::HostMenuAction;
use plugin_shared_ui::menu::{MenuEvent, MenuItem, MenuOpening};
use plugin_shared_ui::sound_editor::ControlMessage;

use super::Message;
use super::menus::MenuTarget;
use super::scope::ScopeMessage;
use super::scope::options::ScopeChange;
use super::tests::Fixture;
use crate::editor_preferences::ScopeLayout;
use crate::params::{
    BAND_PARAMETERS, BYPASS_PARAMETER, CROSSOVER_PARAMETERS, MID_PARAMETER, PAN_PARAMETER, PHASE_PARAMETER, Parameters,
    SOUND_SCHEMA,
};

/// Rows that end every menu.
const GENERAL_ROWS: [&str; 4] = ["Theme", "Editor scale", "Settings...", "User guide"];
/// Rows of the scope.
const SCOPE_ROWS: [&str; 12] = [
    "Scope layout",
    "Scope placement",
    "Scope display",
    "Scope rendering",
    "Scope colours",
    "Scope trace",
    "Scope persistence",
    "Scope gain",
    "Scope history span",
    "Pause scope",
    "Show frame rate",
    "Hide scope",
];

impl Fixture {
    /// Opens the menu of an element without a press, and returns the labels before the general rows.
    fn open(&mut self, target: MenuTarget) -> Vec<String> {
        self.open_at(target, None)
    }

    /// Opens the menu of an element 300 by 200 in size, and returns the labels before the general rows.
    fn open_at(&mut self, target: MenuTarget, press: Option<Point>) -> Vec<String> {
        let opening = MenuOpening {
            anchor: Point::new(100.0, 100.0),
            press,
            bounds: Rectangle::new(Point::ORIGIN, Size::new(300.0, 200.0)),
        };
        self.send(Message::OpenMenu(target, opening));
        let mut labels: Vec<String> = self.items().iter().map(label).collect();
        let own = labels.len() - GENERAL_ROWS.len();
        assert_eq!(labels.split_off(own), GENERAL_ROWS);
        assert_eq!(labels.pop().as_deref(), (own > 0).then_some("-"));
        labels
    }

    /// Returns the rows of the open menu.
    fn items(&self) -> &[MenuItem<Message>] {
        self.state.menu.as_ref().expect("open menu").items()
    }

    /// Returns whether a row of the open menu can be chosen.
    fn is_enabled(&self, wanted: &str) -> bool {
        match row(self.items(), wanted).expect(wanted) {
            MenuItem::Action { enabled, .. } | MenuItem::Submenu { enabled, .. } => *enabled,
            MenuItem::Separator | MenuItem::Title(_) => false,
        }
    }

    /// Returns whether a command of the open menu shows a check mark.
    fn is_checked(&self, wanted: &str) -> bool {
        matches!(row(self.items(), wanted), Some(MenuItem::Action { checked: true, .. }))
    }

    /// Chooses a command of the open menu, which closes it.
    fn choose(&mut self, wanted: &str) {
        let Some(MenuItem::Action {
            message, enabled: true, ..
        }) = row(self.items(), wanted)
        else {
            panic!("no enabled command {wanted}");
        };
        let chosen = MenuEvent::Chosen(message.clone());
        self.send(Message::Menu(Box::new(chosen)));
        assert!(self.state.menu.is_none());
    }

    /// Returns the normalized value of a parameter.
    fn normalized(&self, id: u32) -> Option<f64> {
        self.state.parameters.get(id)
    }
}

/// Returns the text of a row, with a dash for a separator.
fn label(item: &MenuItem<Message>) -> String {
    match item {
        MenuItem::Separator => "-".to_owned(),
        MenuItem::Title(label) | MenuItem::Action { label, .. } | MenuItem::Submenu { label, .. } => label.clone(),
    }
}

/// Finds a row by its label, also inside submenus.
fn row<'a>(items: &'a [MenuItem<Message>], wanted: &str) -> Option<&'a MenuItem<Message>> {
    items.iter().find_map(|item| match item {
        MenuItem::Action { label, .. } | MenuItem::Submenu { label, .. } if label == wanted => Some(item),
        MenuItem::Submenu { items, .. } => row(items, wanted),
        _ => None,
    })
}

/// Every element lists its own rows before the general ones.
#[test]
fn every_element_offers_its_own_rows() {
    let mut editor = Fixture::new(Parameters::new());
    editor.change(ScopeChange::Shown(true));
    let [low, ..] = BAND_PARAMETERS;
    let [crossover, ..] = CROSSOVER_PARAMETERS;
    let slider = |id: u32| {
        let host = format!("Automate {id}");
        ["Reset to default", "Edit value", "-", &host]
            .map(str::to_owned)
            .to_vec()
    };
    let button = |id: u32| vec!["Reset to default".to_owned(), "-".to_owned(), format!("Automate {id}")];
    let rows = |rows: &[&str]| rows.iter().map(|&row| row.to_owned()).collect::<Vec<_>>();
    let crossovers = ["Crossover phase", "Crossover slope"];
    for (target, expected) in [
        (MenuTarget::Slider(MID_PARAMETER), slider(MID_PARAMETER)),
        (MenuTarget::Slider(low.width), slider(low.width)),
        (
            MenuTarget::Slider(PAN_PARAMETER),
            [slider(PAN_PARAMETER), rows(&["-", "Pan law"])].concat(),
        ),
        (
            MenuTarget::Slider(crossover),
            [slider(crossover), rows(&["-"]), rows(&crossovers)].concat(),
        ),
        (MenuTarget::Button(BYPASS_PARAMETER), button(BYPASS_PARAMETER)),
        (MenuTarget::Button(low.solo), button(low.solo)),
        (MenuTarget::Bands, [rows(&["Band count"]), rows(&crossovers)].concat()),
        (
            MenuTarget::PeakMeters,
            rows(&["Reset peak hold", "Meter range maximum", "Meter range minimum"]),
        ),
        (MenuTarget::ScopePlot, rows(&SCOPE_ROWS)),
        (MenuTarget::ScopeCard, rows(&SCOPE_ROWS)),
        (MenuTarget::ScopeColors, rows(&["Level", "Frequency", "Phase"])),
        (MenuTarget::ScopeRendering, rows(&["Particles", "Solid"])),
        (MenuTarget::Editor, Vec::new()),
    ] {
        assert_eq!(editor.open(target), expected, "{target:?}");
        editor.send(Message::Menu(Box::new(MenuEvent::Dismissed)));
    }
}

/// A parameter menu resets, edits, and forwards to the host, and closes the menu of the host exactly once.
#[test]
fn parameter_menus_edit_the_parameter_and_run_host_commands() {
    let mut editor = Fixture::new(Parameters::new());
    let default = SOUND_SCHEMA
        .parameter(MID_PARAMETER)
        .map(|spec| spec.default_normalized);
    editor.send(Message::Control(ControlMessage::Select(MID_PARAMETER, 0.25)));
    editor.open(MenuTarget::Slider(MID_PARAMETER));
    editor.choose("Reset to default");
    assert_eq!(editor.normalized(MID_PARAMETER), default);
    editor.send(Message::Control(ControlMessage::Undo));
    assert_eq!(editor.normalized(MID_PARAMETER), Some(0.25));
    assert_eq!(editor.host.dismissals.get(), 1);

    editor.open(MenuTarget::Slider(MID_PARAMETER));
    editor.choose(&format!("Automate {MID_PARAMETER}"));
    assert_eq!(*editor.host.invoked.borrow(), [HostMenuAction::new(1, MID_PARAMETER)]);
    assert_eq!(editor.host.dismissals.get(), 1, "the host released its own menu");

    editor.open(MenuTarget::Slider(MID_PARAMETER));
    editor.choose("Edit value");
    assert!(editor.state.sound.draft_of(MID_PARAMETER).is_some());
    let opening = MenuOpening {
        anchor: Point::ORIGIN,
        press: None,
        bounds: Rectangle::default(),
    };
    editor.send(Message::OpenMenu(MenuTarget::Slider(MID_PARAMETER), opening));
    assert!(editor.state.menu.is_none(), "the value entry keeps its own press");
    editor.open(MenuTarget::Button(BYPASS_PARAMETER));
    assert!(editor.state.sound.draft_of(MID_PARAMETER).is_none());
}

/// Settings without an effect are disabled as in Settings.
#[test]
fn rows_without_an_effect_are_disabled() {
    let mut editor = Fixture::new(Parameters::new());
    editor.open(MenuTarget::Bands);
    assert!(editor.is_enabled("Crossover slope"));
    editor.automate(PHASE_PARAMETER, 0.0);
    editor.open(MenuTarget::Bands);
    assert!(!editor.is_enabled("Crossover slope") && editor.is_enabled("Crossover phase"));
    editor.open(MenuTarget::Slider(PAN_PARAMETER));
    assert!(editor.is_enabled("Pan law"));
    editor.processor.set_layout(StripLayout::Mono);
    editor.open(MenuTarget::Slider(PAN_PARAMETER));
    assert!(!editor.is_enabled("Pan law"));
}

/// The scope offers its settings with the display of the pressed quadrant, and can be closed.
#[test]
fn the_scope_menu_belongs_to_the_pressed_quadrant() {
    let mut editor = Fixture::new(Parameters::new());
    editor.change(ScopeChange::Shown(true));
    editor.open(MenuTarget::ScopePlot);
    assert!(editor.is_checked("Lissajous"));
    assert!(editor.is_enabled("Scope gain") && !editor.is_enabled("Scope history span"));
    editor.choose("Grid");
    editor.open_at(MenuTarget::ScopePlot, Some(Point::new(250.0, 250.0)));
    assert!(editor.is_checked("Mid/Side history") && editor.is_enabled("Scope history span"));
    editor.choose("Polar level");
    let scope = editor.scope_preferences();
    assert_eq!(scope.grid_displays[3], ScopeDisplay::PolarLevel);
    assert_eq!(scope.layout, ScopeLayout::Grid);
    // A key has no position, so it acts on the quadrant of the last press.
    editor.scope(ScopeMessage::Select(1));
    editor.open(MenuTarget::ScopeCard);
    editor.choose("Lissajous");
    assert_eq!(editor.scope_preferences().grid_displays[1], ScopeDisplay::Lissajous);
    editor.open(MenuTarget::ScopeRendering);
    editor.choose("Solid");
    editor.open(MenuTarget::ScopePlot);
    assert!(editor.is_checked("Solid"));
    editor.choose("Pause scope");
    assert!(editor.scope_preferences().paused);
    editor.open(MenuTarget::ScopePlot);
    editor.choose("Hide scope");
    assert!(!editor.scope_preferences().shown);
}

/// Both peak meters forget what they hold.
#[test]
fn the_meter_menu_resets_the_held_peaks() {
    let mut editor = Fixture::new(Parameters::new());
    editor.processor.shared().set_metering_enabled(true);
    // A block publishes the readings of the one before it.
    for _ in 0..2 {
        editor.processor.begin_block(&StripOffsets::default());
        let _ = editor.processor.process_frame([0.5, 0.25]);
    }
    editor.state.meters.advance(Instant::now());
    assert!(editor.state.meters.held_peaks().iter().all(Option::is_some));
    editor.open(MenuTarget::PeakMeters);
    editor.choose("Reset peak hold");
    assert_eq!(editor.state.meters.held_peaks(), [None, None]);
    editor.open(MenuTarget::PeakMeters);
    editor.choose("0 dB");
    assert_eq!(editor.state.preferences().meter_range.top(), 0);
}

/// A recall closes the menu, because its rows described the replaced sound, and drops a choice that came too late.
#[test]
fn a_recall_and_open_dialogs_leave_no_menu() {
    let mut editor = Fixture::new(Parameters::new());
    editor.open(MenuTarget::Slider(MID_PARAMETER));
    assert!(editor.state.shortcut_state().menu_shown);
    editor.restore(|_| {});
    assert!(editor.state.menu.is_none() && !editor.state.shortcut_state().menu_shown);
    assert_eq!(editor.host.dismissals.get(), 1);
    let default = editor.normalized(MID_PARAMETER);
    editor.open(MenuTarget::Slider(MID_PARAMETER));
    editor.recall();
    let late = Message::Control(ControlMessage::Select(MID_PARAMETER, 0.25));
    editor.send(Message::Menu(Box::new(MenuEvent::Chosen(late))));
    assert_eq!(editor.normalized(MID_PARAMETER), default);
    editor.send(Message::Settings);
    let opening = MenuOpening {
        anchor: Point::ORIGIN,
        press: None,
        bounds: Rectangle::default(),
    };
    editor.send(Message::OpenMenu(MenuTarget::Editor, opening));
    assert!(editor.state.menu.is_none(), "Settings covers the editor");
}
