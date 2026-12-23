//! Chronological local history and comparison ownership shared across editor lifetimes.
//!
//! Call only from UI or non-audio state callbacks.
//! No method invokes a host, touches the processor, or accesses a preset file.

use crate::schema::SoundSchema;
use crate::sound::{ComparisonState, PresetOrigin, SoundSnapshot};
use crate::values::NormalizedValues;

#[cfg(test)]
#[path = "editing_replay_tests.rs"]
mod replay_tests;

/// Bounded local history is transient and never included in saved projects.
const HISTORY_CAPACITY: usize = 128;

/// Value of one touched parameter before and after a local command.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParameterChange {
    /// Stable parameter id.
    pub id: u32,
    /// Normalized value before the command.
    pub before: f64,
    /// Normalized value after the command.
    pub after: f64,
}

/// One explicit user command changes only touched parameters and optional comparison metadata.
#[derive(Clone, Debug)]
pub struct Command {
    /// Before and after values for touched ids. Host automation never adds entries by itself.
    pub changes: Vec<ParameterChange>,
    /// Comparison selection, sounds, and provenance around a metadata command.
    metadata: Option<MetadataChange>,
}

/// Non-audio owner is protected by the parameter allocation's short editing mutex.
pub struct EditingState {
    /// Description of the plugin, which tells sound parameters from audition ones.
    schema: &'static SoundSchema,
    /// Last synchronized host-restore identity.
    generation: u64,
    /// Non-sound command changes invalidate retained plot origins without impersonating a host recall.
    interaction_epoch: u64,
    /// Count of finished local commands that changed the sound, which host automation never advances.
    local_revision: u64,
    /// Persistent comparisons, independent of transient history.
    comparison: ComparisonState,
    /// Chronological commands including ordinary edits, A/B, copy, and preset recall.
    history: Vec<Command>,
    /// Next redo position within the retained history.
    position: usize,
    /// Nested local gesture depth.
    depth: usize,
    /// First touched values for the outer gesture.
    pending: Vec<TouchedValue>,
    /// Captured metadata before a comparison command.
    metadata_before: Option<ComparisonState>,
    /// Speculative cursor and metadata stay recoverable while host callbacks run outside the mutex.
    replay: Option<ReplayTicket>,
    /// A failed replay keeps its intended targets even if some parameter writes were accepted.
    rejected_replay: Option<ReplayTicket>,
}

/// Comparison before and after a command that changed its selection, sounds, or provenance.
#[derive(Clone, Debug)]
struct MetadataChange {
    /// Comparison that an undo returns to.
    before: ComparisonState,
    /// Comparison that a redo returns to.
    after: ComparisonState,
}

/// First value of a parameter that the open command touched.
struct TouchedValue {
    /// Stable parameter id.
    id: u32,
    /// Normalized value before the first local write.
    before: f64,
}

/// One in-flight replay retains its rollback metadata until all host callbacks have returned.
struct ReplayTicket {
    /// Direction identifies the command until its host writes have completed.
    undo: bool,
    /// Retained command index, independent of the speculative cursor position.
    index: usize,
    /// Cursor to restore when any host write is rejected.
    previous_position: usize,
    /// Authoritative outgoing sound and metadata to restore on rejection.
    previous_comparison: ComparisonState,
    /// Exact requested ids remain separate from their accepted readback.
    command: Command,
    /// Speculative metadata is reused unchanged when a rejected command is retried.
    target_comparison: ComparisonState,
    /// A matching preset reference is adjusted only for replayed ids.
    effective_source: Option<SoundSnapshot>,
}

impl ParameterChange {
    /// Returns the value that undoing or redoing the command writes.
    #[must_use]
    pub const fn target(self, undo: bool) -> f64 {
        if undo { self.before } else { self.after }
    }
}

impl EditingState {
    /// Allocates the non-audio service before exposing the parameter allocation to a host.
    #[must_use]
    pub fn new(schema: &'static SoundSchema, values: &NormalizedValues) -> Self {
        Self {
            schema,
            generation: 0,
            interaction_epoch: 0,
            local_revision: 0,
            comparison: ComparisonState::from_sound(schema.sound(values)),
            history: Vec::new(),
            position: 0,
            depth: 0,
            pending: Vec::new(),
            metadata_before: None,
            replay: None,
            rejected_replay: None,
        }
    }

