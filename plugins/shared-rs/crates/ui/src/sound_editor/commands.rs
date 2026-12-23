//! Local history, comparison, and preset commands of the sound editor.

use std::ops::Deref;

use plugin_shared_framework::{EditingState, ParameterStore, PresetOrigin, UserPreset};

use super::presets::{Outcome, Request};
use super::{ControlMessage, EditRules, PresetAction, SoundEditor};

impl<Parameters, Rules> SoundEditor<Parameters, Rules>
where
    Parameters: Deref<Target = ParameterStore>,
    Rules: EditRules,
{
    /// Derives modified status from the source baseline rather than serializing a stale derived flag.
    #[must_use]
    pub fn preset_label(&self) -> String {
        let comparison = self
            .parameters
            .with_editing(|editing, snapshot| editing.comparison(snapshot));
        comparison
            .origins
            .get(comparison.active)
            .and_then(Option::as_ref)
            .map_or_else(
                || "Unsaved sound".into(),
                |origin| {
                    format!(
                        "{}{}",
                        origin.name,
                        if origin.effective.unwrap_or(origin.baseline) == self.parameters.sound() {
                            ""
                        } else {
                            " *"
                        }
                    )
                },
            )
    }

    /// Keeps preset modal commands separate from sound and display updates.
    pub(super) fn update_preset(&mut self, message: ControlMessage) {
        match message {
            ControlMessage::Presets => {
                if self.prepare_command().is_none() {
                    return;
                }
                self.presets.shown = !self.presets.shown;
                if self.presets.shown {
                    self.start_preset(PresetAction::Refresh);
                }
            }
            ControlMessage::PresetName(name) => self.presets.name = name,
            ControlMessage::PresetPath(path) => self.presets.path = path,
            ControlMessage::PresetAction(action) => {
                if matches!(action, PresetAction::Save | PresetAction::Rename | PresetAction::Delete) {
                    self.presets.confirmation = Some(action);
                } else {
                    self.start_preset(action);
                }
            }
            ControlMessage::ConfirmPreset => {
                if let Some(action) = self.presets.confirmation.take() {
                    self.start_preset(action);
                }
            }
            ControlMessage::CancelPreset => {
                self.presets.confirmation = None;
                self.presets.shown = false;
            }
            ControlMessage::PresetLoad(index) => self.load_preset(index),
            _ => {}
        }
    }

    /// Applies file completions only to their captured restore generation and slot.
    /// Failures and listings do not depend on the project, so they are shown even after it changed.
    /// A load also needs a sound without local edits since it began, while host automation never rejects it.
    /// A saved preset becomes the baseline of its slot, so any later change shows it as modified.
    pub(super) fn poll_presets(&mut self) {
        if !self.binding.is_open() {
            return;
        }
        let Some(completion) = self.presets.poll() else {
            return;
        };
        let comparison = self
            .parameters
            .with_editing(|editing, snapshot| editing.comparison(snapshot));
        let stale = completion.generation != self.parameters.restore_generation()
            || completion.epoch != self.presets.epoch
            || completion.slot != comparison.active;
        match completion.result {
            Err(error) => self.presets.error = Some(error),
            Ok(Outcome::Listed(entries)) => {
                self.presets.entries = entries;
                self.presets.error = None;
            }
            Ok(_) if stale => {
                self.presets.error =
                    Some("The project or comparison changed while the preset operation completed".into());
            }
            Ok(Outcome::Loaded(preset)) => {
                let revision = self.parameters.with_editing(|editing, _| editing.local_revision());
                if completion.local_revision == revision {
                    self.recall_preset(preset);
                } else {
                    self.presets.error =
                        Some("The sound was edited while the preset was being read. Select it again".into());
                }
            }
            Ok(Outcome::Saved(preset)) => {
                self.parameters.with_editing(|editing, snapshot| {
                    editing.begin();
                    editing.select_preset(
                        PresetOrigin {
                            id: preset.id.clone(),
                            name: preset.name.clone(),
                            baseline: preset.sound,
                            effective: None,
                        },
                        snapshot,
                    );
                    editing.end(snapshot);
                });
                self.presets.name.clone_from(&preset.name);
                *self.presets.bound.get_mut(comparison.active).expect("active slot") = Some(preset);
                self.binding.mark_dirty();
                if self.binding.is_open() && completion.generation == self.parameters.restore_generation() {
                    self.start_preset(PresetAction::Refresh);
                }
            }
            Ok(Outcome::Renamed(preset)) => {
                self.parameters.with_editing(|editing, snapshot| {
                    editing.begin();
                    editing.rename_origin(&preset.id, preset.name.clone(), snapshot);
                    editing.end(snapshot);
                });
                self.presets.name.clone_from(&preset.name);
                *self.presets.bound.get_mut(comparison.active).expect("active slot") = Some(preset);
                self.binding.mark_dirty();
                if self.binding.is_open() && completion.generation == self.parameters.restore_generation() {
                    self.start_preset(PresetAction::Refresh);
                }
            }
            Ok(Outcome::Reconnected(preset)) => {
                *self.presets.bound.get_mut(comparison.active).expect("active slot") = Some(preset);
                self.presets.error = None;
            }
            Ok(Outcome::Deleted) => {
                *self.presets.bound.get_mut(comparison.active).expect("active slot") = None;
                self.start_preset(PresetAction::Refresh);
            }
            Ok(Outcome::Imported) => self.start_preset(PresetAction::Refresh),
            Ok(Outcome::Exported) => self.presets.error = None,
        }
    }

    /// Replays only touched values, without coupling linked controls or recording automation as local edits.
    pub(super) fn replay_history(&mut self, undo: bool) {
        let Some(generation) = self.prepare_command() else {
            return;
        };
        let command = self
            .parameters
            .with_editing(|editing, snapshot| editing.begin_replay(undo, snapshot));
        if let Some(command) = command {
            let targets = command
                .changes
                .into_iter()
                .map(|change| (change.id, change.target(undo)))
                .collect::<Vec<_>>();
            let success = self.recall_values(&targets, generation, false);
            if generation == self.parameters.restore_generation() {
                self.parameters
                    .with_editing(|editing, snapshot| editing.complete_replay(undo, snapshot, success));
            }
            if !success {
                self.presets.error = Some("The host did not accept the complete history command. Some sound values may have changed. Retry Undo or Redo".into());
            }
            self.presets.invalidate();
            if self.accepts(generation) {
                self.binding.mark_dirty();
            }
        }
    }

    /// Switching captures outgoing headless automation and recalls sound only as one chronological command.
    pub(super) fn switch_comparison(&mut self, slot: usize) {
        let Some(generation) = self.prepare_command() else {
            return;
        };
        self.presets.invalidate();
        let target = self.parameters.with_editing(|editing, snapshot| {
            editing.begin();
            editing.switch(slot, snapshot)
        });
        let success = target.is_none_or(|sound| {
            self.recall_values(
                &self.parameters.schema().sound_parameters(&sound).collect::<Vec<_>>(),
                generation,
                true,
            )
        });
        if success && target.is_some() && generation == self.parameters.restore_generation() {
            self.parameters.with_editing(|editing, snapshot| {
                let current = self.parameters.schema().sound(snapshot);
                let comparison = editing.comparison(snapshot);
                if let Some(origin) = comparison.origins.get(comparison.active).and_then(Option::as_ref)
                    && target == Some(origin.effective.unwrap_or(origin.baseline))
                {
                    editing.set_effective_origin(current);
                }
            });
        }
        self.parameters.with_editing(EditingState::end);
        if target.is_some() && self.accepts(generation) {
            self.binding.mark_dirty();
        }
    }

    /// Copy changes only the other slot's sound and is undoable even though live parameters stay unchanged.
    pub(super) fn copy_comparison(&mut self) {
        if self.prepare_command().is_none() {
            return;
        }
        self.parameters.with_editing(|editing, snapshot| {
            editing.begin();
            editing.copy(snapshot);
            editing.end(snapshot);
        });
        self.binding.mark_dirty();
    }

    /// Captures file-operation inputs on the UI thread and moves only detached values to the worker.
    fn start_preset(&mut self, action: PresetAction) {
        let Some(generation) = self.prepare_command() else {
            return;
        };
        let (comparison, local_revision) = self
            .parameters
            .with_editing(|editing, snapshot| (editing.comparison(snapshot), editing.local_revision()));
        let identity = comparison
            .origins
            .get(comparison.active)
            .and_then(Option::as_ref)
            .map(|origin| origin.id.clone());
        if !matches!(
            action,
            PresetAction::Refresh
                | PresetAction::Load
                | PresetAction::SaveAs
                | PresetAction::Import
                | PresetAction::Reconnect
        ) && self
            .presets
            .bound
            .get(comparison.active)
            .and_then(Option::as_ref)
            .is_some_and(|preset| Some(&preset.id) != identity.as_ref())
        {
            self.presets.error =
                Some("The comparison's selected preset changed. Reconnect before modifying the library".into());
            return;
        }
        self.presets.start(
            action,
            Request {
                generation,
                slot: comparison.active,
                local_revision,
                sound: self.parameters.sound(),
                identity,
            },
        );
    }

    /// Recall validates the selected complete sound without affecting audition switches or display choices.
    fn load_preset(&mut self, index: usize) {
        if self.prepare_command().is_none() {
            return;
        }
        let Some(preset) = self.presets.entries.get(index).cloned() else {
            return;
        };
        let active = self
            .parameters
            .with_editing(|editing, snapshot| editing.comparison(snapshot))
            .active;
        *self.presets.bound.get_mut(active).expect("active slot") = Some(preset);
        self.start_preset(PresetAction::Load);
    }

    /// Applies an independently reread accepted library revision through normal sound transactions.
    fn recall_preset(&mut self, preset: UserPreset) {
        let Some(generation) = self.prepare_command() else {
            return;
        };
        self.parameters.with_editing(|editing, snapshot| {
            editing.begin();
            editing.select_preset(
                PresetOrigin {
                    id: preset.id.clone(),
                    name: preset.name.clone(),
                    baseline: preset.sound,
                    effective: None,
                },
                snapshot,
            );
        });
        let success = self.recall_values(
            &self
                .parameters
                .schema()
                .sound_parameters(&preset.sound)
                .collect::<Vec<_>>(),
            generation,
            true,
        );
        if success && generation == self.parameters.restore_generation() {
            self.parameters.with_editing(|editing, snapshot| {
                editing.set_effective_origin(self.parameters.schema().sound(snapshot));
            });
        }
        self.parameters.with_editing(EditingState::end);
        if self.accepts(generation) {
            let active = self
                .parameters
                .with_editing(|editing, snapshot| editing.comparison(snapshot))
                .active;
            self.presets.name.clone_from(&preset.name);
            *self.presets.bound.get_mut(active).expect("active slot") = Some(preset);
            self.binding.mark_dirty();
        }
    }

    /// Sends independently balanced host gestures and stops stale work after every potentially reentrant callback.
    fn recall_values(&self, targets: &[(u32, f64)], generation: u64, record: bool) -> bool {
        for &(id, value) in targets {
            if !self.accepts(generation) {
                return false;
            }
            if self
                .parameters
                .get(id)
                .is_some_and(|current| current.to_bits() == value.to_bits())
            {
                continue;
            }
            self.binding.begin_edit(id);
            let accepted = if self.accepts(generation) {
                if record && let Some(before) = self.parameters.get(id) {
                    self.parameters.with_editing(|editing, _| editing.touch(id, before));
                }
                self.binding.publish_value(&self.parameters, id, value)
            } else {
                false
            };
            self.binding.end_edit(id);
            if !accepted || !self.accepts(generation) {
                return false;
            }
        }
        self.accepts(generation)
    }
}
