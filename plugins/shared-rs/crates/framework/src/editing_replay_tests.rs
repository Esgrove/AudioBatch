//! Replay contracts exercise rejection, live automation, and comparison metadata through the editing owner.

use super::*;
use crate::test_schema::{ADDED_TRIM, ADDED_WIDTH, GAIN, MONO, PAN, SCHEMA};

/// Applies detached replay values without introducing live host machinery into history-owner tests.
fn apply(command: &Command, undo: bool, snapshot: &mut NormalizedValues) {
    for change in &command.changes {
        *snapshot.get_mut(change.id as usize).expect("known parameter") = change.target(undo);
    }
}

/// Replays one accepted command with the same mutex-free apply boundary used by the editor.
fn replay(state: &mut EditingState, undo: bool, snapshot: &mut NormalizedValues) -> Command {
    let command = state.begin_replay(undo, snapshot).expect("available replay");
    apply(&command, undo, snapshot);
    state.complete_replay(undo, snapshot, true);
    command
}

/// Records an A/B switch with actual sound writes and a single chronological boundary.
fn switch(state: &mut EditingState, slot: usize, snapshot: &mut NormalizedValues) {
    state.begin();
    let target = state.switch(slot, snapshot).expect("different slot");
    let changes = SCHEMA
        .sound_ids()
        .zip(target.values.iter())
        .map(|(id, &after)| {
            let before = parameter_value(snapshot, id);
            state.touch(id, before);
            ParameterChange { id, before, after }
        })
        .collect();
    apply(
        &Command {
            changes,
            metadata: None,
        },
        false,
        snapshot,
    );
    state.end(snapshot);
}

/// Supplies project provenance without depending on editor-only preset library APIs.
fn origin(id: &str, name: &str, snapshot: &NormalizedValues) -> PresetOrigin {
    PresetOrigin {
        id: id.into(),
        name: name.into(),
        baseline: SCHEMA.sound(snapshot),
        effective: None,
    }
}

#[test]
fn rejected_undo_keeps_cursor_metadata_and_original_targets_for_retry() {
    let mut snapshot = SCHEMA.defaults();
    let original = snapshot;
    let mut state = EditingState::new(&SCHEMA, &snapshot);
    state.begin();
    state.touch(GAIN, snapshot[GAIN as usize]);
    state.touch(MONO, snapshot[MONO as usize]);
    snapshot[GAIN as usize] = 0.25;
    snapshot[MONO as usize] = 1.0;
    state.end(&snapshot);
    let comparison = state.comparison(&snapshot);

    let command = state.begin_replay(true, &snapshot).expect("undo");
    assert!(!state.can_undo());
    assert!(!state.can_redo());
    assert!(state.begin_replay(true, &snapshot).is_none());
    assert!(state.begin_replay(false, &snapshot).is_none());
    snapshot[GAIN as usize] = original[GAIN as usize];
    state.complete_replay(true, &snapshot, false);
    assert!(state.can_undo());
    assert!(!state.can_redo());
    assert_eq!(state.position, 1);
    assert_eq!(state.comparison, comparison);
    assert_eq!(state.history.first().expect("command").changes, command.changes);

    let retry = state.begin_replay(true, &snapshot).expect("retry undo");
    assert_eq!(retry.changes, command.changes);
    apply(&retry, true, &mut snapshot);
    state.complete_replay(true, &snapshot, true);
    assert!(!state.can_undo());
    assert!(state.can_redo());
    assert_eq!(SCHEMA.sound(&snapshot), SCHEMA.sound(&original));
    replay(&mut state, false, &mut snapshot);
    assert_eq!(snapshot[GAIN as usize], 0.25);
    assert_eq!(snapshot[MONO as usize], 1.0);
}

