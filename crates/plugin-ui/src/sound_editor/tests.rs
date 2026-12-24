//! Host gesture tests of the sound editor with a follower rule and a value limit.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use plugin_shared_framework::{EditorBinding, EditorShutdown, ParameterStore};

use super::{ControlMessage, EditRules, GESTURE_IDLE, SoundEditor};
use crate::test_schema::{BYPASS, CROSSOVER, GAIN, MID, SCHEMA, SIDE};

/// Editor of the test schema.
pub type TestEditor = SoundEditor<Arc<ParameterStore>, Rules>;

/// Rules that can link the Side trim to the Mid trim and keep the crossover below a limit.
#[derive(Default)]
pub struct Rules {
    /// Whether the Side trim follows the Mid trim.
    linked: bool,
    /// Highest normalized crossover that an edit may write.
    crossover_limit: Option<f64>,
}

/// Records the host calls, applies each value as a real adapter does, and can restore during a begin.
#[derive(Default)]
struct RecordingBinding {
    calls: RefCell<Vec<HostCall>>,
    restore_on_begin: RefCell<Option<Arc<ParameterStore>>>,
}

/// One host call in its order.
#[derive(Clone, Copy, Debug, PartialEq)]
enum HostCall {
    Begin(u32),
    Value(u32),
    End(u32),
}

impl EditRules for Rules {
    fn constrain(&self, _: &ParameterStore, id: u32, value: f64) -> f64 {
        match self.crossover_limit {
            Some(limit) if id == CROSSOVER => value.min(limit),
            _ => value,
        }
    }

    fn follower(&self, id: u32) -> Option<u32> {
        (self.linked && id == MID).then_some(SIDE)
    }
}

impl EditorBinding for RecordingBinding {
    fn begin_edit(&self, id: u32) {
        self.calls.borrow_mut().push(HostCall::Begin(id));
        if let Some(parameters) = self.restore_on_begin.borrow_mut().take() {
            assert!(parameters.restore(&SCHEMA.defaults()));
        }
    }

    fn set_value(&self, _: u32, _: f64) {}

    fn publish_value(&self, parameters: &ParameterStore, id: u32, value: f64) -> bool {
        self.calls.borrow_mut().push(HostCall::Value(id));
        parameters.set(id, value)
    }

    fn end_edit(&self, id: u32) {
        self.calls.borrow_mut().push(HostCall::End(id));
    }

    fn register_shutdown(&self, _: EditorShutdown) {}
}

/// Builds an editor with default parameters, and returns it with its recorder.
fn editor(rules: Rules) -> (TestEditor, Rc<RecordingBinding>) {
    let binding = Rc::new(RecordingBinding::default());
    let parameters = Arc::new(Arc::new(ParameterStore::new(&SCHEMA)));
    (SoundEditor::new(parameters, binding.clone(), rules), binding)
}

/// Normalizes a plain value of one test parameter.
fn normalized(id: u32, plain: f64) -> f64 {
    SCHEMA.parameter(id).expect("parameter").plain_to_normalized(plain)
}

#[test]
fn a_drag_is_one_balanced_gesture() {
    let (mut editor, binding) = editor(Rules::default());
    editor.update(ControlMessage::Begin(GAIN));
    editor.update(ControlMessage::Change(GAIN, 0.25));
    editor.update(ControlMessage::Change(GAIN, 0.75));
    editor.update(ControlMessage::EndGesture);
    assert_eq!(
        *binding.calls.borrow(),
        [
            HostCall::Begin(GAIN),
            HostCall::Value(GAIN),
            HostCall::Value(GAIN),
            HostCall::End(GAIN)
        ]
    );
    assert!(!editor.is_editing());
    editor.update(ControlMessage::Undo);
    assert_eq!(
        editor.normalized(GAIN).to_bits(),
        SCHEMA.parameter(GAIN).expect("gain").default_normalized.to_bits()
    );
}

#[test]
fn a_follower_keeps_its_offset_and_a_muted_one_stays_muted() {
    let (mut editor, binding) = editor(Rules {
        linked: true,
        ..Rules::default()
    });
    assert!(editor.parameters.set(SIDE, normalized(SIDE, 3.0)));
    editor.update(ControlMessage::Begin(MID));
    editor.rules.linked = false;
    editor.update(ControlMessage::Change(MID, normalized(MID, -2.0)));
    assert!((editor.plain(SIDE) - 1.0).abs() < 1.0e-9);
    editor.update(ControlMessage::EndGesture);
    assert_eq!(
        binding.calls.borrow().get(4..),
        Some([HostCall::End(SIDE), HostCall::End(MID)].as_slice()),
        "a rule change during the drag must not unbalance the follower"
    );

    editor.rules.linked = true;
    assert!(editor.parameters.set(SIDE, 0.0));
    editor.update(ControlMessage::Change(MID, normalized(MID, 4.0)));
    assert_eq!(editor.normalized(SIDE).to_bits(), 0.0_f64.to_bits());
}

