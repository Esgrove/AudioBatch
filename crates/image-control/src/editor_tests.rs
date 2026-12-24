//! Hardware-free contracts for production editor commands, retained widgets, and host gesture ownership.

use std::cell::RefCell;

use iced::{Rectangle, Theme};
use image_control_dsp::AnalysisStatus;

use super::choices::crossover_choices;
use super::controls::{analysis_status_text, parameter_hint, parameter_input};
use super::*;
use crate::params::{GAIN_PARAMETER, MONO_PARAMETER};
use plugin_shared_ui::controls::{Chrome, Direction, Symbol};
use plugin_shared_ui::test_support::EventRenderer;

/// Shortcut state with every claim enabled, for checking which key combinations the editor claims.
const CLAIMING: ShortcutState = ShortcutState {
    sound_shortcuts_enabled: true,
    modal_shown: false,
    band_hovered: true,
    menu_shown: false,
};

/// Records the real editor's host callbacks without creating a native host or GPU device.
#[derive(Default)]
pub(super) struct RecordingBinding {
    pub(super) events: RefCell<Vec<(u32, Option<f64>, bool)>>,
    pub(super) resizes: RefCell<Vec<Size>>,
    pub(super) closed: std::cell::Cell<bool>,
    pub(super) close_on_begin: std::cell::Cell<bool>,
    pub(super) dirty_notifications: std::cell::Cell<usize>,
    pub(super) on_end: RefCell<Option<Box<dyn FnOnce()>>>,
}

/// Rejects automation admission while retaining observable gesture edges and attempted writes.
#[derive(Default)]
pub(super) struct RejectingBinding {
    recorded: RecordingBinding,
    attempts: RefCell<Vec<(u32, f64)>>,
}

impl EditorBinding for RecordingBinding {
    fn is_open(&self) -> bool {
        !self.closed.get()
    }
    fn begin_edit(&self, id: u32) {
        self.events.borrow_mut().push((id, None, true));
        if self.close_on_begin.get() {
            self.closed.set(true);
        }
    }
    fn set_value(&self, id: u32, value: f64) {
        self.events.borrow_mut().push((id, Some(value), false));
    }
    fn end_edit(&self, id: u32) {
        self.events.borrow_mut().push((id, None, false));
        let callback = self.on_end.borrow_mut().take();
        if let Some(callback) = callback {
            callback();
        }
    }
    fn mark_dirty(&self) {
        self.dirty_notifications.set(self.dirty_notifications.get() + 1);
    }
    fn request_resize(&self, width: u32, height: u32) -> bool {
        self.resizes.borrow_mut().push(Size::new(width as f32, height as f32));
        true
    }
}

impl EditorBinding for RejectingBinding {
    fn begin_edit(&self, id: u32) {
        self.recorded.begin_edit(id);
    }
    fn set_value(&self, id: u32, value: f64) {
        self.recorded.set_value(id, value);
    }
    fn publish_value(&self, _parameters: &plugin_shared_framework::ParameterStore, id: u32, value: f64) -> bool {
        self.attempts.borrow_mut().push((id, value));
        false
    }
    fn end_edit(&self, id: u32) {
        self.recorded.end_edit(id);
    }
}

/// Exercises the ordinary editor update path without opening the editor-owned analyzer consumer.
pub(super) fn editor() -> (EditorState, Rc<RecordingBinding>) {
    let binding = Rc::new(RecordingBinding::default());
    let mut state = EditorState::for_host_test(
        Arc::new(Parameters::default()),
        image_control_dsp::Imager::new().shared(),
        binding.clone(),
    );
    state.sound.rules.linked = [false; 4];
    (state, binding)
}

/// Routes actual events through retained production chrome, then the same raw-event subscription mapping.
pub(super) fn drive_chrome(
    state: &mut EditorState,
    chrome: Chrome<Message>,
    bounds: Rectangle,
    events: &[(iced::Event, iced::mouse::Cursor)],
) {
    let mut element: iced::core::Element<'_, Message, Theme, EventRenderer> = chrome.into();
    let mut tree = iced::advanced::widget::Tree::new(&element);
    let node = iced::advanced::layout::Node::new(bounds.size()).move_to(bounds.position());
    for (event, cursor) in events {
        let mut messages = Vec::new();
        element.as_widget_mut().update(
            &mut tree,
            event,
            iced::advanced::Layout::new(&node),
            *cursor,
            &EventRenderer,
            &mut iced::advanced::clipboard::Null,
            &mut iced::advanced::Shell::new(&mut messages),
            &iced::Rectangle::with_size(Size::new(4096.0, 4096.0)),
        );
        for message in messages {
            let _ = state.update(message);
        }
        if let Some(message) = release_message(event) {
            let _ = state.update(message);
        }
    }
}

/// Returns the press and the release of a named key without modifiers.
fn key_events(named: iced::keyboard::key::Named) -> [iced::Event; 2] {
    let key = iced::keyboard::Key::Named(named);
    let physical_key = iced::keyboard::key::Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified);
    [
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key.clone(),
            physical_key,
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::default(),
            text: None,
            repeat: false,
        }),
        iced::Event::Keyboard(iced::keyboard::Event::KeyReleased {
            key: key.clone(),
            modified_key: key,
            physical_key,
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::default(),
        }),
    ]
}

