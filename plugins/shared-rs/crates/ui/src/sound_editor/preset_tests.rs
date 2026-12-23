//! Independent worker and command lifecycle tests never inspect or create normal user preset storage.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use plugin_shared_framework::{
    EditorBinding, EditorShutdown, NormalizedValues, ParameterStore, PresetLibrary, UserPreset,
};

use super::presets::{Completion, Outcome, Request};
use super::tests::{Rules, TestEditor};
use super::{ControlMessage, PresetAction, PresetEditor, SoundEditor};
use crate::test_schema::{DELTA, GAIN, SCHEMA};

/// Simulates reentrant host close and restore callbacks while tracking preset worker ownership and writes.
#[derive(Default)]
struct Binding {
    shutdowns: RefCell<Vec<EditorShutdown>>,
    close_on_register: Cell<bool>,
    close_on_dirty: Cell<bool>,
    close_on_end: Cell<bool>,
    closed: Cell<bool>,
    restore_on_end: RefCell<Option<(Arc<ParameterStore>, NormalizedValues)>>,
    writes: Cell<usize>,
}

impl EditorBinding for Binding {
    fn is_open(&self) -> bool {
        !self.closed.get()
    }
    fn begin_edit(&self, _: u32) {}
    fn set_value(&self, _: u32, _: f64) {
        self.writes.set(self.writes.get() + 1);
    }
    fn end_edit(&self, _: u32) {
        let restore = self.restore_on_end.borrow_mut().take();
        if let Some((parameters, values)) = restore {
            assert!(parameters.restore(&values));
        }
        if self.close_on_end.get() {
            self.retire_workers();
        }
    }
    fn register_shutdown(&self, shutdown: EditorShutdown) {
        self.shutdowns.borrow_mut().push(shutdown);
        if self.close_on_register.get() {
            self.retire_workers();
        }
    }
    fn mark_dirty(&self) {
        if self.close_on_dirty.get() {
            self.retire_workers();
        }
    }
}

impl Binding {
    /// Mirrors native close's independent worker drain without destroying the retained program.
    fn retire_workers(&self) {
        self.closed.set(true);
        let shutdowns = std::mem::take(&mut *self.shutdowns.borrow_mut());
        for shutdown in shutdowns {
            shutdown.shutdown();
        }
    }
}

/// Builds an editor with default parameters around the observing binding.
fn editor() -> (TestEditor, Rc<Binding>) {
    let binding = Rc::new(Binding::default());
    let parameters = Arc::new(Arc::new(ParameterStore::new(&SCHEMA)));
    let editor = SoundEditor::new(parameters, binding.clone(), Rules::default());
    (editor, binding)
}

/// Builds the default values with another output gain.
fn values_with_gain(gain: f64) -> NormalizedValues {
    let parameters = ParameterStore::new(&SCHEMA);
    assert!(parameters.set(GAIN, gain));
    parameters.values()
}

/// Applies a message the way an editor does, following a restore before and after it.
fn send(editor: &mut TestEditor, message: ControlMessage) {
    if editor.synchronize_restore() && message.continues_edit() {
        return;
    }
    editor.update(message);
    editor.synchronize_restore();
}

/// Captures the default sound of a new project as the input of a file operation.
fn request() -> Request {
    Request {
        generation: 0,
        slot: 0,
        local_revision: 0,
        sound: SCHEMA.sound(&SCHEMA.defaults()),
        identity: None,
    }
}

#[test]
fn independent_native_shutdown_joins_file_worker_before_retained_program_drop() {
    let binding = Rc::new(Binding::default());
    let mut editor = PresetEditor::new(&SCHEMA, binding.clone());
    let done = Arc::new(AtomicBool::new(false));
    let finished = Arc::clone(&done);
    assert!(
        editor
            .worker
            .spawn(move || finished.store(true, Ordering::Release))
            .expect("worker")
    );
    binding.retire_workers();
    assert!(done.load(Ordering::Acquire));
    assert!(editor.worker.is_closed());
    // Permanent admission cannot reopen even if a late binding incorrectly reports itself open.
    binding.closed.set(false);
    editor.start(PresetAction::Refresh, request());
    assert!(!editor.busy());
    assert!(
        !editor
            .worker
            .spawn(|| panic!("retired worker ran"))
            .expect("closed admission")
    );
    drop(editor);
}

#[test]
fn registration_reentry_closes_admission_before_first_file_operation() {
    let binding = Rc::new(Binding {
        close_on_register: Cell::new(true),
        ..Binding::default()
    });
    let mut editor = PresetEditor::new(&SCHEMA, binding.clone());
    assert!(editor.worker.is_closed());
    binding.closed.set(false);
    editor.start(PresetAction::Refresh, request());
    assert!(!editor.busy());
}

