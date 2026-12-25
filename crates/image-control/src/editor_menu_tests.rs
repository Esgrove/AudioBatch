//! Tests of the context menus through production updates, without a host or a GPU.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::{Point, Rectangle, Size};
use iced_baseview as iced;
use image_control_dsp::AnalysisTap;
use plugin_shared_framework::{HostMenuAction, HostMenuItem};
use plugin_shared_ui::menu::{MenuEvent, MenuItem, MenuOpening};
use plugin_shared_ui::sound_editor::ControlMessage;

use super::super::{EditorBinding, EditorState, Message, claims_key};
use super::MenuTarget;
use crate::params::{
    BYPASS_PARAMETER, CROSSOVER_PARAMETERS, GAIN_PARAMETER, Parameters, SOLO_FIELD, band_parameter_id, parameter_spec,
};

/// Host with one menu command, which counts its gestures and menu calls.
#[derive(Default)]
struct MenuBinding {
    /// Parameters whose gestures ended.
    edits: RefCell<Vec<u32>>,
    /// Commands that ran.
    invoked: RefCell<Vec<HostMenuAction>>,
    /// Number of menus that closed without a command.
    dismissed: Cell<usize>,
}

impl EditorBinding for MenuBinding {
    fn begin_edit(&self, _: u32) {}
    fn set_value(&self, _: u32, _: f64) {}
    fn end_edit(&self, id: u32) {
        self.edits.borrow_mut().push(id);
    }
    fn host_menu(&self, id: u32) -> Option<Vec<HostMenuItem>> {
        Some(vec![HostMenuItem::Action {
            label: format!("Automate {id}"),
            enabled: true,
            checked: false,
            action: HostMenuAction::new(1, id),
        }])
    }
    fn invoke_host_menu(&self, action: HostMenuAction) -> bool {
        self.invoked.borrow_mut().push(action);
        true
    }
    fn dismiss_host_menu(&self) {
        self.dismissed.set(self.dismissed.get() + 1);
    }
}

/// Builds the production update owner without a window.
fn editor() -> (EditorState, Rc<MenuBinding>) {
    let binding = Rc::new(MenuBinding::default());
    let state = EditorState::for_host_test(
        Arc::new(Parameters::default()),
        image_control_dsp::Imager::new().shared(),
        binding.clone(),
    );
    (state, binding)
}

/// Returns an opening by a key, without a pressed position.
fn opening() -> MenuOpening {
    MenuOpening {
        anchor: Point::new(100.0, 100.0),
        press: None,
        bounds: Rectangle::new(Point::ORIGIN, Size::new(900.0, 300.0)),
    }
}

/// Opens the menu of an element, and returns the labels before the general rows.
fn open(state: &mut EditorState, target: MenuTarget, opening: MenuOpening) -> Vec<String> {
    let _ = state.update(Message::OpenMenu(target, opening));
    let labels: Vec<String> = state
        .menu
        .as_ref()
        .expect("open menu")
        .items()
        .iter()
        .map(|item| match item {
            MenuItem::Separator => "-".to_owned(),
            MenuItem::Title(label) | MenuItem::Action { label, .. } | MenuItem::Submenu { label, .. } => label.clone(),
        })
        .collect();
    let general = ["Theme", "Editor scale", "Settings...", "User guide"];
    assert!(labels.ends_with(&general.map(str::to_owned)), "{labels:?}");
    let mut own = labels[..labels.len() - general.len()].to_vec();
    assert_eq!(own.last().map(String::as_str), (!own.is_empty()).then_some("-"));
    own.pop();
    own
}

/// Finds a command by its label, also inside submenus.
fn command<'a>(items: &'a [MenuItem<Message>], wanted: &str) -> Option<&'a MenuItem<Message>> {
    items.iter().find_map(|item| match item {
        MenuItem::Action { label, .. } if label == wanted => Some(item),
        MenuItem::Submenu { items, .. } => command(items, wanted),
        _ => None,
    })
}

/// Chooses a command of the open menu.
fn choose(state: &mut EditorState, wanted: &str) {
    let menu = state.menu.as_ref().expect("open menu");
    let Some(MenuItem::Action {
        message, enabled: true, ..
    }) = command(menu.items(), wanted)
    else {
        panic!("no enabled command {wanted}");
    };
    let message = message.clone();
    let _ = state.update(Message::Menu(Box::new(MenuEvent::Chosen(message))));
    assert!(state.menu.is_none());
}

/// Reports whether a command of the open menu shows a check mark.
fn is_checked(state: &EditorState, wanted: &str) -> bool {
    let menu = state.menu.as_ref().expect("open menu");
    matches!(
        command(menu.items(), wanted),
        Some(MenuItem::Action { checked: true, .. })
    )
}