/// Local history survives editor replacement, while automation alone remains outside it.
#[test]
fn local_history_replays_only_touched_values_and_survives_editor_replacement() {
    let (mut state, binding) = editor();
    let original = state.parameters.get(GAIN_PARAMETER);
    let _ = state.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, 0.25)));
    let _ = state.update(Message::Control(ControlMessage::EndGesture));
    state.parameters.set(MONO_PARAMETER, 1.0);
    let parameters = Arc::clone(&state.parameters);
    let shared = Arc::clone(&state.shared);
    drop(state);
    let mut reopened = EditorState::for_host_test(parameters, shared, binding);
    let _ = reopened.update(Message::Control(ControlMessage::Undo));
    assert_eq!(reopened.parameters.get(GAIN_PARAMETER), original);
    assert_eq!(reopened.parameters.get(MONO_PARAMETER), Some(1.0));
    let _ = reopened.update(Message::Control(ControlMessage::Redo));
    assert_eq!(reopened.parameters.get(GAIN_PARAMETER), Some(0.25));
}

/// A/B preserves live audition and Link state and records switch/copy alongside local sound edits.
#[test]
fn comparisons_are_sound_only_and_metadata_copy_is_undoable() {
    let (mut state, _) = editor();
    state.parameters.set(GAIN_PARAMETER, 0.25);
    state.parameters.set(BYPASS_PARAMETER, 1.0);
    state.parameters.set(DELTA_PARAMETER, 1.0);
    state.parameters.set(9, 1.0);
    let _ = state.update(Message::Control(ControlMessage::Compare(1)));
    assert_eq!(state.parameters.get(GAIN_PARAMETER), Some(crate::params::NEUTRAL_GAIN));
    for id in [BYPASS_PARAMETER, DELTA_PARAMETER, 9] {
        assert_eq!(state.parameters.get(id), Some(1.0));
    }
    let _ = state.update(Message::Control(ControlMessage::Undo));
    assert_eq!(state.parameters.get(GAIN_PARAMETER), Some(0.25));
    assert_eq!(
        state
            .parameters
            .with_editing(|editing, snapshot| editing.comparison(snapshot))
            .active,
        0
    );
    let _ = state.update(Message::Control(ControlMessage::CopyComparison));
    let comparison = state
        .parameters
        .with_editing(|editing, snapshot| editing.comparison(snapshot));
    assert_eq!(comparison.slots[0], comparison.slots[1]);
    let _ = state.update(Message::Control(ControlMessage::Undo));
    let comparison = state
        .parameters
        .with_editing(|editing, snapshot| editing.comparison(snapshot));
    assert_ne!(comparison.slots[0], comparison.slots[1]);
}

/// Repeated replay retains accepted readback even when restoring an off-grid legacy value snaps once.
#[test]
fn repeated_history_replay_preserves_exact_accepted_grid_representation() {
    let (mut state, _) = editor();
    let mut legacy = state.parameters.snapshot();
    legacy.gain = 0.123_456_789;
    assert!(state.parameters.restore(legacy));
    let _ = state.update(Message::Refresh);
    let _ = state.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, 0.75)));
    let _ = state.update(Message::Control(ControlMessage::EndGesture));
    let _ = state.update(Message::Control(ControlMessage::Undo));
    let accepted = state.parameters.get(GAIN_PARAMETER).expect("accepted legacy undo");
    for _ in 0..8 {
        let _ = state.update(Message::Control(ControlMessage::Redo));
        assert_eq!(state.parameters.get(GAIN_PARAMETER), Some(0.75));
        let _ = state.update(Message::Control(ControlMessage::Undo));
        assert_eq!(
            state.parameters.get(GAIN_PARAMETER).expect("undo").to_bits(),
            accepted.to_bits()
        );
    }
}

/// Every user write reaches binding admission before touching authoritative sound parameters.
#[test]
fn rejected_transport_keeps_slider_numeric_and_toggle_sound_unchanged() {
    for (id, messages) in [
        (
            GAIN_PARAMETER,
            vec![
                Message::Control(ControlMessage::Change(GAIN_PARAMETER, 0.25)),
                Message::Control(ControlMessage::EndGesture),
            ],
        ),
        (
            GAIN_PARAMETER,
            vec![
                Message::Control(ControlMessage::NumericDraft(GAIN_PARAMETER, "6 dB".into())),
                Message::Control(ControlMessage::NumericCommit(GAIN_PARAMETER)),
            ],
        ),
        (
            MONO_PARAMETER,
            vec![Message::Control(ControlMessage::Toggle(MONO_PARAMETER))],
        ),
    ] {
        let binding = Rc::new(RejectingBinding::default());
        let parameters = Arc::new(Parameters::new());
        let before = serde_json::to_vec(&parameters.snapshot()).expect("sound");
        let mut state = EditorState::for_host_test(
            Arc::clone(&parameters),
            image_control_dsp::Imager::new().shared(),
            binding.clone(),
        );
        for message in messages {
            let _ = state.update(message);
        }
        assert_eq!(serde_json::to_vec(&parameters.snapshot()).expect("sound"), before);
        assert_eq!(binding.attempts.borrow().len(), 1);
        assert_eq!(binding.attempts.borrow().first().map(|(id, _)| *id), Some(id));
        assert_eq!(*binding.recorded.events.borrow(), [(id, None, true), (id, None, false)]);
        assert!(!state.sound.is_editing());
    }
}