#[test]
fn local_edits_pass_the_rules_and_invalid_values_open_no_gesture() {
    let (mut editor, binding) = editor(Rules {
        crossover_limit: Some(0.6),
        ..Rules::default()
    });
    for value in [f64::NAN, -0.1, 1.1] {
        editor.update(ControlMessage::Change(CROSSOVER, value));
    }
    assert!(binding.calls.borrow().is_empty());
    editor.update(ControlMessage::Change(CROSSOVER, 0.9));
    assert_eq!(editor.normalized(CROSSOVER).to_bits(), 0.6_f64.to_bits());
}

#[test]
fn switches_and_choices_are_complete_gestures_and_the_current_value_writes_nothing() {
    let (mut editor, binding) = editor(Rules::default());
    editor.update(ControlMessage::Toggle(BYPASS));
    assert_eq!(editor.normalized(BYPASS).to_bits(), 1.0_f64.to_bits());
    editor.update(ControlMessage::Select(BYPASS, 1.0));
    assert_eq!(
        *binding.calls.borrow(),
        [HostCall::Begin(BYPASS), HostCall::Value(BYPASS), HostCall::End(BYPASS)]
    );
    editor.update(ControlMessage::Select(BYPASS, 0.0));
    assert_eq!(editor.normalized(BYPASS).to_bits(), 0.0_f64.to_bits());
}

#[test]
fn a_group_closes_in_reverse_order_and_closing_the_editor_ends_its_gestures() {
    let (mut editor, binding) = editor(Rules::default());
    editor.begin_group([MID, SIDE]);
    editor.change_group(|_| 0.25);
    editor.update(ControlMessage::EndGesture);
    assert_eq!(
        *binding.calls.borrow(),
        [
            HostCall::Begin(MID),
            HostCall::Begin(SIDE),
            HostCall::Value(MID),
            HostCall::Value(SIDE),
            HostCall::End(SIDE),
            HostCall::End(MID)
        ]
    );
    binding.calls.borrow_mut().clear();
    editor.update(ControlMessage::Begin(GAIN));
    drop(editor);
    assert_eq!(*binding.calls.borrow(), [HostCall::Begin(GAIN), HostCall::End(GAIN)]);
}

#[test]
fn an_idle_wheel_edit_closes_while_a_held_drag_stays_open() {
    for held in [false, true] {
        let (mut editor, binding) = editor(Rules::default());
        if held {
            editor.update(ControlMessage::Hold);
        }
        editor.update(ControlMessage::Change(GAIN, 0.7));
        editor.gesture.as_mut().expect("gesture").last_change = Instant::now()
            .checked_sub(GESTURE_IDLE * 2)
            .expect("recent test instant");
        editor.refresh();
        assert_eq!(editor.is_editing(), held);
        assert_eq!(binding.calls.borrow().last() == Some(&HostCall::End(GAIN)), !held);
    }
}

#[test]
fn a_restore_during_a_begin_rejects_the_rest_of_the_drag() {
    let (mut editor, binding) = editor(Rules::default());
    binding.restore_on_begin.replace(Some(Arc::clone(&*editor.parameters)));
    editor.update(ControlMessage::Begin(GAIN));
    assert!(!editor.is_editing());
    assert!(editor.synchronize_restore());
    editor.update(ControlMessage::Change(GAIN, 0.1));
    assert_eq!(*binding.calls.borrow(), [HostCall::Begin(GAIN), HostCall::End(GAIN)]);
}

/// The rest of a drag from before a restore writes nothing until the button is released, whatever a key does meanwhile.
#[test]
fn a_released_key_does_not_revive_a_drag_from_before_a_restore() {
    let (mut editor, _) = editor(Rules::default());
    editor.update(ControlMessage::Change(GAIN, 0.25));
    editor.update(ControlMessage::Hold);
    assert!(editor.parameters.restore(&SCHEMA.defaults()));
    assert!(editor.synchronize_restore());
    let restored = editor.normalized(GAIN);
    editor.update(ControlMessage::HoldKey);
    editor.update(ControlMessage::ReleaseKey);
    editor.update(ControlMessage::Change(GAIN, 0.75));
    assert_eq!(editor.normalized(GAIN).to_bits(), restored.to_bits());
    editor.update(ControlMessage::EndGesture);
    editor.update(ControlMessage::Change(GAIN, 0.75));
    assert_eq!(editor.normalized(GAIN).to_bits(), 0.75_f64.to_bits());
}

#[test]
fn value_entries_reach_the_parameter_only_when_they_are_valid() {
    let (mut editor, binding) = editor(Rules::default());
    editor.update(ControlMessage::NumericFocus(MID));
    editor.update(ControlMessage::NumericDraft(MID, "loud".into()));
    editor.update(ControlMessage::NumericCommit(MID));
    assert!(editor.draft_of(MID).is_some_and(|draft| draft.invalid));
    assert!(binding.calls.borrow().is_empty());
    editor.update(ControlMessage::NumericDraft(MID, "-inf".into()));
    editor.update(ControlMessage::NumericBlur(MID));
    assert!(editor.numeric_draft().is_none());
    assert_eq!(editor.normalized(MID).to_bits(), 0.0_f64.to_bits());
    editor.settings_shown = true;
    editor.update(ControlMessage::NumericFocus(GAIN));
    assert!(editor.numeric_draft().is_none());
    assert!(!editor.sound_shortcuts_enabled());
}