#[test]
fn rejected_redo_restores_selection_and_preserves_intended_inactive_slot() {
    let mut snapshot = SCHEMA.defaults();
    let mut state = EditingState::new(&SCHEMA, &snapshot);
    snapshot[GAIN as usize] = 0.25;
    switch(&mut state, 1, &mut snapshot);
    replay(&mut state, true, &mut snapshot);
    let comparison = state.comparison(&snapshot);
    let position = state.position;

    let command = state.begin_replay(false, &snapshot).expect("redo switch");
    assert_eq!(state.comparison.active, 1);
    snapshot[GAIN as usize] = 0.125;
    state.complete_replay(false, &snapshot, false);
    assert_eq!(state.position, position);
    assert_eq!(state.comparison, comparison);
    assert!(state.can_redo());
    let retry = state.begin_replay(false, &snapshot).expect("retry redo");
    assert_eq!(retry.changes, command.changes);
    apply(&retry, false, &mut snapshot);
    state.complete_replay(false, &snapshot, true);
    assert_eq!(state.comparison.active, 1);
    assert_eq!(state.comparison.slots.first(), comparison.slots.first());
    assert_eq!(snapshot[GAIN as usize], SCHEMA.defaults()[0]);
}

#[test]
fn undo_and_redo_switch_preserve_outgoing_automation_and_provenance() {
    let mut snapshot = SCHEMA.defaults();
    let mut state = EditingState::new(&SCHEMA, &snapshot);
    let mut comparison = state.comparison(&snapshot);
    *comparison.origins.first_mut().expect("A origin") =
        Some(origin("11111111111111111111111111111111", "A source", &snapshot));
    *comparison.origins.get_mut(1).expect("B origin") =
        Some(origin("22222222222222222222222222222222", "B source", &snapshot));
    state.restore_comparison(comparison.clone());
    snapshot[GAIN as usize] = 0.25;
    switch(&mut state, 1, &mut snapshot);

    snapshot[GAIN as usize] = 0.75;
    snapshot[MONO as usize] = 1.0;
    let automated_b = SCHEMA.sound(&snapshot);
    replay(&mut state, true, &mut snapshot);
    assert_eq!(snapshot[GAIN as usize], 0.25);
    assert_eq!(snapshot[MONO as usize], 0.0);
    assert_eq!(state.comparison.slots.get(1), Some(&automated_b));
    assert_eq!(state.comparison.origins, comparison.origins);

    snapshot[GAIN as usize] = 0.125;
    let automated_a = SCHEMA.sound(&snapshot);
    replay(&mut state, false, &mut snapshot);
    assert_eq!(SCHEMA.sound(&snapshot), automated_b);
    assert_eq!(state.comparison.slots.first(), Some(&automated_a));
    assert_eq!(state.comparison.origins, comparison.origins);
    let saved = serde_json::to_vec(&state.comparison(&snapshot)).expect("serialize comparison");
    let restored: ComparisonState = serde_json::from_slice(&saved).expect("restore comparison");
    let restored = restored.completed(&SCHEMA, SCHEMA.version()).expect("valid comparison");
    assert_eq!(restored.slots.first(), Some(&automated_a));
    assert_eq!(restored.slots.get(1), Some(&automated_b));
    replay(&mut state, true, &mut snapshot);
    assert_eq!(SCHEMA.sound(&snapshot), automated_a);
}

