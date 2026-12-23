//! Tests of the editor's commands, its window, and its saved choices, without a window or a GPU.

use std::cell::{Cell, RefCell};

use ms_control_dsp::{StripLayout, StripProcessor};
use plugin_shared_framework::{EditorGeometry, HostMenuAction, HostMenuItem, LogicalSize};

use super::*;
use crate::params::{
    BAND_COUNT_PARAMETER, BYPASS_PARAMETER, MID_PARAMETER, PAN_PARAMETER, PHASE_PARAMETER, SOUND_SCHEMA,
};

/// Host that records what the editor asks of it.
#[derive(Default)]
pub struct RecordingHost {
    /// Parameters whose gestures began, in order.
    pub gestures: RefCell<Vec<u32>>,
    /// Requested window sizes.
    pub resizes: RefCell<Vec<LogicalSize>>,
    /// Whether the host declines the next sizes.
    pub declines: Cell<bool>,
    /// Number of times that the project changed outside the sound.
    pub changes: Cell<usize>,
    /// Commands of the host's own menu that ran.
    pub invoked: RefCell<Vec<HostMenuAction>>,
    /// Number of menus that closed without a command of the host.
    pub dismissals: Cell<usize>,
    /// Geometry that takes over the accepted sizes, as the host adapters do.
    pub geometry: Option<Arc<EditorGeometry>>,
}

/// Editor with everything that a test looks at.
pub struct Fixture {
    /// Editor without a window.
    pub state: EditorState,
    /// Its host.
    pub host: Rc<RecordingHost>,
    /// Processor of the instance.
    pub processor: StripProcessor,
}

impl EditorBinding for RecordingHost {
    fn begin_edit(&self, id: u32) {
        self.gestures.borrow_mut().push(id);
    }

    fn set_value(&self, _: u32, _: f64) {}

    fn end_edit(&self, _: u32) {}

    fn mark_dirty(&self) {
        self.changes.set(self.changes.get() + 1);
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
        self.dismissals.set(self.dismissals.get() + 1);
    }

    fn request_exact_resize(&self, size: LogicalSize) -> bool {
        self.resizes.borrow_mut().push(size);
        if let Some(geometry) = self.geometry.as_ref().filter(|_| !self.declines.get()) {
            geometry.publish(size);
        }
        !self.declines.get()
    }
}

impl Fixture {
    /// Opens an editor for parameters, as a host adapter does.
    pub fn new(parameters: Parameters) -> Self {
        let processor = StripProcessor::new();
        let geometry = Arc::new(EditorGeometry::new(&EDITOR_SIZES));
        prepare(&parameters, &geometry);
        let host = Rc::new(RecordingHost {
            geometry: Some(Arc::clone(&geometry)),
            ..RecordingHost::default()
        });
        let binding: Rc<dyn EditorBinding> = host.clone();
        let state = EditorState::without_window(Arc::new(parameters), processor.shared(), geometry, binding);
        Self { state, host, processor }
    }

    /// Applies one event.
    pub fn send(&mut self, message: Message) {
        let _ = self.state.update(message);
    }

    /// Writes the plain value of a parameter, as host automation does, and lets the editor notice.
    pub fn automate(&mut self, id: u32, plain: f64) {
        let spec = SOUND_SCHEMA.parameter(id).expect("parameter");
        assert!(self.state.parameters.set(id, spec.plain_to_normalized(plain)));
        self.send(Message::Refresh);
    }

    /// Changes the saved editor choices, as a restored project does, and lets the editor notice.
    pub fn restore(&mut self, edit: impl FnOnce(&mut EditorPreferences)) {
        let mut preferences = self.state.preferences();
        edit(&mut preferences);
        assert!(self.state.parameters.editor.publish(preferences));
        self.recall();
        self.send(Message::Refresh);
    }