/// Every element lists its own rows before the general ones.
#[test]
fn every_element_offers_its_own_rows() {
    let (mut state, _) = editor();
    for (target, expected) in [
        (
            MenuTarget::Slider(GAIN_PARAMETER),
            vec!["Reset to default", "Edit value", "-", "Automate 0"],
        ),
        (MenuTarget::Correlation, vec!["Show band correlation", "Smooth numbers"]),
        (MenuTarget::History, vec!["Show history", "Span", "Traces"]),
        (
            MenuTarget::FullBandHistory,
            vec!["Show panel history", "Span", "Traces"],
        ),
        (MenuTarget::FullBandPanel, vec!["Show panel", "Show panel history"]),
        (
            MenuTarget::PeakMeters,
            vec!["Reset peak hold", "Meter range maximum", "Meter range minimum"],
        ),
        (MenuTarget::Toolbar, vec!["Show toolbar", "Reset strip height"]),
        (MenuTarget::Editor, vec![]),
    ] {
        let labels = open(&mut state, target, opening());
        let expected: Vec<String> = expected
            .into_iter()
            .map(|label| label.replace("Automate 0", &format!("Automate {GAIN_PARAMETER}")))
            .collect();
        assert_eq!(labels, expected, "{target:?}");
        let _ = state.update(Message::Menu(Box::new(MenuEvent::Dismissed)));
    }
    state.compact_bands = true;
    assert_eq!(open(&mut state, MenuTarget::Toolbar, opening()), ["Show toolbar"]);
}

/// A parameter menu resets, edits, and forwards to the host, and closes the menu of the host exactly once.
#[test]
fn parameter_menus_edit_the_parameter_and_run_host_commands() {
    let (mut state, binding) = editor();
    let default = parameter_spec(GAIN_PARAMETER).expect("gain").default_normalized;
    let _ = state.update(Message::Control(ControlMessage::Select(GAIN_PARAMETER, 0.25)));
    binding.edits.borrow_mut().clear();
    open(&mut state, MenuTarget::Slider(GAIN_PARAMETER), opening());
    choose(&mut state, "Reset to default");
    assert_eq!(state.parameters.get(GAIN_PARAMETER), Some(default));
    assert_eq!(*binding.edits.borrow(), [GAIN_PARAMETER]);
    let _ = state.update(Message::Control(ControlMessage::Undo));
    assert_eq!(state.parameters.get(GAIN_PARAMETER), Some(0.25));

    open(&mut state, MenuTarget::Slider(GAIN_PARAMETER), opening());
    assert_eq!(binding.dismissed.get(), 1);
    choose(&mut state, &format!("Automate {GAIN_PARAMETER}"));
    assert_eq!(*binding.invoked.borrow(), [HostMenuAction::new(1, GAIN_PARAMETER)]);
    assert_eq!(binding.dismissed.get(), 1, "the command released the menu of the host");

    open(&mut state, MenuTarget::Slider(GAIN_PARAMETER), opening());
    choose(&mut state, "Edit value");
    assert!(state.sound.draft_of(GAIN_PARAMETER).is_some());
    let _ = state.update(Message::OpenMenu(MenuTarget::Slider(GAIN_PARAMETER), opening()));
    assert!(state.menu.is_none(), "the value entry keeps its own right click");
    let _ = state.update(Message::OpenMenu(MenuTarget::Button(BYPASS_PARAMETER), opening()));
    assert!(state.menu.is_some() && state.sound.draft_of(GAIN_PARAMETER).is_none());
}

/// A press on the plot offers the band or the crossover there, which the commands then change.
#[test]
fn the_plot_menu_belongs_to_the_pressed_band_or_crossover() {
    let (mut state, binding) = editor();
    let bounds = opening().bounds;
    let pressed = |x: f32| MenuOpening {
        press: Some(Point::new(x, 150.0)),
        ..opening()
    };
    let labels = open(&mut state, MenuTarget::Spectrogram, pressed(60.0));
    assert_eq!(
        labels,
        [
            "Solo",
            "Link",
            "Reset band",
            "-",
            "Analyze",
            "Colours",
            "Frequency scale",
            "Rendering",
            "Persistence",
            "Contrast",
            "Maximize",
            "Position profile",
            "Profile range",
            "Stop analysis",
            "Hide",
            "Reset appearance"
        ]
    );
    let solo = band_parameter_id(0, SOLO_FIELD).expect("solo");
    choose(&mut state, "Solo");
    assert_eq!(state.parameters.get(solo), Some(1.0));
    open(&mut state, MenuTarget::Spectrogram, pressed(60.0));
    assert!(is_checked(&state, "Solo"));
    let linked = state.sound.rules.linked[0];
    choose(&mut state, "Link");
    assert_eq!(state.sound.rules.linked[0], !linked);

    // The slider and switch gestures share a single undo step.
    let swap = 36;
    let _ = state.update(Message::Control(ControlMessage::Toggle(swap)));
    let (mid, pan) = (
        band_parameter_id(0, 0).expect("mid"),
        band_parameter_id(0, 4).expect("pan"),
    );
    state.sound.rules.linked[0] = false;
    let _ = state.update(Message::Control(ControlMessage::Select(mid, 0.25)));
    let _ = state.update(Message::Control(ControlMessage::Select(pan, 0.75)));
    binding.edits.borrow_mut().clear();
    open(&mut state, MenuTarget::Spectrogram, pressed(60.0));
    choose(&mut state, "Reset band");
    for id in [mid, pan, swap] {
        let default = parameter_spec(id).expect("band field").default_normalized;
        assert_eq!(state.parameters.get(id), Some(default));
    }
    assert_eq!(state.parameters.get(solo), Some(1.0), "Solo is not reset");
    let mut edits = binding.edits.take();
    edits.sort_unstable();
    assert_eq!(edits, [mid, pan, swap], "one gesture each");
    let _ = state.update(Message::Control(ControlMessage::Undo));
    assert_eq!(state.parameters.get(mid), Some(0.25));
    assert_eq!(state.parameters.get(pan), Some(0.75));
    assert_eq!(state.parameters.get(swap), Some(1.0));

    let crossover = CROSSOVER_PARAMETERS[1];
    let _ = state.update(Message::Control(ControlMessage::Select(crossover, 0.5)));
    let line = (0..bounds.width as u16)
        .map(f32::from)
        .find(|&x| {
            let target = super::target_at(
                Point::new(x, 150.0),
                bounds,
                state.plot_layout(),
                state.crossovers(),
                false,
            );
            target.marker == Some(1)
        })
        .expect("visible crossover");
    let labels = open(&mut state, MenuTarget::Spectrogram, pressed(line));
    assert_eq!(
        labels[..4],
        ["Reset crossover", "-", &format!("Automate {crossover}"), "-"]
    );
    choose(&mut state, "Reset crossover");
    assert_eq!(
        state.parameters.get(crossover),
        parameter_spec(crossover).map(|spec| spec.default_normalized)
    );
}