#[test]
fn controls_of_a_later_version_are_recalled_by_a_b_and_undo() {
    let mut snapshot = SCHEMA.defaults();
    let mut state = EditingState::new(&SCHEMA, &snapshot);
    state.begin();
    state.touch(ADDED_TRIM, snapshot[ADDED_TRIM as usize]);
    state.touch(ADDED_WIDTH, snapshot[ADDED_WIDTH as usize]);
    snapshot[ADDED_TRIM as usize] = 0.5;
    snapshot[ADDED_WIDTH as usize] = 0.25;
    state.end(&snapshot);
    let edited = SCHEMA.sound(&snapshot);
    assert_ne!(edited, SCHEMA.sound(&SCHEMA.defaults()));

    switch(&mut state, 1, &mut snapshot);
    assert_eq!(state.comparison.slots.first(), Some(&edited));
    snapshot[ADDED_TRIM as usize] = 0.125;
    let edited_b = SCHEMA.sound(&snapshot);
    switch(&mut state, 0, &mut snapshot);
    assert_eq!(SCHEMA.sound(&snapshot), edited);
    assert_eq!(state.comparison.slots.get(1), Some(&edited_b));

    replay(&mut state, true, &mut snapshot);
    assert_eq!(SCHEMA.sound(&snapshot), edited_b);
    replay(&mut state, true, &mut snapshot);
    replay(&mut state, true, &mut snapshot);
    assert_eq!(snapshot, SCHEMA.defaults());
    replay(&mut state, false, &mut snapshot);
    assert_eq!(snapshot[ADDED_TRIM as usize], 0.5);
    assert_eq!(snapshot[ADDED_WIDTH as usize], 0.25);
}

#[test]
fn switching_equal_sounds_still_recalls_later_automation_on_undo() {
    let mut snapshot = SCHEMA.defaults();
    let mut state = EditingState::new(&SCHEMA, &snapshot);
    switch(&mut state, 1, &mut snapshot);
    assert_eq!(state.history.first().expect("metadata switch").changes, []);
    snapshot[MONO as usize] = 1.0;
    let automated_b = SCHEMA.sound(&snapshot);
    replay(&mut state, true, &mut snapshot);
    assert_eq!(snapshot[MONO as usize], 0.0);
    replay(&mut state, false, &mut snapshot);
    assert_eq!(SCHEMA.sound(&snapshot), automated_b);
}

#[test]
fn copy_undo_reverts_only_inactive_sound_and_preserves_active_automation() {
    let mut snapshot = SCHEMA.defaults();
    let mut state = EditingState::new(&SCHEMA, &snapshot);
    let mut comparison = state.comparison(&snapshot);
    *comparison.origins.get_mut(1).expect("B origin") =
        Some(origin("22222222222222222222222222222222", "B source", &snapshot));
    snapshot[GAIN as usize] = 0.25;
    *comparison.origins.first_mut().expect("A origin") =
        Some(origin("11111111111111111111111111111111", "A source", &snapshot));
    state.restore_comparison(comparison.clone());
    state.begin();
    state.copy(&snapshot);
    state.end(&snapshot);
    let copied = SCHEMA.sound(&snapshot);
    snapshot[GAIN as usize] = 0.75;
    let automated = SCHEMA.sound(&snapshot);
    let command = replay(&mut state, true, &mut snapshot);
    assert_eq!(command.changes, []);
    assert_eq!(SCHEMA.sound(&snapshot), automated);
    assert_eq!(state.comparison.slots.first(), Some(&automated));
    assert_eq!(state.comparison.slots.get(1), comparison.slots.get(1));
    assert_eq!(state.comparison.origins, comparison.origins);
    replay(&mut state, false, &mut snapshot);
    assert_eq!(state.comparison.slots.first(), Some(&automated));
    assert_eq!(state.comparison.slots.get(1), Some(&copied));
    assert_eq!(state.comparison.origins, comparison.origins);
}

#[test]
fn rejected_metadata_only_copy_keeps_redo_and_slot_contents() {
    let mut snapshot = SCHEMA.defaults();
    let mut state = EditingState::new(&SCHEMA, &snapshot);
    snapshot[GAIN as usize] = 0.25;
    state.begin();
    state.copy(&snapshot);
    state.end(&snapshot);
    let before = state.comparison(&snapshot);
    state.begin_replay(true, &snapshot).expect("undo copy");
    state.complete_replay(true, &snapshot, false);
    assert_eq!(state.comparison, before);
    assert!(state.can_undo());
    assert!(!state.can_redo());
    replay(&mut state, true, &mut snapshot);
    assert_eq!(state.comparison.slots.get(1), Some(&SCHEMA.sound(&SCHEMA.defaults())));
}

