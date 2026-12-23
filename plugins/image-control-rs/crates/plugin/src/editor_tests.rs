//! Hardware-free contracts for production editor commands, retained widgets, and host gesture ownership.

use std::cell::RefCell;

use iced::widget::Space;
use iced::{Rectangle, Theme};
use image_control_dsp::AnalysisStatus;

use super::choices::{crossover_choices, display_choices, display_toggles};
use super::controls::{BandCorrelation, analysis_status_text, parameter_hint, parameter_input};
use super::*;
use crate::params::{GAIN_PARAMETER, MONO_PARAMETER};
use plugin_shared_framework::{EditorScale, MeterRange};
use plugin_shared_ui::controls::{Chrome, Direction, Symbol, control_input};
use plugin_shared_ui::meters::{CorrelationSource, PeakMeterWidget, PeakSignal};
use plugin_shared_ui::test_support::EventRenderer;
use plugin_shared_ui::theme_preference::EditorTheme;
// The radio row test needs debug assertions, so release test builds leave `radio_row` unused.
#[cfg(debug_assertions)]
use plugin_shared_ui::controls::radio_row;

/// Shortcut state with every claim enabled, for checking which key combinations the editor claims.
const CLAIMING: ShortcutState = ShortcutState {
    sound_shortcuts_enabled: true,
    modal_shown: false,
    band_hovered: true,
    menu_shown: false,
};

/// Records the real editor's host callbacks without creating a native host or GPU device.
#[derive(Default)]
struct RecordingBinding {
    events: RefCell<Vec<(u32, Option<f64>, bool)>>,
    resizes: RefCell<Vec<Size>>,
    closed: std::cell::Cell<bool>,
    close_on_begin: std::cell::Cell<bool>,
    dirty_notifications: std::cell::Cell<usize>,
    on_end: RefCell<Option<Box<dyn FnOnce()>>>,
}