/// The plot menu shows the current appearance, and stopped analysis has no bands and no input to choose.
#[test]
fn the_plot_menu_follows_the_display_settings() {
    let (mut state, _) = editor();
    open(&mut state, MenuTarget::Spectrogram, opening());
    choose(&mut state, "2 s");
    assert!((state.shared.display_preferences().persistence_seconds - 2.0).abs() < f32::EPSILON);
    open(&mut state, MenuTarget::Spectrogram, opening());
    assert!(is_checked(&state, "2 s") && !is_checked(&state, "1 s"));
    choose(&mut state, "Input");
    assert_eq!(state.shared.analysis_tap(), AnalysisTap::Pre);
    let _ = state.update(Message::Persistence(0.45));
    open(&mut state, MenuTarget::Spectrogram, opening());
    for time in ["0.1 s", "0.3 s", "0.6 s", "1 s", "2 s", "3 s"] {
        assert!(!is_checked(&state, time), "{time} is not the persistence");
    }
    choose(&mut state, "Stop analysis");
    let pressed = MenuOpening {
        press: Some(Point::new(60.0, 150.0)),
        ..opening()
    };
    let labels = open(&mut state, MenuTarget::Spectrogram, pressed);
    assert_eq!(labels.first().map(String::as_str), Some("Colours"));
}

/// A recall closes the menu, because its rows described the replaced state, and drops a choice that came too late.
#[test]
fn a_recall_and_open_dialogs_leave_no_menu() {
    let (mut state, binding) = editor();
    open(&mut state, MenuTarget::Slider(GAIN_PARAMETER), opening());
    assert!(state.shortcut_state().menu_shown);
    assert!(state.parameters.restore(crate::params::Snapshot::default()));
    let _ = state.update(Message::Refresh);
    assert!(state.menu.is_none() && !state.shortcut_state().menu_shown);
    assert_eq!(binding.dismissed.get(), 1);
    let gain = state.parameters.get(GAIN_PARAMETER).expect("gain parameter");
    open(&mut state, MenuTarget::Slider(GAIN_PARAMETER), opening());
    assert!(state.parameters.restore(crate::params::Snapshot::default()));
    let late = Message::Control(ControlMessage::Select(GAIN_PARAMETER, 0.25));
    let _ = state.update(Message::Menu(Box::new(MenuEvent::Chosen(late))));
    assert_eq!(state.parameters.get(GAIN_PARAMETER), Some(gain));
    let _ = state.update(Message::Settings);
    let _ = state.update(Message::OpenMenu(MenuTarget::Editor, opening()));
    assert!(state.menu.is_none(), "Settings covers the editor");
}

/// The editor claims the keys that open a menu, and only the keys of the menu while one is open.
#[test]
fn key_claims_follow_the_menu() {
    let (mut state, _) = editor();
    let closed = state.shortcut_state();
    let none = Modifiers::empty();
    assert_eq!(
        claims_key(&Key::Named(Named::ContextMenu), none, closed),
        cfg!(target_os = "windows"),
        "only Windows keyboards have a menu key"
    );
    assert!(claims_key(&Key::Named(Named::F10), Modifiers::SHIFT, closed));
    assert!(!claims_key(&Key::Named(Named::ArrowDown), none, closed));
    open(&mut state, MenuTarget::Editor, opening());
    let shown = state.shortcut_state();
    for key in [Named::ArrowDown, Named::Enter, Named::Space, Named::Escape] {
        assert!(claims_key(&Key::Named(key), none, shown), "{key:?}");
    }
    assert!(!claims_key(&Key::Character("z".into()), Modifiers::COMMAND, shown));
}