/// Rejection applies to both captured Link participants and drop still closes their exact gestures.
#[test]
fn rejected_transport_keeps_linked_sound_unchanged_and_drop_balances_gestures() {
    let binding = Rc::new(RejectingBinding::default());
    let parameters = Arc::new(Parameters::new());
    let before = serde_json::to_vec(&parameters.snapshot()).expect("sound");
    let mid = band_parameter_id(0, 0).expect("Mid");
    let side = band_parameter_id(0, 1).expect("Side");
    let mut state = EditorState::for_host_test(
        Arc::clone(&parameters),
        image_control_dsp::Imager::new().shared(),
        binding.clone(),
    );
    let _ = state.update(Message::Link(0, true));
    let _ = state.update(Message::Control(ControlMessage::Change(mid, 0.75)));
    assert_eq!(serde_json::to_vec(&parameters.snapshot()).expect("sound"), before);
    assert_eq!(
        binding.attempts.borrow().iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [mid, side]
    );
    drop(state);
    assert_eq!(
        *binding.recorded.events.borrow(),
        [
            (mid, None, true),
            (side, None, true),
            (side, None, false),
            (mid, None, false)
        ]
    );
    assert_eq!(serde_json::to_vec(&parameters.snapshot()).expect("sound"), before);
}

#[test]
fn unchanged_notifications_and_reverted_typing_preserve_newer_automation() {
    let (mut state, binding) = editor();
    let _ = state.update(Message::Control(ControlMessage::NumericFocus(GAIN_PARAMETER)));
    let initial = state.sound.numeric_draft().expect("draft").text.clone();
    assert!(state.parameters.set(GAIN_PARAMETER, 0.25));
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(
        GAIN_PARAMETER,
        initial.clone(),
    )));
    let _ = state.update(Message::Control(ControlMessage::NumericCommit(GAIN_PARAMETER)));
    assert_eq!(state.parameters.get(GAIN_PARAMETER), Some(0.25));
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(
        GAIN_PARAMETER,
        "6 dB".into(),
    )));
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(GAIN_PARAMETER, initial)));
    let _ = state.update(Message::Control(ControlMessage::NumericBlur(GAIN_PARAMETER)));
    assert_eq!(state.parameters.get(GAIN_PARAMETER), Some(0.25));
    assert!(binding.events.borrow().is_empty());
}

#[test]
fn settings_excludes_background_numeric_edits_and_traversal() {
    let (mut state, binding) = editor();
    let _ = state.update(Message::Settings);
    let _ = state.update(Message::FocusNext(false));
    let _ = state.update(Message::Control(ControlMessage::NumericFocus(GAIN_PARAMETER)));
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(
        GAIN_PARAMETER,
        "6 dB".into(),
    )));
    let _ = state.update(Message::Control(ControlMessage::NumericCommit(GAIN_PARAMETER)));
    assert!(state.sound.numeric_draft().is_none());
    assert!(binding.events.borrow().is_empty());
}

/// Preset text fields traverse normally while the modal barrier keeps sound fields unavailable.
#[test]
fn presets_allow_modal_traversal_and_reject_background_numeric_entry() {
    let (mut state, binding) = editor();
    state.sound.presets.shown = true;
    assert_eq!(state.update(Message::FocusNext(false)).units(), 1);
    assert_eq!(state.update(Message::FocusNext(true)).units(), 1);
    state.sound.settings_shown = true;
    assert_eq!(state.update(Message::FocusNext(false)).units(), 1);
    for message in [
        Message::Control(ControlMessage::NumericFocus(GAIN_PARAMETER)),
        Message::Control(ControlMessage::NumericDraft(GAIN_PARAMETER, "6 dB".into())),
        Message::Control(ControlMessage::NumericCommit(GAIN_PARAMETER)),
    ] {
        let _ = state.update(message);
    }
    assert!(state.sound.numeric_draft().is_none());
    assert!(binding.events.borrow().is_empty());
}

/// Global sound shortcuts never escape a modal dialog or an unfinished parameter text draft.
#[test]
fn sound_shortcuts_leave_modal_dialogs_and_text_drafts_unchanged() {
    for context in 0..3 {
        let (mut state, binding) = editor();
        let _ = state.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, 0.25)));
        let _ = state.update(Message::Control(ControlMessage::EndGesture));
        state.plot_band = Some(0);
        match context {
            0 => state.sound.settings_shown = true,
            1 => state.sound.presets.shown = true,
            _ => {
                let _ = state.update(Message::Control(ControlMessage::NumericDraft(
                    GAIN_PARAMETER,
                    "6 dB".into(),
                )));
            }
        }
        let before = serde_json::to_vec(&state.parameters.snapshot()).expect("sound");
        let callback_count = binding.events.borrow().len();
        for command in [
            Message::Control(ControlMessage::Undo),
            Message::Control(ControlMessage::Redo),
            Message::SoloHovered,
            Message::Control(ControlMessage::Toggle(BYPASS_PARAMETER)),
            Message::Control(ControlMessage::Toggle(DELTA_PARAMETER)),
        ] {
            let _ = state.update(Message::Shortcut(Box::new(command)));
        }
        assert_eq!(serde_json::to_vec(&state.parameters.snapshot()).expect("sound"), before);
        assert_eq!(binding.events.borrow().len(), callback_count);
        if context == 2 {
            assert_eq!(state.sound.numeric_draft().expect("draft").text, "6 dB");
        }
    }
}

