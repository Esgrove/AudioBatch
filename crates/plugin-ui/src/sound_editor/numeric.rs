//! Exact value entry: uncommitted text that never reaches a parameter before its commit.

use std::ops::Deref;

use plugin_shared_framework::{ParameterKind, ParameterSpec, ParameterStore};

use super::{EditRules, SoundEditor};
use crate::controls::format_value;

/// Uncommitted text of one parameter's value entry, which refreshes and automation never change.
#[derive(Clone, Debug)]
pub struct NumericDraft {
    /// Restore generation the entry belongs to.
    generation: u64,
    /// Edited parameter.
    pub id: u32,
    /// Text as typed.
    pub text: String,
    /// Text of the value when the entry opened or last committed.
    baseline: String,
    /// Whether the last commit rejected the text.
    pub invalid: bool,
    /// Whether the text differs from the baseline.
    dirty: bool,
}

impl<Parameters, Rules> SoundEditor<Parameters, Rules>
where
    Parameters: Deref<Target = ParameterStore>,
    Rules: EditRules,
{
    /// Returns the open value entry.
    #[must_use]
    pub const fn numeric_draft(&self) -> Option<&NumericDraft> {
        self.numeric_draft.as_ref()
    }

    /// Returns the open value entry of one parameter.
    #[must_use]
    pub fn draft_of(&self, id: u32) -> Option<&NumericDraft> {
        self.numeric_draft.as_ref().filter(|draft| draft.id == id)
    }

    /// Commits the open value entry before another control hides it or changes the same parameter.
    pub fn finish_numeric(&mut self) {
        if let Some(id) = self.numeric_draft.as_ref().map(|draft| draft.id) {
            self.commit_numeric(id, true);
        }
    }

    /// Commits the open value entry before keyboard focus moves on, keeping rejected text visible.
    pub fn commit_before_traversal(&mut self) {
        if let Some(id) = self.numeric_draft.as_ref().map(|draft| draft.id) {
            self.commit_numeric(id, false);
        }
    }

    /// Stores native typing without touching the parameter.
    pub(super) fn edit_numeric(&mut self, id: u32, text: String) {
        self.focus_numeric(id);
        if let Some(draft) = &mut self.numeric_draft {
            draft.dirty = text != draft.baseline;
            draft.text = text;
            draft.invalid = false;
        }
    }

    /// Opens an entry without claiming a host gesture or replacing unfinished typing.
    pub(super) fn focus_numeric(&mut self, id: u32) {
        if self.modal_shown() || self.draft_of(id).is_some() {
            return;
        }
        let Some(spec) = self.specification(id) else {
            return;
        };
        let generation = self.parameters.restore_generation();
        self.finish_numeric();
        self.end_gesture();
        if !self.accepts(generation) {
            return;
        }
        let text = format_value(spec, self.normalized(id));
        self.numeric_draft = Some(NumericDraft {
            generation,
            id,
            baseline: text.clone(),
            text,
            invalid: false,
            dirty: false,
        });
    }

    /// Discards the entry of one parameter.
    pub(super) fn cancel_numeric(&mut self, id: u32) {
        if self.draft_of(id).is_some() {
            self.numeric_draft = None;
        }
    }

    /// Publishes a valid entry as one balanced host edit.
    /// Losing the focus discards invalid text, while Enter keeps it visible with its error.
    pub(super) fn commit_numeric(&mut self, id: u32, blur: bool) {
        let Some(mut draft) = self.numeric_draft.take() else {
            return;
        };
        if draft.generation != self.parameters.restore_generation() {
            return;
        }
        if draft.id != id {
            self.numeric_draft = Some(draft);
            return;
        }
        if !draft.dirty {
            if !blur {
                self.numeric_draft = Some(draft);
            }
            return;
        }
        let Some(spec) = self.specification(id) else {
            return;
        };
        if let Some(value) = parse_numeric(spec, &draft.text) {
            self.change(id, value);
            self.end_gesture();
            if !blur && self.accepts(draft.generation) {
                draft.text = format_value(spec, self.normalized(id));
                draft.baseline.clone_from(&draft.text);
                draft.dirty = false;
                draft.invalid = false;
                self.numeric_draft = Some(draft);
            }
        } else if !blur {
            draft.invalid = true;
            self.numeric_draft = Some(draft);
        }
    }
}

/// Accepts the displayed mute spelling without changing the host's finite parameter parser.
fn parse_numeric(spec: ParameterSpec, text: &str) -> Option<f64> {
    if spec.kind == ParameterKind::BandGain
        && matches!(
            text.trim().to_ascii_lowercase().as_str(),
            "-inf" | "-inf db" | "-∞" | "-∞ db"
        )
    {
        Some(0.0)
    } else {
        spec.parse(text)
    }
}