#[test]
fn accepted_readback_updates_only_replayed_ids_and_preserves_modified_status() {
    let initial = SCHEMA.defaults();
    let change = |after| ParameterChange {
        id: GAIN,
        before: initial[GAIN as usize],
        after,
    };
    let mut snapshot = initial;
    let mut state = EditingState::new(&SCHEMA, &snapshot);
    let before = state.comparison(&snapshot);
    let mut target = snapshot;
    target[GAIN as usize] = 0.25;
    let mut after = before.clone();
    *after.slots.first_mut().expect("active sound") = SCHEMA.sound(&target);
    *after.origins.first_mut().expect("origin") = Some(origin("11111111111111111111111111111111", "Source", &target));
    state.history.push(Command {
        changes: vec![change(target[GAIN as usize])],
        metadata: Some(MetadataChange { before, after }),
    });
    snapshot[MONO as usize] = 1.0;
    let requested = state.begin_replay(false, &snapshot).expect("redo preset");
    apply(&requested, false, &mut snapshot);
    snapshot[GAIN as usize] = 0.251;
    snapshot[PAN as usize] = 0.75;
    state.complete_replay(false, &snapshot, true);
    let comparison = state.comparison(&snapshot);
    let origin = comparison
        .origins
        .first()
        .and_then(Option::as_ref)
        .expect("source origin");
    let effective = origin.effective.expect("accepted baseline");
    target[GAIN as usize] = 0.251;
    assert_eq!(origin.baseline.values.first(), Some(&0.25));
    assert_eq!(effective, SCHEMA.sound(&target));
    assert_ne!(comparison.slots.first(), Some(&effective));
    let stored = state.history.first().expect("command");
    assert_eq!(stored.changes, [change(0.251)]);
    assert_eq!(
        stored.metadata.as_ref().expect("metadata").after.slots.first(),
        Some(&effective)
    );
    replay(&mut state, true, &mut snapshot);
    assert_eq!(snapshot[MONO as usize], 1.0);
    let retry = state.begin_replay(false, &snapshot).expect("redo accepted target");
    assert_eq!(retry.changes, [change(0.251)]);
    apply(&retry, false, &mut snapshot);
    state.complete_replay(false, &snapshot, true);
    let comparison = state.comparison(&snapshot);
    assert_ne!(
        comparison.slots.first(),
        comparison
            .origins
            .first()
            .and_then(Option::as_ref)
            .and_then(|origin| origin.effective)
            .as_ref(),
    );
}

#[test]
fn restore_invalidates_inflight_replay_and_stale_completion() {
    let mut snapshot = SCHEMA.defaults();
    let mut state = EditingState::new(&SCHEMA, &snapshot);
    snapshot[GAIN as usize] = 0.25;
    switch(&mut state, 1, &mut snapshot);
    state.begin_replay(true, &snapshot).expect("undo switch");
    snapshot[GAIN as usize] = 0.125;
    state.synchronize(1, &snapshot);
    let comparison = state.comparison(&snapshot);
    state.complete_replay(true, &snapshot, false);
    assert_eq!(state.comparison, comparison);
    assert!(!state.can_undo());
    assert!(!state.can_redo());
    assert!(state.rejected_replay.is_none());
}

#[test]
fn opposite_direction_completion_does_not_consume_the_ticket() {
    let mut snapshot = SCHEMA.defaults();
    let mut state = EditingState::new(&SCHEMA, &snapshot);
    snapshot[GAIN as usize] = 0.25;
    switch(&mut state, 1, &mut snapshot);
    let command = state.begin_replay(true, &snapshot).expect("undo switch");
    state.complete_replay(false, &snapshot, true);
    assert!(state.replay.is_some());
    apply(&command, true, &mut snapshot);
    state.complete_replay(true, &snapshot, true);
    assert!(state.can_redo());
}