/// Pointer-driven actions still resolve a draft before applying the requested sound command.
#[test]
fn direct_sound_actions_commit_drafts_without_global_shortcut_suppression() {
    let (mut state, binding) = editor();
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(
        GAIN_PARAMETER,
        "6 dB".into(),
    )));
    let _ = state.update(Message::Control(ControlMessage::Toggle(MONO_PARAMETER)));
    assert!(state.sound.numeric_draft().is_none());
    assert!(state.parameters.get(MONO_PARAMETER).expect("Mono") >= 0.5);
    assert!((state.sound.plain(GAIN_PARAMETER) - 6.0).abs() < 0.000_001);
    assert_eq!(
        binding
            .events
            .borrow()
            .iter()
            .filter(|(_, value, _)| value.is_some())
            .count(),
        2
    );
}

#[test]
fn reentrant_removal_during_begin_rejects_parameter_publication() {
    let (mut state, binding) = editor();
    binding.close_on_begin.set(true);
    let before = state.parameters.snapshot();
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(
        GAIN_PARAMETER,
        "6 dB".into(),
    )));
    let _ = state.update(Message::Control(ControlMessage::NumericCommit(GAIN_PARAMETER)));
    assert_eq!(
        serde_json::to_vec(&state.parameters.snapshot()).expect("state"),
        serde_json::to_vec(&before).expect("state")
    );
    assert!(binding.events.borrow().iter().all(|(_, value, _)| value.is_none()));
    assert!(!state.sound.is_editing());
}

#[test]
fn numeric_drafts_commit_once_and_link_at_commit_time() {
    let (mut state, binding) = editor();
    let mid = band_parameter_id(0, 0).expect("Mid");
    let side = band_parameter_id(0, 1).expect("Side");
    let _ = state.update(Message::Link(0, true));
    let _ = state.update(Message::Control(ControlMessage::NumericFocus(mid)));
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(mid, "-6 dB".into())));
    let _ = state.update(Message::Refresh);
    assert!(binding.events.borrow().is_empty());
    let _ = state.update(Message::Control(ControlMessage::NumericCommit(mid)));
    assert!((state.sound.plain(mid) + 6.0).abs() < 0.000_001);
    assert!((state.sound.plain(side) + 6.0).abs() < 0.000_001);
    assert!(!state.sound.is_editing());
    let count = binding.events.borrow().len();
    let _ = state.update(Message::Control(ControlMessage::NumericBlur(mid)));
    assert_eq!(binding.events.borrow().len(), count);
    let events = binding.events.borrow();
    assert_eq!(events.first(), Some(&(mid, None, true)));
    assert_eq!(events.last(), Some(&(mid, None, false)));
    assert_eq!(events.iter().filter(|(_, value, _)| value.is_some()).count(), 2);
}

#[test]
fn invalid_cancelled_and_clean_drafts_never_overwrite_automation() {
    let (mut state, binding) = editor();
    for draft in ["NaN", "inf", "1e999 dB", "garbage", ""] {
        let _ = state.update(Message::Control(ControlMessage::NumericDraft(
            GAIN_PARAMETER,
            draft.into(),
        )));
        let _ = state.update(Message::Control(ControlMessage::NumericCommit(GAIN_PARAMETER)));
        assert!(state.sound.numeric_draft().expect("invalid draft").invalid);
        let _ = state.update(Message::Control(ControlMessage::NumericBlur(GAIN_PARAMETER)));
        assert!(state.sound.numeric_draft().is_none());
    }
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(
        GAIN_PARAMETER,
        "6 dB".into(),
    )));
    assert!(state.parameters.set(GAIN_PARAMETER, 0.25));
    let _ = state.update(Message::Refresh);
    assert_eq!(state.sound.numeric_draft().expect("draft").text, "6 dB");
    let _ = state.update(Message::Control(ControlMessage::NumericCancel(GAIN_PARAMETER)));
    assert_eq!(state.parameters.get(GAIN_PARAMETER), Some(0.25));
    let _ = state.update(Message::Control(ControlMessage::NumericFocus(GAIN_PARAMETER)));
    assert!(state.parameters.set(GAIN_PARAMETER, 0.75));
    let _ = state.update(Message::Control(ControlMessage::NumericBlur(GAIN_PARAMETER)));
    assert_eq!(state.parameters.get(GAIN_PARAMETER), Some(0.75));
    assert!(binding.events.borrow().is_empty());
}