    /// Recalls the default sound without telling the editor.
    pub fn recall(&self) {
        let sound = SOUND_SCHEMA
            .recalled_sound(SOUND_SCHEMA.version(), SOUND_SCHEMA.defaults(), None)
            .expect("default sound");
        self.state.parameters.recall(sound);
    }

    /// Lets the user resize the window to a width.
    pub fn resize(&mut self, width: f64) {
        let size = self.state.geometry.snapshot();
        self.state.geometry.publish(LogicalSize { width, ..size });
        self.send(Message::Resize);
    }

    /// Returns the size of the window as width and height.
    pub fn window(&self) -> [f64; 2] {
        let size = self.state.geometry.snapshot();
        [size.width, size.height]
    }

    /// Returns the plain values of Delta and Listen.
    fn delta_and_listen(&self) -> (bool, usize) {
        (self.state.is_on(DELTA_PARAMETER), self.state.listen())
    }
}

/// Delta is one switch for the user, whichever parameter plays it, and one step of the history.
#[test]
fn delta_leaves_the_choice_of_listen_that_plays_it() {
    let mut editor = Fixture::new(Parameters::new());
    editor.send(Message::Delta);
    assert_eq!(editor.delta_and_listen(), (true, 0));
    editor.send(Message::Delta);
    assert_eq!(editor.delta_and_listen(), (false, 0));
    for switch in [0.0, 1.0] {
        editor.automate(DELTA_PARAMETER, switch);
        editor.automate(LISTEN_PARAMETER, 3.0);
        editor.host.gestures.borrow_mut().clear();
        editor.send(Message::Delta);
        assert_eq!(editor.delta_and_listen(), (false, 0));
        let expected: &[u32] = if switch > 0.0 {
            &[DELTA_PARAMETER, LISTEN_PARAMETER]
        } else {
            &[LISTEN_PARAMETER]
        };
        assert_eq!(*editor.host.gestures.borrow(), expected);
    }
}

/// The segments show the choice that plays Delta as Stereo, and never offer it.
#[test]
fn listen_offers_three_choices() {
    let mut editor = Fixture::new(Parameters::new());
    for (value, selected) in [(0.0, 0), (1.0, 1), (2.0, 2), (3.0, 0)] {
        editor.automate(LISTEN_PARAMETER, value);
        let choice = choices::listen_choice(&editor.state);
        let labels: Vec<&str> = choice.options.iter().map(|option| option.label.as_ref()).collect();
        assert_eq!(labels, ["Stereo", "Mid", "Side"]);
        assert_eq!(choice.selected, Some(selected));
    }
    let side = choices::listen_choice(&editor.state).options.remove(2).message;
    editor.send(side);
    assert_eq!(editor.delta_and_listen(), (false, 2));
}

/// The height follows the band count, whoever changes it, and the limits fix it.
#[test]
fn the_window_follows_the_band_count() {
    let mut editor = Fixture::new(Parameters::new());
    let bands = |state: &EditorState| state.strip().band_count;
    for (choice, height) in [(0.0, 456.0), (1.0, 484.0), (2.0, 512.0)] {
        editor.automate(BAND_COUNT_PARAMETER, choice);
        assert_eq!(editor.window(), [800.0, height]);
        let limits = editor.state.geometry.limits();
        assert_eq!(f64::from(limits.minimum.height), height);
        assert_eq!(f64::from(limits.maximum.height), height);
        assert_eq!([limits.minimum.width, limits.maximum.width], [740, 1600]);
        assert_eq!(editor.state.content_layout().bands.rows.len(), bands(&editor.state));
    }
    let requests = editor.host.resizes.borrow().len();
    editor.send(Message::Refresh);
    assert_eq!(editor.host.resizes.borrow().len(), requests);
}

