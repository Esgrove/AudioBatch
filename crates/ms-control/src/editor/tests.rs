//! Tests of the editor's commands, its window, and its saved choices, without a window or a GPU.

use std::cell::{Cell, RefCell};

use ms_control_dsp::{StripLayout, StripProcessor};
use plugin_shared_framework::{EditorGeometry, HostMenuAction, HostMenuItem, LogicalSize};
use plugin_shared_ui::test_support::missing_from_guide;

use super::scope::options::{ScopeChoices, ScopeToggles};
use super::*;
use crate::editor_preferences::ScopePreferences;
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
    /// Content size of the window.
    pub window: Cell<Size>,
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

/// The plain values of the switches that choose what plays.
#[derive(Debug, PartialEq, Eq)]
struct Audition {
    /// True while only the difference of the processing plays.
    delta: bool,
    /// Index of the selected Listen choice.
    listen: usize,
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
            self.window.set(Size::new(size.width as f32, size.height as f32));
        }
        !self.declines.get()
    }
}

impl Fixture {
    /// Opens an editor for parameters, as a host adapter does.
    pub fn new(parameters: Parameters) -> Self {
        let processor = StripProcessor::new();
        let geometry = Arc::new(EditorGeometry::new(&EDITOR_SIZES));
        let size = geometry.snapshot();
        let host = Rc::new(RecordingHost {
            window: Cell::new(Size::new(size.width as f32, size.height as f32)),
            geometry: Some(Arc::clone(&geometry)),
            ..RecordingHost::default()
        });
        let binding: Rc<dyn EditorBinding> = host.clone();
        let window = Rc::clone(&host);
        let state = EditorState::without_window(
            Arc::new(parameters),
            processor.shared(),
            geometry,
            binding,
            Box::new(move || window.window.get()),
        );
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

    /// Lets the user resize the window.
    pub fn resize(&mut self, width: f32, height: f32) {
        self.state.geometry.publish(LogicalSize {
            width: width.into(),
            height: height.into(),
        });
        self.host.window.set(Size::new(width, height));
        self.send(Message::Resize);
    }

    /// Returns the plain values of Delta and Listen.
    fn audition(&self) -> Audition {
        Audition {
            delta: self.state.is_on(DELTA_PARAMETER),
            listen: self.state.listen(),
        }
    }
}

/// Delta is one switch for the user, whichever parameter plays it, and one step of the history.
#[test]
fn delta_leaves_the_choice_of_listen_that_plays_it() {
    let mut editor = Fixture::new(Parameters::new());
    editor.send(Message::Delta);
    assert_eq!(editor.audition(), Audition { delta: true, listen: 0 });
    editor.send(Message::Delta);
    assert_eq!(
        editor.audition(),
        Audition {
            delta: false,
            listen: 0
        }
    );
    for switch in [0.0, 1.0] {
        editor.automate(DELTA_PARAMETER, switch);
        editor.automate(LISTEN_PARAMETER, 3.0);
        editor.host.gestures.borrow_mut().clear();
        editor.send(Message::Delta);
        assert_eq!(
            editor.audition(),
            Audition {
                delta: false,
                listen: 0
            }
        );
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
    assert_eq!(
        editor.audition(),
        Audition {
            delta: false,
            listen: 2
        }
    );
}

/// The band count changes the rows of the bands, and neither the window nor the place of any card.
#[test]
fn the_band_count_leaves_the_window_as_it_is() {
    let mut editor = Fixture::new(Parameters::new());
    let window = editor.host.window.get();
    let meters = editor.state.content_layout().meters;
    for (choice, bands) in [(1.0, 3), (2.0, 4), (0.0, 2)] {
        editor.automate(BAND_COUNT_PARAMETER, choice);
        let layout = editor.state.content_layout();
        assert_eq!(layout.controls.expect("controls").bands.rows.len(), bands);
        assert_eq!(layout.meters, meters);
    }
    assert_eq!(editor.host.window.get(), window);
    assert!(editor.host.resizes.borrow().is_empty());
}

/// The scope opens and closes inside the window at any size, so it works in a host that keeps the size.
#[test]
fn the_scope_opens_inside_the_window() {
    let mut editor = Fixture::new(Parameters::new());
    editor.host.declines.set(true);
    for (width, height) in [
        (740.0, 512.0),
        (873.4, 512.0),
        (1080.0, 512.0),
        (800.0, 900.5),
        (2040.0, 1200.0),
    ] {
        editor.resize(width, height);
        let geometry = editor.state.geometry.snapshot();
        let closed = editor.state.content_layout();
        for shown in [true, false] {
            editor
                .state
                .edit_preferences(|preferences| preferences.scope.shown = shown);
            editor.send(Message::Refresh);
            assert_eq!(editor.state.content_layout().scope.is_some(), shown);
            assert_eq!(editor.state.preferences().scope.shown, shown);
            assert_eq!(editor.state.geometry.snapshot(), geometry);
        }
        assert_eq!(editor.state.content_layout(), closed);
    }
    assert!(editor.host.resizes.borrow().is_empty());
}

/// A window that a host makes smaller than the smallest size shows a part of the content.
#[test]
fn a_window_below_the_limits_shows_a_part_of_the_content() {
    let editor = Fixture::new(Parameters::new());
    editor.host.window.set(Size::new(740.0, 512.0));
    let smallest = editor.state.content_layout();
    editor.host.window.set(Size::new(300.0, 200.0));
    assert_eq!(editor.state.content_layout(), smallest);
}

/// An open value entry is applied when the scope takes the place of its slider.
#[test]
fn a_hidden_value_entry_is_applied() {
    let mut editor = Fixture::new(Parameters::new());
    editor.resize(740.0, 512.0);
    editor.send(Message::Control(ControlMessage::NumericFocus(MID_PARAMETER)));
    editor.send(Message::Control(ControlMessage::NumericDraft(
        MID_PARAMETER,
        "-6".into(),
    )));
    assert!(!editor.state.sound.sound_shortcuts_enabled());
    editor
        .state
        .edit_preferences(|preferences| preferences.scope.shown = true);
    editor.send(Message::Refresh);
    assert!(editor.state.content_layout().controls.is_none());
    assert!((editor.state.sound.plain(MID_PARAMETER) + 6.0).abs() < 1.0e-6);
    assert!(editor.state.sound.sound_shortcuts_enabled());
}

/// A project that is restored while the editor is open brings its window size, which the host is asked for once.
#[test]
fn a_restored_project_sets_the_size_of_the_window() {
    let mut editor = Fixture::new(Parameters::new());
    editor.resize(1200.0, 700.0);
    let saved = LogicalSize {
        width: 900.25,
        height: 600.0,
    };
    editor.state.geometry.publish(saved);
    editor.restore(|preferences| preferences.meter_range = MeterRange::default().with_top(0));
    assert_eq!(*editor.host.resizes.borrow(), [saved]);
    assert_eq!(editor.host.window.get(), Size::new(900.25, 600.0));
    assert_eq!(editor.state.meters.range().top(), 0);
    // A project with the size of the window asks for nothing.
    editor.restore(|_| {});
    assert_eq!(editor.host.resizes.borrow().len(), 1);
    // A host that declines keeps its window, whose content still fits it.
    editor.host.declines.set(true);
    editor.state.geometry.publish(LogicalSize { height: 900.0, ..saved });
    editor.restore(|_| {});
    editor.send(Message::Refresh);
    assert_eq!(editor.host.resizes.borrow().len(), 2);
    assert_eq!(editor.state.content_layout().meters.card.height, 72.0 + 12.0);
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
/// The user guide names every parameter and every setting, so a new one needs its description.
#[test]
fn the_user_guide_names_every_control() {
    let choices = ScopeChoices::new(&ScopePreferences::default(), 0);
    let toggles = ScopeToggles::new(&ScopePreferences::default());
    let settings = [
        choices.layout.caption,
        choices.placement.caption,
        choices.display.caption,
        choices.rendering.caption,
        choices.colors.caption,
        choices.trace.caption,
        choices.persistence.caption,
        choices.gain.caption,
        choices.history_span.caption,
        toggles.shown.label,
        toggles.paused.label,
        toggles.frame_rate.label,
    ];
    let parameters = SOUND_SCHEMA.parameters.iter().map(|spec| spec.title);
    let missing = missing_from_guide(&crate::USER_GUIDE, parameters.chain(settings));
    assert!(missing.is_empty(), "{missing:?}");
}