#[test]
fn numeric_special_values_and_interrupted_teardown_remain_local_until_commit() {
    let (mut state, binding) = editor();
    for (field, text, expected) in [
        (0, "-inf dB", 0.0),
        (2, "1.25", 0.625),
        (3, "25%", 0.125),
        (3, "100%", 0.5),
        (3, "200%", 1.0),
        (4, "C", 0.5),
        (4, "50L", 0.25),
    ] {
        let id = band_parameter_id(0, field).expect("band field");
        let (mut entry, _) = editor();
        let _ = entry.update(Message::Control(ControlMessage::NumericDraft(id, text.into())));
        let _ = entry.update(Message::Control(ControlMessage::NumericCommit(id)));
        assert_eq!(entry.parameters.get(id), Some(expected), "{text}");
    }
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(
        GAIN_PARAMETER,
        "6 dB".into(),
    )));
    drop(state);
    assert!(binding.events.borrow().is_empty());
}

#[test]
fn linked_gesture_captures_participants_until_release_even_when_link_changes() {
    let (mut state, binding) = editor();
    let mid = band_parameter_id(0, 0).expect("Mid");
    let side = band_parameter_id(0, 1).expect("Side");
    let _ = state.update(Message::Link(0, true));
    let _ = state.update(Message::Control(ControlMessage::Change(mid, 0.75)));
    let _ = state.update(Message::Link(0, false));
    let _ = state.update(Message::Control(ControlMessage::Change(mid, 0.5)));
    let _ = state.update(Message::Control(ControlMessage::EndGesture));
    let events = binding.events.borrow();
    let starts: Vec<_> = events
        .iter()
        .filter(|(_, value, begin)| value.is_none() && *begin)
        .map(|(id, _, _)| *id)
        .collect();
    let ends: Vec<_> = events
        .iter()
        .filter(|(_, value, begin)| value.is_none() && !*begin)
        .map(|(id, _, _)| *id)
        .collect();
    assert_eq!(starts, [mid, side]);
    assert_eq!(ends, [side, mid]);
    assert!((state.sound.plain(mid) - state.sound.plain(side)).abs() < 0.000_001);
    assert!((state.sound.plain(band_parameter_id(0, 2).expect("Width")) - 1.0).abs() < f64::EPSILON);
}

#[test]
fn keyboard_release_closes_real_edit_and_toggle_is_balanced() {
    let (mut state, binding) = editor();
    let key = iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowUp);
    let event = iced::Event::Keyboard(iced::keyboard::Event::KeyReleased {
        key: key.clone(),
        modified_key: key,
        physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::ArrowUp),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::default(),
    });
    let _ = state.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, 0.8)));
    let _ = state.update(release_message(&event).expect("key release"));
    assert!(!state.sound.is_editing());
    let _ = state.update(Message::Control(ControlMessage::Toggle(MONO_PARAMETER)));
    assert_eq!(binding.events.borrow().last(), Some(&(MONO_PARAMETER, None, false)));
    assert!(state.parameters.get(MONO_PARAMETER).expect("Mono") >= 0.5);
}

#[test]
fn automated_unordered_crossover_presentation_uses_the_same_ordering_as_audio() {
    let (state, binding) = editor();
    for (id, frequency) in CROSSOVER_PARAMETERS.into_iter().zip([5000.0, 100.0, 200.0]) {
        let spec = parameter_spec(id).expect("crossover");
        assert!(state.parameters.set(id, spec.plain_to_normalized(frequency)));
    }
    let expected = image_control_dsp::order_crossovers([5000.0, 100.0, 200.0]).expect("ordered");
    for (visible, ordered) in state.crossovers().into_iter().zip(expected) {
        assert!((visible - f64::from(ordered)).abs() < 0.001);
    }
    assert!(
        state
            .crossovers()
            .windows(2)
            .all(|pair| pair.first().expect("lower") < pair.get(1).expect("upper"))
    );
    assert!(binding.events.borrow().is_empty());
}

#[test]
fn marker_cannot_cross_its_neighbors_or_change_another_parameter() {
    let (mut state, binding) = editor();
    let id = CROSSOVER_PARAMETERS[1];
    let _ = state.update(Message::Control(ControlMessage::Change(id, 1.0)));
    assert!((state.sound.plain(id) - 5000.0 / f64::from(1.259_921_1_f32)).abs() < 0.001);
    assert!((state.sound.plain(CROSSOVER_PARAMETERS[0]) - 100.0).abs() < 0.001);
    assert!((state.sound.plain(CROSSOVER_PARAMETERS[2]) - 5000.0).abs() < 0.001);
    let _ = state.update(Message::Control(ControlMessage::EndGesture));
    assert!(binding.events.borrow().iter().all(|(changed, _, _)| *changed == id));
}

#[test]
fn divider_changes_layout_only_and_release_stops_dragging() {
    let (mut state, binding) = editor();
    let _ = state.update(Message::DividerStart(Point::new(500.0, 300.0)));
    let _ = state.update(Message::Pointer(Point::new(500.0, 280.0)));
    assert!((state.band_height - 324.0).abs() < f32::EPSILON);
    let _ = state.update(Message::Control(ControlMessage::EndGesture));
    let _ = state.update(Message::Pointer(Point::new(500.0, 200.0)));
    assert!((state.band_height - 324.0).abs() < f32::EPSILON);
    assert!(binding.events.borrow().is_empty());
}