    /// Lazily clears transient edits after host recall, without imposing a history lock on audio automation.
    pub fn synchronize(&mut self, generation: u64, values: &NormalizedValues) {
        if self.generation != generation {
            self.generation = generation;
            self.interaction_epoch = self.interaction_epoch.wrapping_add(1);
            self.comparison = ComparisonState::from_sound(self.schema.sound(values));
            {
                self.history.clear();
                self.position = 0;
                self.depth = 0;
                self.pending.clear();
                self.metadata_before = None;
                self.replay = None;
                self.rejected_replay = None;
            }
        }
    }

    /// Installs independently validated project comparisons after sound recall invalidates local history.
    pub fn restore_comparison(&mut self, comparison: ComparisonState) {
        self.comparison = comparison;
    }

    /// Captures live automation for the active slot without treating it as a local history action.
    #[must_use]
    pub fn comparison(&self, values: &NormalizedValues) -> ComparisonState {
        let mut comparison = self.comparison.clone();
        if let Some(slot) = comparison.slots.get_mut(comparison.active) {
            *slot = self.schema.sound(values);
        }
        comparison
    }

    /// Opens a nested transaction. No-op transactions preserve the existing redo branch.
    pub fn begin(&mut self) {
        if self.depth == 0 {
            self.pending.clear();
            self.metadata_before = None;
        }
        self.depth += 1;
    }

    /// Captures a touched value before its first local write, never after a host callback has changed it.
    pub fn touch(&mut self, id: u32, value: f64) {
        if self.depth > 0 && !self.pending.iter().any(|touched| touched.id == id) {
            self.pending.push(TouchedValue { id, before: value });
        }
    }

    /// Closes the outer command using actual readback, with no host callbacks while ownership is borrowed.
    pub fn end(&mut self, values: &NormalizedValues) {
        if self.depth == 0 {
            return;
        }
        self.depth -= 1;
        if self.depth != 0 {
            return;
        }
        let changes = std::mem::take(&mut self.pending)
            .into_iter()
            .filter_map(|TouchedValue { id, before }| {
                let after = parameter_value(values, id);
                (before.to_bits() != after.to_bits()).then_some(ParameterChange { id, before, after })
            })
            .collect::<Vec<_>>();
        let metadata = self.metadata_before.take().and_then(|before| {
            let after = self.comparison(values);
            (before != after).then_some(MetadataChange { before, after })
        });
        if changes.is_empty() && metadata.is_none() {
            return;
        }
        if changes
            .iter()
            .any(|change| self.schema.sound_ids().any(|id| id == change.id))
        {
            self.local_revision = self.local_revision.wrapping_add(1);
        }
        self.rejected_replay = None;
        self.history.truncate(self.position);
        if self.history.len() == HISTORY_CAPACITY {
            self.history.remove(0);
        }
        self.history.push(Command { changes, metadata });
        self.position = self.history.len();
    }

    /// Publishes comparison metadata before parameter callbacks can reenter project save.
    pub fn switch(&mut self, slot: usize, values: &NormalizedValues) -> Option<SoundSnapshot> {
        if slot >= 2 || slot == self.comparison.active {
            return None;
        }
        let before = self.comparison(values);
        let target = *before.slots.get(slot)?;
        self.metadata_before = Some(before.clone());
        self.comparison = before;
        self.comparison.active = slot;
        self.interaction_epoch = self.interaction_epoch.wrapping_add(1);
        Some(target)
    }

    /// Copies sound only into the other slot, preserving that slot's selected-preset identity and baseline.
    pub fn copy(&mut self, values: &NormalizedValues) {
        let before = self.comparison(values);
        self.metadata_before = Some(before.clone());
        self.comparison = before;
        let other = 1 - self.comparison.active;
        if let Some(slot) = self.comparison.slots.get_mut(other) {
            *slot = self.schema.sound(values);
        }
    }

    /// Selects a preset before recall, retaining its baseline independently from a transient library binding.
    pub fn select_preset(&mut self, origin: PresetOrigin, values: &NormalizedValues) {
        self.interaction_epoch = self.interaction_epoch.wrapping_add(1);
        let before = self.comparison(values);
        self.metadata_before = Some(before.clone());
        self.comparison = before;
        if let Some(slot) = self.comparison.origins.get_mut(self.comparison.active) {
            *slot = Some(origin);
        }
    }