#[test]
fn completed_operation_join_keeps_admission_open_until_native_retirement() {
    let editor = PresetEditor::new(&SCHEMA, Rc::new(Binding::default()));
    for _ in 0..2 {
        assert!(editor.worker.spawn(|| {}).expect("admitted operation"));
        editor.worker.finish();
        assert!(!editor.worker.is_closed());
    }
    editor.worker.shutdown();
    assert!(
        !editor
            .worker
            .spawn(|| panic!("retired operation ran"))
            .expect("closed admission")
    );
}

#[test]
fn disconnected_worker_is_reported_and_does_not_leave_busy_state_forever() {
    let mut editor = PresetEditor::new(&SCHEMA, Rc::new(Binding::default()));
    let (sender, receiver) = std::sync::mpsc::channel();
    editor.receiver = Some(receiver);
    drop(sender);
    assert!(editor.poll().is_none());
    assert!(!editor.busy());
    assert!(editor.error.is_some());
    assert!(!editor.worker.is_closed());
}

#[test]
fn restore_during_gesture_end_cancels_following_sound_and_file_commands() {
    for command in [
        ControlMessage::Compare(1),
        ControlMessage::CopyComparison,
        ControlMessage::Undo,
        ControlMessage::Redo,
        ControlMessage::PresetAction(PresetAction::Refresh),
        ControlMessage::Presets,
    ] {
        let (mut state, binding) = editor();
        send(&mut state, ControlMessage::Change(GAIN, 0.75));
        let restored = values_with_gain(0.25);
        *binding.restore_on_end.borrow_mut() = Some((Arc::clone(&*state.parameters), restored));
        let writes = binding.writes.get();
        send(&mut state, command);
        assert_eq!(state.parameters.get(GAIN), Some(0.25));
        assert_eq!(binding.writes.get(), writes);
        state.parameters.with_editing(|editing, snapshot| {
            let comparison = editing.comparison(snapshot);
            assert_eq!(comparison.active, 0);
            assert_eq!(comparison.slots, [SCHEMA.sound(&restored); 2]);
            assert!(!editing.can_undo());
        });
        assert!(!state.presets.busy());
        assert!(!state.presets.shown);
    }
}

#[test]
fn close_during_gesture_end_cancels_comparison_and_followup_file_admission() {
    for command in [
        ControlMessage::Compare(1),
        ControlMessage::PresetAction(PresetAction::Refresh),
    ] {
        let (mut state, binding) = editor();
        send(&mut state, ControlMessage::Change(GAIN, 0.75));
        binding.close_on_end.set(true);
        let writes = binding.writes.get();
        send(&mut state, command);
        assert_eq!(state.parameters.get(GAIN), Some(0.75));
        assert_eq!(binding.writes.get(), writes);
        assert_eq!(
            state
                .parameters
                .with_editing(|editing, snapshot| editing.comparison(snapshot))
                .active,
            0
        );
        assert!(state.presets.worker.is_closed());
        assert!(!state.presets.busy());
    }
}

#[test]
fn restore_during_numeric_commit_cancels_following_comparison_command() {
    let (mut state, binding) = editor();
    send(&mut state, ControlMessage::NumericFocus(GAIN));
    send(&mut state, ControlMessage::NumericDraft(GAIN, "6 dB".into()));
    let restored = values_with_gain(0.25);
    *binding.restore_on_end.borrow_mut() = Some((Arc::clone(&*state.parameters), restored));
    send(&mut state, ControlMessage::Compare(1));
    assert_eq!(state.parameters.get(GAIN), Some(0.25));
    assert_eq!(
        state
            .parameters
            .with_editing(|editing, snapshot| editing.comparison(snapshot))
            .active,
        0
    );
}

#[test]
fn saved_completion_dirty_close_cannot_spawn_followup_refresh() {
    let directory = tempfile::tempdir().expect("isolated library");
    let library = PresetLibrary::new(&SCHEMA, directory.path().canonicalize().expect("physical library"));
    let (mut state, binding) = editor();
    let sound = state.parameters.sound();
    let preset = library.create("Saved sound", sound).expect("isolated preset");
    let (sender, receiver) = std::sync::mpsc::channel();
    state.presets.receiver = Some(receiver);
    assert!(
        sender
            .send(Completion {
                generation: state.parameters.restore_generation(),
                epoch: state.presets.epoch,
                slot: 0,
                local_revision: 0,
                result: Ok(Outcome::Saved(preset)),
            })
            .is_ok()
    );
    binding.close_on_dirty.set(true);
    state.refresh();
    assert!(binding.closed.get());
    assert!(state.presets.worker.is_closed());
    assert!(!state.presets.busy());
    assert!(binding.shutdowns.borrow().is_empty());
    // The already accepted save metadata remains valid. Close blocks only the follow-up file operation.
    assert_eq!(
        state
            .parameters
            .with_editing(|editing, snapshot| editing.comparison(snapshot))
            .origins[0]
            .as_ref()
            .expect("accepted save origin")
            .name,
        "Saved sound"
    );
}