/// A key that is released while a button drags, such as Shift after a fine step, ends neither the gesture nor the drag.
#[test]
fn a_released_key_leaves_a_drag_to_its_button() {
    let (mut state, binding) = editor();
    let press = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    let release = iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left));
    let raw = |state: &mut EditorState, event: &iced::Event| {
        if let Some(message) = release_message(event) {
            let _ = state.update(message);
        }
    };
    for named in [iced::keyboard::key::Named::Shift, iced::keyboard::key::Named::Space] {
        binding.events.borrow_mut().clear();
        let _ = state.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, 0.25)));
        raw(&mut state, &press);
        for (event, value) in key_events(named).iter().zip([0.5, 0.75]) {
            raw(&mut state, event);
            let _ = state.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, value)));
        }
        assert!(state.sound.is_editing());
        raw(&mut state, &release);
        assert!(!state.sound.is_editing());
        let edges = |wanted: bool| {
            let events = binding.events.borrow();
            events
                .iter()
                .filter(|(_, value, begin)| value.is_none() && *begin == wanted)
                .count()
        };
        assert_eq!((edges(true), edges(false)), (1, 1), "{named:?}");

        let height = state.band_height;
        let _ = state.update(Message::DividerStart(Point::new(500.0, 300.0)));
        raw(&mut state, &press);
        for event in key_events(named) {
            raw(&mut state, &event);
        }
        let _ = state.update(Message::Pointer(Point::new(500.0, 290.0)));
        assert!((state.band_height - height - 10.0).abs() < f32::EPSILON, "{named:?}");
        raw(&mut state, &release);
    }
}

#[test]
fn invalid_changes_and_automated_readback_do_not_create_host_gestures() {
    let (mut state, binding) = editor();
    for value in [f64::NAN, f64::INFINITY, -0.1, 1.1] {
        let _ = state.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, value)));
    }
    assert!(state.parameters.set(GAIN_PARAMETER, 0.1));
    let _ = state.update(Message::Refresh);
    assert!(binding.events.borrow().is_empty());
    assert!((state.sound.plain(GAIN_PARAMETER) + 20.4).abs() < 0.000_001);
}

#[test]
fn real_resize_grip_captures_motion_outside_bounds_and_host_resize_notifications() {
    let (mut state, binding) = editor();
    let bounds = layout::rect(982.0, 746.0, 18.0, 18.0);
    let press = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    let release = iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left));
    drive_chrome(
        &mut state,
        view::resize_grip(bounds.size()),
        bounds,
        &[
            (press, iced::mouse::Cursor::Available(Point::new(992.0, 754.0))),
            (
                iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                    position: Point::new(1092.0, 834.0),
                }),
                iced::mouse::Cursor::Unavailable,
            ),
        ],
    );
    assert_eq!(*binding.resizes.borrow(), [Size::new(1100.0, 844.0)]);
    let _ = state.update(Message::Resize);
    let _ = state.update(Message::Pointer(Point::new(1192.0, 934.0)));
    assert_eq!(binding.resizes.borrow().last(), Some(&Size::new(1200.0, 944.0)));
    let _ = state.update(release_message(&release).expect("raw release"));
    let _ = state.update(Message::Pointer(Point::new(1292.0, 1034.0)));
    assert_eq!(binding.resizes.borrow().len(), 2);
    assert!(binding.events.borrow().is_empty());
}

#[test]
fn real_disclosure_pointer_click_compacts_without_changing_sound_or_window() {
    let (mut state, binding) = editor();
    let before = state.parameters.snapshot();
    let bounds = layout::rect(476.0, 446.0, 48.0, 12.0);
    let cursor = iced::mouse::Cursor::Available(Point::new(500.0, 452.0));
    drive_chrome(
        &mut state,
        Chrome::new(
            Symbol::Disclosure(Direction::Up),
            bounds.size(),
            Some(Message::CompactBands),
            false,
        ),
        bounds,
        &[
            (
                iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
                cursor,
            ),
            (
                iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)),
                cursor,
            ),
        ],
    );
    assert!(state.compact_bands);
    assert_eq!(
        state.sections(state.size()).bands,
        layout::rect(8.0, 708.0, 932.0, 48.0)
    );
    assert_eq!(
        serde_json::to_vec(&state.parameters.snapshot()).expect("sound"),
        serde_json::to_vec(&before).expect("sound")
    );
    assert!(binding.resizes.borrow().is_empty());
    assert!(binding.events.borrow().is_empty());
}