/// A window whose host keeps its height still shows the whole width, and asks only once.
#[test]
fn a_declined_height_is_not_asked_for_again() {
    let mut editor = Fixture::new(Parameters::new());
    editor.host.declines.set(true);
    editor.host.resizes.borrow_mut().clear();
    editor.automate(BAND_COUNT_PARAMETER, 2.0);
    editor.send(Message::Refresh);
    assert_eq!(editor.host.resizes.borrow().len(), 1);
    assert!(editor.window()[1] < 512.0);
}

/// The width that the user chooses belongs to the controls and to the project, and never goes beyond the limits.
#[test]
fn a_resized_window_sets_the_width_of_the_controls() {
    let mut editor = Fixture::new(Parameters::new());
    editor.resize(1000.0);
    assert_eq!(editor.state.preferences().controls_width, 1000.0);
    assert_eq!(editor.host.changes.get(), 1);
    editor.resize(1000.0);
    assert_eq!(editor.host.changes.get(), 1);
    editor.automate(BAND_COUNT_PARAMETER, 0.0);
    assert_eq!(editor.window()[0], 1000.0);
    editor.resize(2000.0);
    assert_eq!(editor.state.preferences().controls_width, 1600.0);
}

/// An open scope adds its width beside the controls, and closing it brings back the exact earlier width.
#[test]
fn the_scope_widens_the_window_and_gives_the_width_back() {
    let mut editor = Fixture::new(Parameters::new());
    editor.automate(BAND_COUNT_PARAMETER, 0.0);
    editor.resize(873.4);
    let show = |editor: &mut Fixture, shown| {
        editor
            .state
            .edit_preferences(|preferences| preferences.scope.shown = shown);
        editor.send(Message::Refresh);
    };
    show(&mut editor, true);
    assert_eq!(editor.window(), [873.4 + 366.0, 456.0]);
    assert_eq!(editor.state.geometry.limits().minimum.width, 1106);
    editor.automate(BAND_COUNT_PARAMETER, 2.0);
    assert_eq!(editor.window(), [873.4 + 422.0, 512.0]);
    editor.resize(900.25 + 422.0);
    show(&mut editor, false);
    assert_eq!(editor.window(), [900.25, 512.0]);
}

/// A host that keeps the width keeps the scope as it is.
#[test]
fn a_declined_width_leaves_the_scope_closed() {
    let mut editor = Fixture::new(Parameters::new());
    editor.host.declines.set(true);
    let limits = editor.state.geometry.limits();
    editor
        .state
        .edit_preferences(|preferences| preferences.scope.shown = true);
    editor.send(Message::Refresh);
    assert!(!editor.state.preferences().scope.shown);
    assert_eq!(editor.state.geometry.limits(), limits);
    assert_eq!(editor.state.preferences().controls_width, 800.0);
}

/// A restored project brings its own width, which the present window is not mistaken for.
#[test]
fn a_restored_project_sets_the_size_of_the_window() {
    let mut editor = Fixture::new(Parameters::new());
    editor.resize(1200.0);
    editor.restore(|preferences| {
        preferences.controls_width = 900.0;
        preferences.scope.shown = true;
        preferences.meter_range = MeterRange::default().with_top(0);
    });
    let layout = WindowLayout::of(&editor.state.parameters);
    let size = layout.size(900.0);
    assert_eq!(editor.window(), [size.width, size.height]);
    assert_eq!(editor.state.preferences().controls_width, 900.0);
    assert_eq!(editor.state.meters.range().top(), 0);
}

/// A new editor of a restored instance opens at the size of its layout.
#[test]
fn a_new_editor_opens_at_the_size_of_its_project() {
    let parameters = Parameters::new();
    let mut preferences = parameters.editor.snapshot();
    preferences.controls_width = 1000.0;
    preferences.scope.shown = true;
    assert!(parameters.editor.publish(preferences));
    let layout = WindowLayout::of(&parameters);
    let editor = Fixture::new(parameters);
    let size = layout.size(1000.0);
    assert_eq!(editor.window(), [size.width, size.height]);
    assert!(editor.host.resizes.borrow().is_empty());
}