    /// Updates only the selected source name, preserving sound, identity, and modified baseline.
    pub fn rename_origin(&mut self, id: &str, name: String, values: &NormalizedValues) {
        let before = self.comparison(values);
        if let Some(Some(origin)) = self.comparison.origins.get_mut(self.comparison.active)
            && origin.id == id
        {
            origin.name = name;
            self.metadata_before = Some(before);
        }
    }

    /// Finishes recall with exact accepted sound while preserving the independent source baseline.
    pub fn set_effective_origin(&mut self, sound: SoundSnapshot) {
        if let Some(Some(origin)) = self.comparison.origins.get_mut(self.comparison.active) {
            origin.effective = Some(sound);
        }
    }

    /// Tells a local edit of the sound apart from host automation of the same parameters since a capture.
    /// Undo, redo, and comparison changes invalidate a pending preset operation through its epoch instead.
    #[must_use]
    pub const fn local_revision(&self) -> u64 {
        self.local_revision
    }

    /// Captures interaction cancellation independently from stable sound and state identities.
    #[must_use]
    pub const fn interaction_epoch(&self) -> u64 {
        self.interaction_epoch
    }

    /// Reports availability without modifying the chronological history.
    #[must_use]
    pub const fn can_undo(&self) -> bool {
        self.depth == 0 && self.replay.is_none() && self.position > 0
    }

    /// Reports the redo branch without manufacturing entries from host automation.
    #[must_use]
    pub const fn can_redo(&self) -> bool {
        self.depth == 0 && self.replay.is_none() && self.position < self.history.len()
    }

    /// Completes host writes outside the editing mutex, committing readback only after every write was accepted.
    /// Rejection restores cursor and metadata without pretending partially accepted audio writes were rolled back.
    /// The caller reports that failure and may retry the same direction with the original intended targets.
    pub fn complete_replay(&mut self, undo: bool, values: &NormalizedValues, success: bool) {
        let Some(ticket) = self.replay.take_if(|ticket| ticket.undo == undo) else {
            return;
        };
        if !success {
            self.position = ticket.previous_position;
            self.comparison = ticket.previous_comparison.clone();
            self.rejected_replay = Some(ticket);
            self.interaction_epoch = self.interaction_epoch.wrapping_add(1);
            return;
        }

        let accepted_sound = self.schema.sound(values);
        if let Some(slot) = self.comparison.slots.get_mut(self.comparison.active) {
            *slot = accepted_sound;
        }
        let effective = ticket.effective_source.map(|mut sound| {
            accept_replay(self.schema, &mut sound, &ticket.command.changes, values);
            sound
        });
        if let Some(effective) = effective
            && let Some(Some(origin)) = self.comparison.origins.get_mut(self.comparison.active)
        {
            origin.effective = Some(effective);
        }
        if let Some(command) = self.history.get_mut(ticket.index) {
            if let Some(MetadataChange { before, after }) = &mut command.metadata {
                let comparison = if undo { before } else { after };
                if let Some(sound) = comparison.slots.get_mut(comparison.active) {
                    accept_replay(self.schema, sound, &ticket.command.changes, values);
                }
                if let Some(effective) = effective
                    && let Some(Some(origin)) = comparison.origins.get_mut(comparison.active)
                {
                    origin.effective = Some(effective);
                }
            }
            for ParameterChange { id, before, after } in &mut command.changes {
                if ticket.command.changes.iter().any(|change| change.id == *id) {
                    if undo {
                        *before = parameter_value(values, *id);
                    } else {
                        *after = parameter_value(values, *id);
                    }
                }
            }
        }
        self.rejected_replay = None;
    }