#[test]
fn production_slider_routes_real_pointer_and_key_events_to_balanced_edits() {
    let (mut state, binding) = editor();
    let element: iced::core::Element<'_, Message, Theme, EventRenderer> =
        iced::core::Element::from(parameter_input(GAIN_PARAMETER, 0.5)).map(Message::Control);
    let mut tree_widget = iced::advanced::widget::Tree::new(&element);
    let node = iced::advanced::layout::Node::new(iced::Size::new(200.0, 26.0));
    let bounds = iced::Rectangle::with_size(iced::Size::new(200.0, 26.0));
    let cursor = iced::mouse::Cursor::Available(iced::Point::new(150.0, 13.0));
    let mut element = element;
    let mut clipboard = iced::advanced::clipboard::Null;
    let key = iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowUp);
    let events = [
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)),
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key.clone(),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::ArrowUp),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::default(),
            text: None,
            repeat: false,
        }),
        iced::Event::Keyboard(iced::keyboard::Event::KeyReleased {
            key: key.clone(),
            modified_key: key,
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::ArrowUp),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::default(),
        }),
    ];
    for event in events {
        let mut messages = Vec::new();
        let mut shell = iced::advanced::Shell::new(&mut messages);
        element.as_widget_mut().update(
            &mut tree_widget,
            &event,
            iced::advanced::Layout::new(&node),
            cursor,
            &EventRenderer,
            &mut clipboard,
            &mut shell,
            &bounds,
        );
        for message in messages {
            let _ = state.update(message);
        }
        if let Some(message) = release_message(&event) {
            let _ = state.update(message);
        }
    }
    assert!(!state.sound.is_editing());
    let callbacks = binding.events.borrow();
    assert_eq!(
        callbacks
            .iter()
            .filter(|(_, value, begin)| value.is_none() && *begin)
            .count(),
        2
    );
    assert_eq!(
        callbacks
            .iter()
            .filter(|(_, value, begin)| value.is_none() && !*begin)
            .count(),
        2
    );
    assert!(
        callbacks
            .iter()
            .any(|(_, value, _)| value.is_some_and(|value| (value - 0.75).abs() < 0.001))
    );
}

#[test]
fn analysis_status_is_explicit_and_preference_validation_keeps_sound_unchanged() {
    assert_eq!(analysis_status_text(AnalysisStatus::Waiting), Some("Waiting for audio"));
    assert!(analysis_status_text(AnalysisStatus::UnsupportedRate).is_some());
    assert!(analysis_status_text(AnalysisStatus::Failed).is_some());
    assert!(analysis_status_text(AnalysisStatus::Running).is_none());
    let (mut state, binding) = editor();
    let display = state.shared.display_preferences();
    let _ = state.update(Message::Persistence(f32::NAN));
    let _ = state.update(Message::Contrast(2.0));
    assert_eq!(state.shared.display_preferences(), display);
    assert!(binding.events.borrow().is_empty());
}

#[test]
fn value_readouts_follow_independent_parameter_domains() {
    for (id, normalized, expected) in [
        (GAIN_PARAMETER, 2.0 / 3.0, "0.0 dB"),
        (4, 0.0, "-inf dB"),
        (6, 0.5, "1.00"),
        (7, 0.0, "0%"),
        (8, 0.5, "C"),
        (8, 0.25, "50L"),
    ] {
        assert_eq!(
            plugin_shared_ui::controls::format_value(parameter_spec(id).expect("parameter"), normalized),
            expected
        );
    }
}

#[test]
fn raw_pointer_and_focus_loss_events_close_gestures() {
    for event in [
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)),
        iced::Event::Window(iced::window::Event::Unfocused),
    ] {
        assert!(matches!(
            release_message(&event),
            Some(Message::Control(ControlMessage::EndGesture))
        ));
    }
    assert!(release_message(&iced::Event::Mouse(iced::mouse::Event::CursorLeft)).is_none());
}

#[test]
fn marker_messages_use_registry_conversions_not_screen_units() {
    let Message::Control(ControlMessage::Change(id, normalized)) =
        plot_message(plot_overlay::PlotEvent::Change(1, 2000.0))
    else {
        panic!("change message")
    };
    assert_eq!(id, CROSSOVER_PARAMETERS[1]);
    let spec = parameter_spec(id).expect("crossover");
    assert_eq!(normalized.to_bits(), spec.plain_to_normalized(2000.0).to_bits());
    // The native float-skew round trip has float precision, not a double-precision frequency contract.
    assert!((spec.normalized_to_plain(normalized) - 2000.0).abs() <= 2000.0 * f64::from(f32::EPSILON) * 8.0);
}

/// Builds a logical character key as baseview reports it.
fn character_key(text: &str) -> Key {
    Key::Character(text.into())
}

/// The editor claims exactly its documented shortcuts from the host.
#[test]
fn key_claims_accept_exactly_the_editor_shortcuts() {
    let command = iced::keyboard::Modifiers::COMMAND;
    let none = iced::keyboard::Modifiers::empty();
    let shift = iced::keyboard::Modifiers::SHIFT;
    for (key, modifiers) in [
        (Key::Named(Named::F1), none),
        (character_key("s"), none),
        (character_key("S"), shift),
        (character_key("z"), command),
        (character_key("Z"), command | shift),
        (character_key("y"), command),
        (character_key("b"), command),
        (character_key("d"), command),
        (character_key(","), command),
        (Key::Named(Named::Tab), none),
        (Key::Named(Named::Tab), shift),
    ] {
        assert!(claims_key(&key, modifiers, CLAIMING), "{key:?} {modifiers:?}");
    }
    for (key, modifiers) in [
        (Key::Named(Named::Space), none),
        (character_key("1"), none),
        (Key::Named(Named::ArrowLeft), none),
        (Key::Named(Named::Enter), none),
        (Key::Named(Named::Escape), none),
        (character_key("z"), none),
        (character_key("x"), command),
        (character_key("s"), command),
        (character_key("s"), iced::keyboard::Modifiers::ALT),
    ] {
        assert!(!claims_key(&key, modifiers, CLAIMING), "{key:?} {modifiers:?}");
    }
}