/// Rejects automation admission while retaining observable gesture edges and attempted writes.
#[derive(Default)]
struct RejectingBinding {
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

/// Exercises the ordinary editor update path without opening the editor-owned analyzer consumer.
fn editor() -> (EditorState, Rc<RecordingBinding>) {
    let binding = Rc::new(RecordingBinding::default());
    let mut state = EditorState::for_host_test(
        Arc::new(Parameters::default()),
        image_control_dsp::Imager::new().shared(),
        binding.clone(),
    );
    state.sound.rules.linked = [false; 4];
    (state, binding)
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

/// Routes actual events through retained production chrome, then the same raw-event subscription mapping.
fn drive_chrome(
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
        layout::rect(8.0, 728.0, 932.0, 28.0)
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
fn real_preference_buttons_select_shared_state_without_sound_gestures() {
    let (mut state, binding) = editor();
    let before = serde_json::to_vec(&state.parameters.snapshot()).expect("sound");
    for message in [
        Message::Tap(AnalysisTap::Pre),
        Message::Settings,
        Message::Colour(ColourMode::Phase),
    ] {
        let content: iced::core::Element<'_, Message, Theme, EventRenderer> = Space::new().into();
        let mut element: iced::core::Element<'_, Message, Theme, EventRenderer> =
            control_input(content, 80.0, Some(message), false, theme::ColorRole::Accent).into();
        let mut tree = iced::advanced::widget::Tree::new(&element);
        let node = element.as_widget_mut().layout(
            &mut tree,
            &EventRenderer,
            &iced::advanced::layout::Limits::new(iced::Size::ZERO, iced::Size::new(80.0, 24.0)),
        );
        let bounds = iced::Rectangle::with_size(iced::Size::new(80.0, 24.0));
        for event in [
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)),
        ] {
            let mut messages = Vec::new();
            element.as_widget_mut().update(
                &mut tree,
                &event,
                iced::advanced::Layout::new(&node),
                iced::mouse::Cursor::Available(iced::Point::new(40.0, 12.0)),
                &EventRenderer,
                &mut iced::advanced::clipboard::Null,
                &mut iced::advanced::Shell::new(&mut messages),
                &bounds,
            );
            for message in messages {
                let _ = state.update(message);
            }
        }
    }
    assert_eq!(state.shared.analysis_tap(), AnalysisTap::Pre);
    assert_eq!(state.shared.display_preferences().color_mode, ColourMode::Phase);
    assert!(state.sound.settings_shown);
    assert!(binding.events.borrow().is_empty());
    assert_eq!(serde_json::to_vec(&state.parameters.snapshot()).expect("sound"), before);
    assert!(
        state
            .shared
            .set_display_preferences(image_control_dsp::DisplayPreferences::default())
    );
    state.shared.set_analysis_tap(AnalysisTap::Post);
    let _ = state.update(Message::Refresh);
    assert_eq!(state.shared.analysis_tap(), AnalysisTap::Post);
    assert_eq!(state.shared.display_preferences().color_mode, ColourMode::Frequency);
}

// Iced's null renderer, `()`, exists only with debug assertions, so release test builds skip this test.
#[cfg(debug_assertions)]
/// Clicks each option of a real settings radio row, laid out without measured text,
/// and returns the messages the clicks produce, in option order.
fn click_radio_options(element: &mut iced::core::Element<'_, Message, Theme, ()>, options: usize) -> Vec<Message> {
    let size = iced::Size::new(366.0, 28.0);
    let mut tree = iced::advanced::widget::Tree::new(&*element);
    let node = element.as_widget_mut().layout(
        &mut tree,
        &(),
        &iced::advanced::layout::Limits::new(iced::Size::ZERO, size),
    );
    let mut messages = Vec::new();
    // Without measured text each option is its 16-pixel indicator, the 6-pixel text gap, and the 16-pixel option gap.
    for option in 0..options {
        let x = (option as f32).mul_add(38.0, 112.0 + 8.0);
        let mut clicked = Vec::new();
        element.as_widget_mut().update(
            &mut tree,
            &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::advanced::Layout::new(&node),
            iced::mouse::Cursor::Available(Point::new(x, 14.0)),
            &(),
            &mut iced::advanced::clipboard::Null,
            &mut iced::advanced::Shell::new(&mut clicked),
            &iced::Rectangle::with_size(size),
        );
        assert_eq!(clicked.len(), 1, "option {option} sends one selection");
        messages.extend(clicked);
    }
    messages
}

// Iced's null renderer, `()`, exists only with debug assertions, so release test builds skip this test.
#[cfg(debug_assertions)]
/// Every option of a settings radio row selects its own value, and the selected option stays selected when clicked.
#[test]
fn settings_radio_options_select_their_values_and_keep_the_selection() {
    let (mut state, binding) = editor();
    let before = serde_json::to_vec(&state.parameters.snapshot()).expect("sound");
    let mut colour = radio_row(display_choices(state.shared.display_preferences()).colour, None);
    let messages = click_radio_options(&mut colour, 2);
    assert!(matches!(
        messages.as_slice(),
        [
            Message::Colour(ColourMode::Frequency),
            Message::Colour(ColourMode::Phase)
        ]
    ));
    for message in messages.into_iter().rev() {
        let _ = state.update(message);
    }
    assert_eq!(state.shared.display_preferences().color_mode, ColourMode::Frequency);

    let traces = image_control_dsp::HistoryTraces::ALL;
    let mut shows = radio_row(display_choices(state.shared.display_preferences()).history_traces, None);
    for message in click_radio_options(&mut shows, traces.len()) {
        let Message::HistoryTraces(choice) = message else {
            panic!("History shows sends its choice");
        };
        let _ = state.update(Message::HistoryTraces(choice));
        assert_eq!(state.shared.display_preferences().history_traces, choice);
    }

    for (choice, read) in [
        (
            (|choices| choices.frequency_scale) as fn(super::choices::DisplayChoices) -> _,
            (|display| display.mel_scale) as fn(image_control_dsp::DisplayPreferences) -> bool,
        ),
        (|choices| choices.rendering, |display| display.solid_rendering),
    ] {
        let mut row = radio_row(choice(display_choices(state.shared.display_preferences())), None);
        for message in click_radio_options(&mut row, 2) {
            let _ = state.update(message);
        }
        assert!(read(state.shared.display_preferences()));
        // Clicking the selected option again keeps it selected.
        for message in click_radio_options(&mut row, 2).into_iter().skip(1) {
            let _ = state.update(message);
        }
        assert!(read(state.shared.display_preferences()));
    }
    assert!(binding.events.borrow().is_empty());
    assert_eq!(serde_json::to_vec(&state.parameters.snapshot()).expect("sound"), before);
}

#[test]
fn maximized_plot_persists_without_changing_sound_or_analysis() {
    let (mut state, binding) = editor();
    let before = state.parameters.snapshot();
    let source = state.shared.analysis_generation();
    let _ = state.update(Message::MaximizeSpectrogram);
    assert!(state.maximize_spectrogram);
    assert!(state.parameters.layout.preferences().maximize_spectrogram);
    assert_eq!(
        serde_json::to_vec(&state.parameters.snapshot()).expect("sound"),
        serde_json::to_vec(&before).expect("sound")
    );
    assert_eq!(state.shared.analysis_generation(), source);
    assert!(binding.events.borrow().is_empty());
    assert_eq!(binding.dirty_notifications.get(), 1);
    let _ = state.update(Message::Refresh);
    assert_eq!(binding.dirty_notifications.get(), 1);
    let parameters = Arc::clone(&state.parameters);
    let shared = Arc::clone(&state.shared);
    drop(state);
    let mut state = EditorState::for_host_test(parameters, shared, binding.clone());
    assert!(state.maximize_spectrogram);
    let _ = state.update(Message::ResetAppearance);
    assert!(state.parameters.layout.preferences().maximize_spectrogram);
    let _ = state.update(Message::MaximizeSpectrogram);
    assert!(!state.parameters.layout.preferences().maximize_spectrogram);
    assert_eq!(binding.dirty_notifications.get(), 2);
}

/// Geometry changes close every captured parameter exactly once and preserve the accepted numeric edit.
#[test]
fn maximize_resolves_numeric_drafts_and_balances_linked_and_band_gestures() {
    let (mut state, binding) = editor();
    let _ = state.update(Message::Control(ControlMessage::NumericDraft(
        GAIN_PARAMETER,
        "6 dB".into(),
    )));
    let _ = state.update(Message::MaximizeSpectrogram);
    assert!(state.sound.numeric_draft().is_none());
    assert!(!state.sound.is_editing());
    assert!((state.sound.plain(GAIN_PARAMETER) - 6.0).abs() < 0.000_001);
    for event in [
        plot_overlay::PlotEvent::BeginGain(0, true),
        plot_overlay::PlotEvent::BeginBand(1),
    ] {
        let _ = state.update(Message::Link(0, true));
        let _ = state.update(Message::Plot(event));
        assert!(state.sound.is_editing());
        let _ = state.update(Message::MaximizeSpectrogram);
        assert!(!state.sound.is_editing());
        let callbacks = binding.events.borrow();
        for id in [GAIN_PARAMETER, 1, 2, 4, 5] {
            assert_eq!(
                callbacks
                    .iter()
                    .filter(|(parameter, value, begin)| *parameter == id && value.is_none() && *begin)
                    .count(),
                callbacks
                    .iter()
                    .filter(|(parameter, value, begin)| *parameter == id && value.is_none() && !*begin)
                    .count()
            );
        }
    }
}

/// Reentrant host recall or removal during a gesture end cancels the pending layout operation.
#[test]
fn maximize_does_not_overwrite_reentrant_restore_or_continue_after_close() {
    for restore in [true, false] {
        let (mut state, binding) = editor();
        let _ = state.update(Message::Control(ControlMessage::Begin(GAIN_PARAMETER)));
        let dirty_notifications = binding.dirty_notifications.get();
        if restore {
            let parameters = Arc::clone(&state.parameters);
            *binding.on_end.borrow_mut() = Some(Box::new(move || {
                assert!(parameters.restore(crate::params::Snapshot::default()));
            }));
        } else {
            let captured = Rc::clone(&binding);
            *binding.on_end.borrow_mut() = Some(Box::new(move || captured.closed.set(true)));
        }
        let _ = state.update(Message::MaximizeSpectrogram);
        assert!(!state.maximize_spectrogram);
        assert!(!state.parameters.layout.preferences().maximize_spectrogram);
        assert_eq!(binding.dirty_notifications.get(), dirty_notifications);
        assert!(!state.sound.is_editing());
    }
}

/// Missing current-schema layout properties reset a live maximized editor to fixed defaults.
#[test]
fn maximize_follows_project_recall_and_missing_property_defaults() {
    let instance = plugin_shared_framework::Instance::<crate::plugin::ImageControl>::new();
    let mut state = EditorState::for_host_test(
        Arc::clone(&instance.parameters),
        Arc::clone(&instance.shared),
        Rc::new(RecordingBinding::default()),
    );
    let document = serde_json::json!({
        "version": crate::params::SOUND_SCHEMA.version(),
        "parameters": {},
        "layout": { "maximize_spectrogram": true }
    });
    let bytes = serde_json::to_vec(&document).expect("project");
    crate::state::restore_bytes(&instance, &bytes).expect("recall");
    let _ = state.update(Message::Refresh);
    assert!(state.maximize_spectrogram);
    let bytes = serde_json::to_vec(&serde_json::json!({
        "version": crate::params::SOUND_SCHEMA.version(),
        "parameters": {},
        "layout": { "compact_bands": true }
    }))
    .expect("sparse project");
    crate::state::restore_bytes(&instance, &bytes).expect("recall");
    let _ = state.update(Message::Refresh);
    assert!(!state.maximize_spectrogram);
    assert!(state.compact_bands);
}

/// A timer cadence cannot manufacture frames, while equal frame deltas produce the same measured rate.
#[test]
fn frame_rate_samples_encoded_composites_and_expires_when_rendering_stops() {
    let (mut state, _) = editor();
    let started = state.frame_rate_started;
    state.observe_frame_rate(started + FRAME_RATE_WINDOW * 2, 60);
    assert!((state.refresh_rate - 60.0).abs() < f32::EPSILON);
    state.observe_frame_rate(started + FRAME_RATE_WINDOW * 2 + Duration::from_millis(499), 90);
    assert!((state.refresh_rate - 60.0).abs() < f32::EPSILON);
    assert_eq!(state.measured_frames, 60);
    state.observe_frame_rate(started + FRAME_RATE_WINDOW * 3, 90);
    assert!((state.refresh_rate - 60.0).abs() < f32::EPSILON);
    state.observe_frame_rate(started + FRAME_RATE_WINDOW * 4, 90);
    assert!(state.refresh_rate.abs() < f32::EPSILON);
    state.observe_frame_rate(started + FRAME_RATE_WINDOW * 6, 0);
    assert!(state.refresh_rate.abs() < f32::EPSILON);
}

#[test]
#[expect(clippy::cast_precision_loss, reason = "Small whole sample indices")]
fn each_correlation_meter_reads_its_own_band_and_the_last_one_the_full_band() {
    let mut imager = image_control_dsp::Imager::new();
    assert!(imager.prepare(48_000.0));
    let shared = imager.shared();
    shared.set_correlation_enabled(true);
    imager.begin_block();
    for sample in 0..16_384 {
        // Only the lowest band carries power.
        let value = (sample as f32 * 0.008).sin() * 0.25;
        let _ = imager.process_frame([value, -value]);
    }
    let source = |band| BandCorrelation {
        shared: Arc::clone(&shared),
        band,
    };
    let snapshot = shared.correlation_snapshot();
    for (band, expected) in snapshot
        .readings
        .into_iter()
        .chain([snapshot.full_band.correlation])
        .enumerate()
    {
        let publication = source(band).publication();
        assert_eq!(publication.correlation.to_bits(), expected.to_bits());
        assert_eq!(publication.revision, snapshot.revision);
        assert_eq!(publication.generation, snapshot.generation);
    }
    assert!((source(4).publication().correlation + 1.0).abs() < 1.0e-3);
    assert!(source(5).publication().correlation.is_nan());
    assert_eq!(source(0).expiry(), Duration::from_millis(250));
    assert!(source(1) == source(1) && source(1) != source(2));
    let other = BandCorrelation {
        shared: image_control_dsp::Imager::new().shared(),
        band: 1,
    };
    assert!(other != source(1));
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

/// Every switch that Settings shows flips the state it reads.
#[test]
fn the_display_toggles_flip_the_state_they_show() {
    let (mut state, _) = editor();
    let all = |state: &EditorState| {
        let toggles = display_toggles(state);
        [
            toggles.band_correlation,
            toggles.smooth_correlation,
            toggles.history,
            toggles.full_band_panel,
            toggles.full_band_history,
            toggles.maximize_spectrogram,
            toggles.hide_spectrogram,
            toggles.stop_analysis,
            toggles.frame_rate,
        ]
    };
    for index in 0..all(&state).len() {
        let before = all(&state)[index].clone();
        for expected in [!before.enabled, before.enabled] {
            let _ = state.update(before.message.clone());
            assert_eq!(all(&state)[index].enabled, expected, "{}", before.label);
        }
    }
}

/// The history lanes start hidden, persist their toggle, and keep the band meters requested while either display shows.
#[test]
fn history_toggle_persists_and_keeps_metering_while_either_display_shows() {
    let (mut state, binding) = editor();
    let parameters = Arc::clone(&state.parameters);
    assert!(!parameters.layout.preferences().history_shown);
    assert!(!state.history_shown);
    let _ = state.update(Message::History);
    assert!(state.history_shown);
    assert!(parameters.layout.preferences().history_shown);
    assert!(state.shared.correlation_enabled());
    // Hiding the correlation row keeps metering for the lanes, and hiding both stops it.
    let _ = state.update(Message::Correlation);
    assert!(!state.correlation_shown);
    assert!(state.shared.correlation_enabled());
    let _ = state.update(Message::History);
    assert!(!state.shared.correlation_enabled());
    let _ = state.update(Message::History);
    assert!(state.shared.correlation_enabled());
    assert!(binding.events.borrow().is_empty());
    let shared = Arc::clone(&state.shared);
    drop(state);
    shared.set_correlation_enabled(false);
    let state = EditorState::for_host_test(Arc::clone(&parameters), Arc::clone(&shared), binding);
    assert!(state.history_shown);
    assert!(!state.correlation_shown);
}

/// Settings changes the span and readings, the appearance reset restores 10 s and both readings,
/// and none of them touch sound or the layout preferences.
#[test]
fn history_span_and_traces_follow_settings_and_reset_with_the_appearance() {
    let (mut state, binding) = editor();
    let _ = state.update(Message::HistorySeconds(60.0));
    let layout = state.parameters.layout.preferences();
    let _ = state.update(Message::HistoryTraces(image_control_dsp::HistoryTraces::Width));
    let display = state.shared.display_preferences();
    assert_eq!(display.history_seconds.to_bits(), 60.0_f32.to_bits());
    assert_eq!(display.history_traces, image_control_dsp::HistoryTraces::Width);
    // A span outside the choices is rejected and keeps the previous one.
    let _ = state.update(Message::HistorySeconds(15.0));
    assert_eq!(
        state.shared.display_preferences().history_seconds.to_bits(),
        60.0_f32.to_bits()
    );
    let _ = state.update(Message::ResetAppearance);
    let display = state.shared.display_preferences();
    assert_eq!(
        display.history_seconds.to_bits(),
        image_control_dsp::DEFAULT_HISTORY_SECONDS.to_bits()
    );
    assert_eq!(display.history_traces, image_control_dsp::HistoryTraces::Both);
    assert_eq!(state.parameters.layout.preferences(), layout);
    assert!(binding.events.borrow().is_empty());
}

/// Shown lanes take their row above the band controls and raise the smallest height a resize drag requests.
#[test]
fn shown_lanes_lay_out_their_row_and_raise_the_resize_minimum() {
    let (mut state, binding) = editor();
    assert_eq!(state.sections(state.size()).history.height, 0.0);
    let _ = state.update(Message::History);
    // The default editor is tall enough, so showing the lanes needs no resize.
    assert!(binding.resizes.borrow().is_empty());
    let sections = state.sections(state.size());
    assert_eq!(sections.history.height, layout::HISTORY_HEIGHT);
    assert_eq!(
        sections.history.y + sections.history.height + layout::CONTROLS_ACTION_HEIGHT,
        sections.bands.y
    );
    let _ = state.update(Message::ResizeStart(Point::new(992.0, 754.0)));
    let _ = state.update(Message::Pointer(Point::new(0.0, 0.0)));
    assert_eq!(
        binding.resizes.borrow().last(),
        Some(&Size::new(layout::MIN_SIZE.0, layout::minimum_height(true)))
    );
    let _ = state.update(Message::History);
    let _ = state.update(Message::Pointer(Point::new(0.0, 0.0)));
    assert_eq!(
        binding.resizes.borrow().last(),
        Some(&Size::new(layout::MIN_SIZE.0, layout::MIN_SIZE.1))
    );
    assert!(binding.events.borrow().is_empty());
}

/// The panel persists closed by default, keeps metering while it is open, and survives reopening the editor.
#[test]
fn full_band_panel_toggle_persists_and_keeps_metering_while_open() {
    let (mut state, binding) = editor();
    let parameters = Arc::clone(&state.parameters);
    assert!(!parameters.layout.preferences().full_band_panel_shown);
    let _ = state.update(Message::Correlation);
    assert!(!state.shared.correlation_enabled());
    let rail = state.sections(state.size());
    assert_eq!(rail.full_band.width, layout::FULL_BAND_RAIL_WIDTH);
    let _ = state.update(Message::FullBandPanel);
    // The default editor is wide enough, so opening the panel needs no resize.
    assert!(binding.resizes.borrow().is_empty());
    assert!(state.full_band_open);
    assert!(parameters.layout.preferences().full_band_panel_shown);
    assert!(state.shared.correlation_enabled());
    let sections = state.sections(state.size());
    assert_eq!(sections.full_band.width, layout::FULL_BAND_PANEL_WIDTH);
    assert_eq!(sections.full_band.y, sections.plot.y);
    assert_eq!(
        sections.full_band.x + sections.full_band.width + layout::GAP,
        state.size().width
    );
    assert_eq!(
        sections.bands.x + sections.bands.width + layout::GAP,
        sections.full_band.x
    );
    assert_eq!(
        rail.bands.width - sections.bands.width,
        layout::FULL_BAND_PANEL_WIDTH - layout::FULL_BAND_RAIL_WIDTH
    );
    let shared = Arc::clone(&state.shared);
    drop(state);
    let state = EditorState::for_host_test(Arc::clone(&parameters), Arc::clone(&shared), binding);
    assert!(state.full_band_open);
    drop(state);
    let (mut state, _) = editor();
    let _ = state.update(Message::Correlation);
    let _ = state.update(Message::FullBandPanel);
    let _ = state.update(Message::FullBandPanel);
    assert!(!state.full_band_open);
    assert!(!state.shared.correlation_enabled());
    assert!(!state.parameters.layout.preferences().full_band_panel_shown);
}

/// Opening widens only a window narrower than the open minimum, and a refused resize keeps the rail.
/// The resize-drag clamp follows the open panel.
#[test]
fn opening_the_panel_widens_narrow_windows_and_keeps_the_rail_when_refused() {
    let narrow = Size::new(layout::MIN_SIZE.0, layout::MIN_SIZE.1);
    let open_minimum = layout::MIN_SIZE.0 + layout::FULL_BAND_PANEL_WIDTH - layout::FULL_BAND_RAIL_WIDTH;
    assert_eq!(layout::minimum_width(true), open_minimum);
    assert_eq!(layout::minimum_width(false), layout::MIN_SIZE.0);
    let (mut state, binding) = editor();
    state.toggle_full_band_panel(narrow);
    assert_eq!(*binding.resizes.borrow(), [Size::new(open_minimum, narrow.height)]);
    assert!(state.full_band_open);
    // Collapsing keeps the wider window.
    state.toggle_full_band_panel(Size::new(open_minimum, narrow.height));
    assert_eq!(binding.resizes.borrow().len(), 1);
    assert!(!state.full_band_open);

    let parameters = Arc::new(Parameters::new());
    let rejecting = Rc::new(RejectingBinding::default());
    let mut state = EditorState::for_host_test(
        Arc::clone(&parameters),
        image_control_dsp::Imager::new().shared(),
        rejecting,
    );
    state.toggle_full_band_panel(narrow);
    state.remember_layout();
    assert!(!state.full_band_open);
    assert!(!parameters.layout.preferences().full_band_panel_shown);

    let (mut state, binding) = editor();
    let _ = state.update(Message::FullBandPanel);
    let _ = state.update(Message::ResizeStart(Point::new(992.0, 754.0)));
    let _ = state.update(Message::Pointer(Point::new(0.0, 0.0)));
    assert_eq!(
        binding.resizes.borrow().last(),
        Some(&Size::new(open_minimum, layout::MIN_SIZE.1))
    );
    // The open panel fits at the smallest window height.
    let sections = layout::Sections::with_visibility(
        Size::new(open_minimum, layout::MIN_SIZE.1),
        layout::Visibility {
            toolbar: true,
            correlation: true,
            history: true,
            full_band_open: true,
            ..layout::Visibility::default()
        },
        layout::MIN_BAND_HEIGHT,
    );
    assert!(sections.full_band.height >= layout::FULL_BAND_PANEL_MIN_HEIGHT);
}

/// The full-band sliders edit their parameters as single undo steps, and collapsing ends an unfinished drag.
#[test]
fn full_band_sliders_edit_in_undo_steps_and_collapsing_ends_their_drag() {
    let (mut state, binding) = editor();
    let _ = state.update(Message::FullBandPanel);
    let width = crate::params::FULL_BAND_WIDTH_PARAMETER;
    let before = state.parameters.get(width).expect("full-band width");
    let _ = state.update(Message::Control(ControlMessage::Change(width, 0.75)));
    let _ = state.update(Message::Control(ControlMessage::Change(width, 0.8)));
    let _ = state.update(Message::Control(ControlMessage::EndGesture));
    assert_eq!(state.parameters.get(width), Some(0.8));
    let _ = state.update(Message::Control(ControlMessage::Undo));
    assert_eq!(state.parameters.get(width).map(f64::to_bits), Some(before.to_bits()));
    let _ = state.update(Message::Control(ControlMessage::Redo));
    assert_eq!(state.parameters.get(width), Some(0.8));
    let mid = crate::params::FULL_BAND_MID_PARAMETER;
    let _ = state.update(Message::Control(ControlMessage::Change(mid, 0.25)));
    assert!(state.sound.is_editing());
    let _ = state.update(Message::FullBandPanel);
    assert!(!state.sound.is_editing());
    assert_eq!(binding.events.borrow().last(), Some(&(mid, None, false)));
}

// Iced's null renderer, `()`, exists only with debug assertions, so release test builds skip this test.
#[cfg(debug_assertions)]
/// A click on a real peak meter resets only its own held peak, and a click beside it changes nothing.
/// The real chevron opens the panel.
#[test]
fn real_peak_meter_click_resets_its_hold_and_the_chevron_opens_the_panel() {
    let mut imager = image_control_dsp::Imager::new();
    assert!(imager.prepare(48_000.0));
    let shared = imager.shared();
    shared.set_peak_metering_enabled(true);
    imager.begin_block();
    for _ in 0..8192 {
        let _ = imager.process_frame([0.5, 0.25]);
    }
    imager.begin_block();
    let feed = Rc::new(RefCell::new(peak_feed(MeterRange::default(), Arc::clone(&shared))));
    feed.borrow_mut().advance(Instant::now());
    let bounds = layout::rect(10.0, 200.0, 240.0, 14.0);
    let mut element: iced::core::Element<'_, Message, Theme, ()> =
        PeakMeterWidget::new(Rc::clone(&feed), PeakSignal::Mid, true).into();
    let mut tree = iced::advanced::widget::Tree::new(&element);
    let node = iced::advanced::layout::Node::new(bounds.size()).move_to(bounds.position());
    let press = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    let mut click = |point: Point| {
        let mut messages = Vec::new();
        element.as_widget_mut().update(
            &mut tree,
            &press,
            iced::advanced::Layout::new(&node),
            iced::mouse::Cursor::Available(point),
            &(),
            &mut iced::advanced::clipboard::Null,
            &mut iced::advanced::Shell::new(&mut messages),
            &iced::Rectangle::with_size(Size::new(4096.0, 4096.0)),
        );
        assert_eq!(messages.len(), 0);
    };
    let held = |signal| feed.borrow().meter(signal).held_peak();
    assert!(held(PeakSignal::Mid).is_some());
    click(Point::new(100.0, 190.0));
    assert!(held(PeakSignal::Mid).is_some());
    click(Point::new(100.0, 207.0));
    assert_eq!(held(PeakSignal::Mid), None);
    assert!(held(PeakSignal::Side).is_some());

    let (mut state, _) = editor();
    let chevron = layout::rect(968.0, 94.0, 22.0, 22.0);
    let cursor = iced::mouse::Cursor::Available(chevron.center());
    drive_chrome(
        &mut state,
        Chrome::new(
            Symbol::SideChevron(false),
            chevron.size(),
            Some(Message::FullBandPanel),
            false,
        ),
        chevron,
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
    assert!(state.full_band_open);
}

/// Selecting an end of the meter range reaches the meters and the saved layout once,
/// and a recall restores the saved range.
#[test]
fn the_meter_range_is_saved_and_follows_a_recall() {
    let (mut state, binding) = editor();
    let saved = |state: &EditorState| state.parameters.layout.preferences().meter_range;
    for _ in 0..2 {
        let _ = state.update(Message::Interface(InterfaceChange::MeterTop(-24)));
    }
    let expected = MeterRange::default().with_top(-24);
    assert_eq!(state.peaks.borrow().range(), expected);
    assert_eq!(saved(&state), expected);
    assert_eq!(binding.dirty_notifications.get(), 1);
    let _ = state.update(Message::Interface(InterfaceChange::MeterBottom(-24)));
    assert_eq!(saved(&state), expected.with_bottom(-24));
    let instance = plugin_shared_framework::Instance::<crate::plugin::ImageControl>::new();
    crate::state::restore_bytes(
        &instance,
        &serde_json::to_vec(
            &serde_json::json!({"version": 3, "parameters": {}, "layout": {"meter_range": {"top": 0}}}),
        )
        .expect("document"),
    )
    .expect("recall");
    let state = EditorState::for_host_test(Arc::clone(&instance.parameters), Arc::clone(&state.shared), binding);
    assert_eq!(state.peaks.borrow().range(), MeterRange::default().with_top(0));
}

/// The handle of the panel's history lane and its setting change one saved preference.
/// The readings go on, so showing the lane again draws the recent past.
#[test]
fn the_history_lane_of_the_panel_hides_and_returns() {
    let (mut state, _) = editor();
    let _ = state.update(Message::FullBandPanel);
    assert!(state.full_band_history_shown);
    let start = Instant::now();
    state.history.borrow_mut().advance(start);
    for shown in [false, true] {
        let _ = state.update(Message::FullBandHistory);
        assert_eq!(state.full_band_history_shown, shown);
        assert_eq!(state.parameters.layout.preferences().full_band_history_shown, shown);
        assert!(state.shared.correlation_enabled());
    }
}

/// Hiding the lanes forgets their readings, so showing them again starts a fresh history.
#[test]
fn hiding_the_lanes_clears_their_history() {
    let (mut state, _binding) = editor();
    let _ = state.update(Message::History);
    let start = Instant::now();
    state.history.borrow_mut().advance(start);
    state
        .history
        .borrow_mut()
        .advance(start + std::time::Duration::from_millis(100));
    assert!(state.history.borrow().history().now_seconds() > 0.0);
    let _ = state.update(Message::History);
    assert_eq!(
        state.history.borrow().history().now_seconds().to_bits(),
        0.0_f64.to_bits()
    );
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
            .is_some_and(|hint| hint.contains("Only works with Width below 1"))
    );
    assert_eq!(parameter_hint(crate::params::BYPASS_PARAMETER), None);
}

/// Every editor that shares the preference shows a theme that one of them selects, without a host edit.
#[test]
fn a_selected_theme_reaches_every_editor_without_a_host_edit() {
    let (mut state, binding) = editor();
    let (mut other, _) = editor();
    other.theme = Arc::clone(&state.theme);
    // The first update stores the layout of the test editor.
    let _ = state.update(Message::Ignore);
    let dirty = binding.dirty_notifications.get();
    for theme in [EditorTheme::Light, EditorTheme::Dark] {
        let _ = state.update(Message::Interface(InterfaceChange::Theme(theme)));
        assert_eq!(state.theme.current(), theme);
        assert_eq!(other.theme.current().iced_theme(), theme.iced_theme());
        assert_eq!(
            theme::palette(&theme.iced_theme()),
            &match theme {
                EditorTheme::Dark => theme::DARK,
                EditorTheme::Light => theme::LIGHT,
            }
        );
    }
    assert!(binding.events.borrow().is_empty());
    assert_eq!(binding.dirty_notifications.get(), dirty);
}

/// A scale choice marks the project changed once and stays outside the sound and its history.
#[test]
fn the_editor_scale_is_a_project_setting_outside_the_sound() {
    let (mut state, binding) = editor();
    let _ = state.update(Message::Ignore);
    let dirty = binding.dirty_notifications.get();
    for _ in 0..2 {
        let _ = state.update(Message::Interface(InterfaceChange::Scale(EditorScale::Percent150)));
        assert_eq!(state.geometry.scale(), EditorScale::Percent150);
        assert_eq!(binding.dirty_notifications.get(), dirty + 1);
    }
    assert!(binding.events.borrow().is_empty());
    let _ = state.update(Message::Control(ControlMessage::Undo));
    let _ = state.update(Message::ResetAppearance);
    assert_eq!(state.geometry.scale(), EditorScale::Percent150);
}

/// The position profile is an editor choice: it is saved, follows a recall, and never enters the sound history.
#[test]
fn the_position_profile_is_a_saved_editor_choice() {
    let (mut state, binding) = editor();
    assert!(!state.plot_layout().profile);
    let _ = state.update(Message::PositionProfile);
    assert!(state.plot_layout().profile);
    assert!(state.parameters.layout.preferences().position_profile_shown);
    assert_eq!(binding.dirty_notifications.get(), 1);
    assert!(!state.parameters.with_editing(|editing, _| editing.can_undo()));
    let preferences = crate::editor_preferences::LayoutPreferences::default();
    assert!(state.parameters.layout.publish_preferences(preferences));
    assert!(state.parameters.restore(crate::params::Snapshot::default()));
    let _ = state.update(Message::Refresh);
    assert!(!state.plot_layout().profile);
}