    /// Captures rollback ownership and publishes narrow metadata before callbacks can reenter project save.
    /// The returned command is applied only after releasing the editing mutex, then completed with its acceptance.
    pub fn begin_replay(&mut self, undo: bool, values: &NormalizedValues) -> Option<Command> {
        if (undo && !self.can_undo()) || (!undo && !self.can_redo()) {
            return None;
        }
        let index = if undo { self.position - 1 } else { self.position };
        let ticket = if let Some(ticket) = self
            .rejected_replay
            .take()
            .filter(|ticket| ticket.undo == undo && ticket.index == index)
        {
            ticket
        } else {
            let mut command = self.history.get(index)?.clone();
            let previous_comparison = self.comparison(values);
            let mut target_comparison = previous_comparison.clone();
            if let Some(metadata) = &command.metadata {
                let MetadataChange { before, after } = metadata;
                let target = metadata.target(undo);
                for slot in 0..2 {
                    if before.slots.get(slot) != after.slots.get(slot) && before.active == after.active {
                        let target_sound = target.slots.get(slot)?;
                        let sound = target_comparison.slots.get_mut(slot)?;
                        if slot == target_comparison.active {
                            apply_replay(self.schema, sound, &command.changes, undo);
                        } else {
                            *sound = *target_sound;
                        }
                    }
                    if before.active == after.active && before.origins.get(slot) != after.origins.get(slot) {
                        target_comparison
                            .origins
                            .get_mut(slot)?
                            .clone_from(target.origins.get(slot)?);
                    }
                }
                if before.active != after.active {
                    target_comparison.active = target.active;
                    let outgoing = self.schema.sound(values);
                    let destination = target_comparison.slots.get(target.active)?;
                    command.changes = self
                        .schema
                        .sound_ids()
                        .zip(outgoing.values.iter().zip(destination.values.iter()))
                        .filter_map(|(id, (&current, &target))| {
                            (current.to_bits() != target.to_bits()).then_some(ParameterChange {
                                id,
                                before: if undo { target } else { current },
                                after: if undo { current } else { target },
                            })
                        })
                        .collect();
                }
            }
            let effective_source = command
                .metadata
                .as_ref()
                .filter(|_| !command.changes.is_empty())
                .and_then(|metadata| {
                    let MetadataChange { before, after } = metadata;
                    let target = metadata.target(undo);
                    // A switch recalls its retained destination, while other commands own only their historical ids.
                    let source = if before.active == after.active {
                        target.slots.get(target.active)
                    } else {
                        target_comparison.slots.get(target_comparison.active)
                    };
                    target_comparison
                        .origins
                        .get(target_comparison.active)
                        .and_then(Option::as_ref)
                        .map(|origin| origin.effective.unwrap_or(origin.baseline))
                        .filter(|effective| Some(effective) == source)
                });
            ReplayTicket {
                undo,
                index,
                previous_position: self.position,
                previous_comparison,
                command,
                target_comparison,
                effective_source,
            }
        };
        self.position = if undo { index } else { index + 1 };
        self.comparison = ticket.target_comparison.clone();
        self.interaction_epoch = self.interaction_epoch.wrapping_add(1);
        let command = ticket.command.clone();
        self.replay = Some(ticket);
        Some(command)
    }
}

impl MetadataChange {
    /// Returns the comparison that undoing or redoing the command returns to.
    const fn target(&self, undo: bool) -> &ComparisonState {
        if undo { &self.before } else { &self.after }
    }
}

/// Applies only replay-owned sound ids, preserving unrelated automation and preset reference values.
fn apply_replay(schema: &SoundSchema, sound: &mut SoundSnapshot, changes: &[ParameterChange], undo: bool) {
    for (value, id) in sound.values.iter_mut().zip(schema.sound_ids()) {
        if let Some(change) = changes.iter().find(|change| change.id == id) {
            *value = change.target(undo);
        }
    }
}

/// Retains normalization readback only for ids owned by this replay, never the whole live sound.
fn accept_replay(
    schema: &SoundSchema,
    sound: &mut SoundSnapshot,
    changes: &[ParameterChange],
    values: &NormalizedValues,
) {
    for (value, id) in sound.values.iter_mut().zip(schema.sound_ids()) {
        if changes.iter().any(|change| change.id == id) {
            *value = parameter_value(values, id);
        }
    }
}