/// Sound shortcuts reach the host while a dialog or text draft suppresses them, unlike F1 and Settings.
#[test]
fn key_claims_follow_sound_shortcut_suppression() {
    let command = iced::keyboard::Modifiers::COMMAND;
    let suppressed = ShortcutState {
        sound_shortcuts_enabled: false,
        ..CLAIMING
    };
    for key in ["z", "y", "b", "d"] {
        assert!(!claims_key(&character_key(key), command, suppressed), "{key}");
    }
    assert!(!claims_key(
        &character_key("s"),
        iced::keyboard::Modifiers::empty(),
        suppressed
    ));
    assert!(claims_key(
        &Key::Named(Named::F1),
        iced::keyboard::Modifiers::empty(),
        suppressed
    ));
    assert!(claims_key(&character_key(","), command, suppressed));
}

/// Solo and Escape are claimed only while they have a target in the editor.
#[test]
fn key_claims_require_a_hovered_band_for_solo_and_a_modal_for_escape() {
    let none = iced::keyboard::Modifiers::empty();
    let without_band = ShortcutState {
        band_hovered: false,
        ..CLAIMING
    };
    assert!(!claims_key(&character_key("s"), none, without_band));
    let modal = ShortcutState {
        modal_shown: true,
        ..CLAIMING
    };
    assert!(claims_key(&Key::Named(Named::Escape), none, modal));
}

/// The published shortcut state follows dialogs, drafts, and band hover through production updates.
#[test]
fn shortcut_state_tracks_dialogs_drafts_and_hover() {
    let (mut state, _) = editor();
    let initial = state.shortcut_state();
    assert!(initial.sound_shortcuts_enabled && !initial.modal_shown && !initial.band_hovered);
    state.plot_band = Some(1);
    assert!(state.shortcut_state().band_hovered);
    state.shortcuts_shown = true;
    let shown = state.shortcut_state();
    assert!(shown.modal_shown && shown.sound_shortcuts_enabled);
    let _ = state.update(Message::CloseSettings);
    assert!(!state.shortcut_state().modal_shown);
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(
        GAIN_PARAMETER,
        "6".into(),
    )));
    assert!(!state.shortcut_state().sound_shortcuts_enabled);
}

/// Phase and Slope are sound: each option writes one undoable edit, and the current one writes nothing.
/// The slope can be chosen while linear phase leaves it without an effect.
#[test]
fn the_crossover_choices_write_undoable_sound() {
    let (mut state, binding) = editor();
    let select = |state: &mut EditorState, row: usize, option: usize| {
        let message = crossover_choices(state)[row].options[option].message.clone();
        let _ = state.update(message);
    };
    let selected = |state: &EditorState| crossover_choices(state).map(|choice| (choice.selected, choice.active));
    assert_eq!(selected(&state), [(Some(0), true), (Some(0), false)]);
    select(&mut state, 0, 0);
    assert!(binding.events.borrow().is_empty());
    select(&mut state, 1, 1);
    assert_eq!(selected(&state), [(Some(0), true), (Some(1), false)]);
    select(&mut state, 0, 1);
    assert_eq!(selected(&state), [(Some(1), true), (Some(1), true)]);
    let _ = state.update(Message::Control(ControlMessage::Undo));
    let _ = state.update(Message::Control(ControlMessage::Undo));
    assert_eq!(selected(&state), [(Some(0), true), (Some(0), false)]);
}

/// Every visible slider carries its C++ tooltip, and each band field explains itself the same way in every band.
#[test]
fn parameter_sliders_carry_the_cpp_tooltips() {
    for id in [
        crate::params::GAIN_PARAMETER,
        crate::params::FULL_BAND_MID_PARAMETER,
        crate::params::FULL_BAND_SIDE_PARAMETER,
        crate::params::FULL_BAND_WIDTH_PARAMETER,
    ] {
        assert!(parameter_hint(id).is_some_and(|hint| hint.ends_with("Double-click to reset")));
    }
    for field in 0..5 {
        let first = parameter_hint(crate::params::band_parameter_id(0, field).expect("band field"));
        assert!(first.is_some(), "field {field} has a tooltip");
        for band in 1..4 {
            assert_eq!(
                parameter_hint(crate::params::band_parameter_id(band, field).expect("band field")),
                first
            );
        }
    }
    assert!(
        parameter_hint(crate::params::band_parameter_id(0, 3).expect("recover"))
            .is_some_and(|hint| hint.contains("no effect with Width at 1 or above"))
    );
    assert_eq!(parameter_hint(crate::params::BYPASS_PARAMETER), None);
}