/// Settings take the keys of the sound, and Escape closes them.
#[test]
fn dialogs_suppress_the_shortcuts_of_the_sound() {
    let mut editor = Fixture::new(Parameters::new());
    let bypass = || Message::Shortcut(Box::new(Message::Control(ControlMessage::Toggle(BYPASS_PARAMETER))));
    let delta = || Message::Shortcut(Box::new(Message::Delta));
    let settings = || Message::Shortcut(Box::new(Message::Settings));
    editor.send(settings());
    assert!(editor.state.shortcut_state().modal_shown);
    editor.send(bypass());
    editor.send(delta());
    assert!(!editor.state.is_on(BYPASS_PARAMETER) && !editor.state.is_on(DELTA_PARAMETER));
    editor.send(settings());
    assert!(!editor.state.sound.settings_shown);
    editor.send(settings());
    editor.send(Message::CloseDialog);
    assert!(!editor.state.shortcut_state().modal_shown);
    editor.send(bypass());
    editor.send(delta());
    assert!(editor.state.is_on(BYPASS_PARAMETER) && editor.state.is_on(DELTA_PARAMETER));
}

/// The settings of the editor belong to the project, apart from the theme, and change no sound.
#[test]
fn interface_settings_are_saved_without_a_sound_edit() {
    let mut editor = Fixture::new(Parameters::new());
    editor.send(Message::Interface(InterfaceChange::Scale(EditorScale::Percent150)));
    assert_eq!(editor.state.geometry.scale(), EditorScale::Percent150);
    editor.send(Message::Interface(InterfaceChange::MeterBottom(-60)));
    editor.send(Message::Interface(InterfaceChange::MeterTop(0)));
    let range = editor.state.preferences().meter_range;
    assert_eq!([range.bottom(), range.top()], [-60, 0]);
    assert_eq!(editor.state.meters.range(), range);
    assert_eq!(editor.host.changes.get(), 3);
    editor.send(Message::Interface(InterfaceChange::MeterTop(0)));
    assert_eq!(editor.host.changes.get(), 3);
    assert!(editor.host.gestures.borrow().is_empty());
}

/// The choices of the processing select their parameters, and name the ones without an effect.
#[test]
fn processing_choices_follow_the_channels_and_the_phase() {
    let mut editor = Fixture::new(Parameters::new());
    let active = |editor: &Fixture| {
        let [phase, slope] = choices::crossover_choices(&editor.state);
        [
            choices::pan_law_choice(&editor.state).active,
            phase.active,
            slope.active,
        ]
    };
    assert_eq!(active(&editor), [true, true, true]);
    let linear = choices::crossover_choices(&editor.state)[0].options[0].message.clone();
    editor.send(linear);
    assert_eq!(editor.state.sound.plain(PHASE_PARAMETER), 0.0);
    assert_eq!(active(&editor), [true, true, false]);
    editor.processor.set_layout(StripLayout::Mono);
    assert_eq!(active(&editor), [false, true, false]);
    let balance = choices::pan_law_choice(&editor.state).options.remove(1).message;
    editor.send(balance);
    assert!(editor.state.explanation(PAN_PARAMETER).contains("Balance"));
}

/// A slider that was held during a restore does not write into the restored sound.
#[test]
fn a_restore_ends_the_held_edit() {
    let mut editor = Fixture::new(Parameters::new());
    let default = SOUND_SCHEMA.parameter(MID_PARAMETER).expect("Mid").default_normalized;
    editor.send(Message::Control(ControlMessage::Begin(MID_PARAMETER)));
    editor.send(Message::Control(ControlMessage::Change(MID_PARAMETER, 0.2)));
    editor.restore(|_| {});
    editor.send(Message::Control(ControlMessage::Change(MID_PARAMETER, 0.3)));
    assert_eq!(editor.state.sound.normalized(MID_PARAMETER), default);
}