/// Hands a finished file operation to the editor as if its worker had just completed it.
fn complete(state: &mut TestEditor, result: Result<Outcome, String>) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let (slot, local_revision) = state
        .parameters
        .with_editing(|editing, snapshot| (editing.comparison(snapshot).active, editing.local_revision()));
    state.presets.receiver = Some(receiver);
    assert!(
        sender
            .send(Completion {
                generation: state.parameters.restore_generation(),
                epoch: state.presets.epoch,
                slot,
                local_revision,
                result,
            })
            .is_ok()
    );
}

/// Creates a preset with the given output gain in a temporary library.
fn preset_with_gain(directory: &tempfile::TempDir, gain: f64) -> UserPreset {
    let sound = SCHEMA.sound(&values_with_gain(gain));
    PresetLibrary::new(&SCHEMA, directory.path().canonicalize().expect("physical library"))
        .create("Library sound", sound)
        .expect("isolated preset")
}

#[test]
fn host_automation_during_a_preset_load_keeps_the_load() {
    let directory = tempfile::tempdir().expect("isolated library");
    let preset = preset_with_gain(&directory, 0.25);
    let (mut state, _binding) = editor();
    complete(&mut state, Ok(Outcome::Loaded(preset)));
    assert!(state.parameters.set(GAIN, 0.75));
    state.refresh();
    assert_eq!(state.presets.error, None);
    assert_eq!(state.parameters.get(GAIN), Some(0.25));
    assert_eq!(state.preset_label(), "Library sound");
}

#[test]
fn host_automation_during_a_preset_save_selects_the_saved_preset_as_modified() {
    let directory = tempfile::tempdir().expect("isolated library");
    let (mut state, binding) = editor();
    let preset = preset_with_gain(&directory, state.normalized(GAIN));
    complete(&mut state, Ok(Outcome::Saved(preset)));
    assert!(state.parameters.set(GAIN, 0.75));
    // Closing at the dirty notification keeps the follow-up refresh away from the user's real library.
    binding.close_on_dirty.set(true);
    state.refresh();
    assert_eq!(state.presets.error, None);
    assert_eq!(state.parameters.get(GAIN), Some(0.75));
    assert_eq!(state.preset_label(), "Library sound *");
}

#[test]
fn failed_operation_reports_its_own_error_after_a_slot_change() {
    let (mut state, _binding) = editor();
    complete(&mut state, Err("The disk is full".into()));
    send(&mut state, ControlMessage::Compare(1));
    state.refresh();
    assert_eq!(state.presets.error.as_deref(), Some("The disk is full"));
}

#[test]
fn listing_is_accepted_after_a_slot_change() {
    let directory = tempfile::tempdir().expect("isolated library");
    let preset = preset_with_gain(&directory, 0.25);
    let (mut state, _binding) = editor();
    complete(&mut state, Ok(Outcome::Listed(vec![preset])));
    send(&mut state, ControlMessage::Compare(1));
    state.refresh();
    assert_eq!(state.presets.error, None);
    assert_eq!(state.presets.entries.len(), 1);
}

#[test]
fn local_edits_during_a_preset_load_reject_it_even_when_they_cancel_out() {
    let (mut state, _binding) = editor();
    let original = state.normalized(GAIN);
    for edits in [vec![0.75], vec![0.75, original]] {
        let directory = tempfile::tempdir().expect("isolated library");
        let preset = preset_with_gain(&directory, 0.25);
        complete(&mut state, Ok(Outcome::Loaded(preset)));
        for value in &edits {
            send(&mut state, ControlMessage::Change(GAIN, *value));
            send(&mut state, ControlMessage::EndGesture);
        }
        state.refresh();
        assert!(state.presets.error.take().is_some(), "{edits:?}");
        assert_eq!(state.parameters.get(GAIN), edits.last().copied(), "{edits:?}");
        send(&mut state, ControlMessage::Change(GAIN, original));
        send(&mut state, ControlMessage::EndGesture);
    }
}

#[test]
fn audition_edits_during_a_preset_load_keep_the_load() {
    let directory = tempfile::tempdir().expect("isolated library");
    let preset = preset_with_gain(&directory, 0.25);
    let (mut state, _binding) = editor();
    complete(&mut state, Ok(Outcome::Loaded(preset)));
    send(&mut state, ControlMessage::Toggle(DELTA));
    state.refresh();
    assert_eq!(state.presets.error, None);
    assert_eq!(state.parameters.get(GAIN), Some(0.25));
}