/// Reads a parameter from detached values, zero for an unknown id.
fn parameter_value(values: &NormalizedValues, id: u32) -> f64 {
    values.get(id as usize).copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_schema::{BYPASS, CURRENT_LENGTH, GAIN, MONO, SCHEMA, SOLO};

    /// Bypass and Solo never change a sound, while every other control does.
    #[test]
    fn a_sound_omits_the_audition_controls_only() {
        let before = SCHEMA.sound(&SCHEMA.defaults());
        let mut snapshot = SCHEMA.defaults();
        snapshot[BYPASS as usize] = 1.0;
        snapshot[SOLO as usize] = 1.0;
        assert_eq!(SCHEMA.sound(&snapshot), before);
        snapshot[MONO as usize] = 1.0;
        assert_ne!(SCHEMA.sound(&snapshot), before);
        assert_eq!(before.values.len(), CURRENT_LENGTH);
    }

    #[test]
    fn touched_history_is_nested_bounded_and_noops_keep_redo() {
        let mut snapshot = SCHEMA.defaults();
        let mut state = EditingState::new(&SCHEMA, &snapshot);
        state.begin();
        state.begin();
        state.touch(GAIN, snapshot[GAIN as usize]);
        snapshot[GAIN as usize] = 0.25;
        state.end(&snapshot);
        assert!(!state.can_undo());
        state.end(&snapshot);
        assert!(state.can_undo());
        let undo = state.begin_replay(true, &snapshot).expect("undo");
        assert_eq!(
            undo.changes,
            [ParameterChange {
                id: GAIN,
                before: SCHEMA.defaults()[0],
                after: 0.25,
            }]
        );
        snapshot[GAIN as usize] = SCHEMA.defaults()[0];
        state.complete_replay(true, &snapshot, true);
        state.begin();
        state.end(&snapshot);
        assert!(state.can_redo());
        state.synchronize(1, &snapshot);
        assert!(!state.can_undo());
        assert!(!state.can_redo());
        for index in 0..200 {
            state.begin();
            state.touch(GAIN, snapshot[GAIN as usize]);
            snapshot[GAIN as usize] = f64::from(index) / 200.0;
            state.end(&snapshot);
        }
        assert_eq!(state.history.len(), HISTORY_CAPACITY);
    }

    #[test]
    fn comparisons_capture_automation_and_copy_is_undoable_metadata() {
        let mut snapshot = SCHEMA.defaults();
        let mut state = EditingState::new(&SCHEMA, &snapshot);
        snapshot[GAIN as usize] = 0.25;
        state.begin();
        let target = state.switch(1, &snapshot).expect("switch B");
        assert_eq!(target, SCHEMA.sound(&SCHEMA.defaults()));
        state.touch(GAIN, snapshot[GAIN as usize]);
        snapshot[GAIN as usize] = SCHEMA.defaults()[0];
        state.end(&snapshot);
        assert_eq!(state.comparison.active, 1);
        assert_eq!(state.comparison.slots[0].values[0], 0.25);
        state.begin_replay(true, &snapshot).expect("undo switch");
        snapshot[GAIN as usize] = 0.25;
        state.complete_replay(true, &snapshot, true);
        assert_eq!(state.comparison.active, 0);
        state.begin();
        state.copy(&snapshot);
        state.end(&snapshot);
        assert_eq!(state.comparison.slots[1], SCHEMA.sound(&snapshot));
        state.begin_replay(true, &snapshot).expect("undo copy");
        state.complete_replay(true, &snapshot, true);
        assert_eq!(state.comparison.slots[1], SCHEMA.sound(&SCHEMA.defaults()));
    }

    #[test]
    fn local_revision_counts_finished_sound_edits_but_not_automation_or_audition() {
        let mut snapshot = SCHEMA.defaults();
        let mut state = EditingState::new(&SCHEMA, &snapshot);
        // Host automation changes the snapshot without a command.
        snapshot[GAIN as usize] = 0.25;
        state.begin();
        state.end(&snapshot);
        assert_eq!(state.local_revision, 0);
        state.begin();
        state.touch(BYPASS, snapshot[BYPASS as usize]);
        snapshot[BYPASS as usize] = 1.0;
        state.end(&snapshot);
        assert_eq!(state.local_revision, 0);
        // An edit and its reversal are two edits, although the sound ends where it began.
        for gain in [0.75, 0.25] {
            state.begin();
            state.touch(GAIN, snapshot[GAIN as usize]);
            snapshot[GAIN as usize] = gain;
            state.end(&snapshot);
        }
        assert_eq!(state.local_revision, 2);
    }
}
