//! Editing of sound parameters from an editor:
//! host gestures, exact value entry, local history, comparison, and presets.
//!
//! [`SoundEditor`] turns the [`ControlMessage`]s of the shared controls into balanced host edits.
//! It holds no copy of a parameter value, so host automation and recalls stay authoritative.

use std::ops::Deref;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::keyboard::Key;
use iced::keyboard::key::Named;
use iced::{Event, keyboard, mouse, touch, window};
use iced_baseview as iced;
use plugin_shared_framework::{EditingState, EditorBinding, ParameterSpec, ParameterStore};

mod commands;
mod numeric;
#[cfg(test)]
mod preset_tests;
mod presets;
#[cfg(test)]
mod tests;

pub use numeric::NumericDraft;
pub use presets::{Action as PresetAction, PresetEditor};

/// Wheel edits have no release event, so their host gesture closes after a bounded idle period.
const GESTURE_IDLE: Duration = Duration::from_millis(200);

/// Rules of one plugin for the values that a local edit writes.
/// Host automation and recalls never pass through them.
pub trait EditRules {
    /// Limits an edited normalized value, such as to keep crossovers apart.
    fn constrain(&self, _parameters: &ParameterStore, _id: u32, value: f64) -> f64 {
        value
    }

    /// Returns a second parameter that moves by the same plain amount as an edited one, such as a linked trim.
    fn follower(&self, _id: u32) -> Option<u32> {
        None
    }
}

/// Owner of every local sound edit of one open editor, on the GUI thread.
///
/// Each host callback can restore a project or close the editor,
/// so every command checks the restore generation and the binding again after each callback.
pub struct SoundEditor<Parameters, Rules>
where
    Parameters: Deref<Target = ParameterStore>,
{
    /// Authoritative parameters, local history, and comparison.
    parameters: Arc<Parameters>,
    /// Host adapter for parameter gestures.
    binding: Rc<dyn EditorBinding>,
    /// Value rules of the plugin, with their own editor choices.
    pub rules: Rules,
    /// Comparison and preset callout state.
    pub presets: PresetEditor,
    /// Whether the Settings callout covers the controls, which suppresses value entry and sound shortcuts.
    pub settings_shown: bool,
    /// Host restore generation of the pending work, so a newer restore discards it.
    restore_generation: u64,
    /// Open host gesture of a slider, key, or wheel edit.
    gesture: Option<Gesture>,
    /// Open host gesture of an edit that moves several parameters together.
    group: Option<GroupGesture>,
    /// Uncommitted value entry.
    numeric_draft: Option<NumericDraft>,
    /// Input that is held on a control, so refreshes keep the gesture open.
    held_input: Option<HeldInput>,
    /// Whether a host restore cancelled the held edit, so its remaining movement is ignored.
    input_cancelled: bool,
}

/// Open host gesture of one parameter and the parameter that follows it.
struct Gesture {
    /// Restore generation the gesture belongs to.
    generation: u64,
    /// Edited parameter.
    id: u32,
    /// Follower captured at the start, so changing the rule during an edit keeps its gestures balanced.
    follower: Option<Follower>,
    /// Time of the latest write, which closes wheel edits after an idle period.
    last_change: Instant,
}

/// Parameter that follows an edit by the same plain amount from its own starting value.
#[derive(Clone, Copy)]
struct Follower {
    /// Following parameter.
    id: u32,
    /// Plain value of the edited parameter when the gesture began.
    leader_start: f64,
    /// Plain value of the follower when the gesture began.
    start: f64,
}

/// Open host gesture of several parameters.
struct GroupGesture {
    /// Restore generation the gesture belongs to.
    generation: u64,
    /// Parameters whose host gestures are open, in their opening order.
    ids: Vec<u32>,
}

/// User input of the shared controls, addressed by stable parameter ids instead of widget or host objects.
#[derive(Clone, Debug)]
pub enum ControlMessage {
    /// Starts a captured pointer gesture on one parameter.
    Begin(u32),
    /// Writes a normalized value, opening its gesture when none is open.
    Change(u32, f64),
    /// Closes every open gesture after the release of the pointer, or when its input is lost.
    EndGesture,
    /// Keeps the open gesture while the pointer is held.
    Hold,
    /// Keeps the open gesture while a key is held, unless the pointer already holds it.
    HoldKey,
    /// Closes every open gesture after the release of a key, unless the pointer holds it.
    ReleaseKey,
    /// Flips a switch as one complete host gesture.
    Toggle(u32),
    /// Selects a normalized value as one complete host gesture, such as an entry of a choice.
    Select(u32, f64),
    /// Restores the default of a parameter as one complete host gesture, which moves a linked one with it.
    Reset(u32),
    /// Opens the exact value entry of a parameter.
    NumericFocus(u32),
    /// Stores uncommitted text of a value entry.
    NumericDraft(u32, String),
    /// Commits a value entry and keeps it open.
    NumericCommit(u32),
    /// Commits a value entry that lost its focus.
    NumericBlur(u32),
    /// Discards a value entry.
    NumericCancel(u32),
    /// Undoes the latest local edit.
    Undo,
    /// Redoes the latest undone edit.
    Redo,
    /// Selects a comparison slot.
    Compare(usize),
    /// Copies the active comparison slot to the other one.
    CopyComparison,
    /// Opens or closes the preset callout.
    Presets,
    /// Changes the name for the next preset file operation.
    PresetName(String),
    /// Changes the path for the next import or export.
    PresetPath(String),
    /// Starts a preset file operation, after a confirmation when it replaces or removes a file.
    PresetAction(PresetAction),
    /// Recalls a listed preset.
    PresetLoad(usize),
    /// Confirms the pending preset file operation.
    ConfirmPreset,
    /// Closes the preset callout.
    CancelPreset,
}

/// Input that keeps a gesture open until its own release.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HeldInput {
    /// Button of the pointer, or a finger.
    Pointer,
    /// Key that is not a modifier.
    Key,
}

impl<Parameters, Rules> SoundEditor<Parameters, Rules>
where
    Parameters: Deref<Target = ParameterStore>,
    Rules: EditRules,
{
    /// Starts without pending work, and registers the preset worker with the binding's close boundary.
    pub fn new(parameters: Arc<Parameters>, binding: Rc<dyn EditorBinding>, rules: Rules) -> Self {
        Self {
            restore_generation: parameters.restore_generation(),
            presets: PresetEditor::new(parameters.schema(), Rc::clone(&binding)),
            parameters,
            binding,
            rules,
            settings_shown: false,
            gesture: None,
            group: None,
            numeric_draft: None,
            held_input: None,
            input_cancelled: false,
        }
    }

    /// Applies one message of a shared control.
    /// The caller synchronizes with restores before and after it, because its own layout follows them too.
    pub fn update(&mut self, message: ControlMessage) {
        match message {
            ControlMessage::Begin(id) => self.begin_pointer_gesture(id),
            ControlMessage::Change(id, value) => self.change_parameter(id, value),
            ControlMessage::EndGesture => self.release_input(),
            ControlMessage::Hold => self.held_input = Some(HeldInput::Pointer),
            ControlMessage::HoldKey => {
                self.held_input.get_or_insert(HeldInput::Key);
            }
            ControlMessage::ReleaseKey => {
                if self.held_input != Some(HeldInput::Pointer) {
                    self.release_input();
                }
            }
            ControlMessage::Toggle(id) => self.toggle_parameter(id),
            ControlMessage::Select(id, value) => self.select_value(id, value),
            ControlMessage::Reset(id) => self.reset_parameter(id),
            ControlMessage::NumericFocus(id) => self.focus_numeric(id),
            ControlMessage::NumericDraft(id, text) => self.edit_numeric(id, text),
            ControlMessage::NumericCommit(id) => self.commit_numeric(id, false),
            ControlMessage::NumericBlur(id) => self.commit_numeric(id, true),
            ControlMessage::NumericCancel(id) => self.cancel_numeric(id),
            ControlMessage::Undo => self.replay_history(true),
            ControlMessage::Redo => self.replay_history(false),
            ControlMessage::Compare(slot) => self.switch_comparison(slot),
            ControlMessage::CopyComparison => self.copy_comparison(),
            ControlMessage::Presets
            | ControlMessage::PresetName(_)
            | ControlMessage::PresetPath(_)
            | ControlMessage::PresetAction(_)
            | ControlMessage::PresetLoad(_)
            | ControlMessage::ConfirmPreset
            | ControlMessage::CancelPreset => self.update_preset(message),
        }
    }

    /// Discards work from before a restore and closes its exact gestures without replaying any value.
    /// Returns whether a restore happened since the previous call.
    pub fn synchronize_restore(&mut self) -> bool {
        let generation = self.parameters.restore_generation();
        if self.restore_generation == generation {
            return false;
        }
        self.restore_generation = generation;
        self.presets.invalidate();
        self.numeric_draft = None;
        // The input stays held until its release, so the release of another one does not let its movement write again.
        self.input_cancelled |= self.held_input.is_some() || self.gesture.is_some();
        self.end_gesture();
        true
    }

    /// Accepts finished preset work and closes an idle wheel edit, without starting a host gesture.
    pub fn refresh(&mut self) {
        if !self.is_editing() {
            self.poll_presets();
        }
        if self.held_input.is_none()
            && self
                .gesture
                .as_ref()
                .is_some_and(|gesture| gesture.last_change.elapsed() > GESTURE_IDLE)
        {
            self.end_gesture();
        }
    }

    /// Reports whether a host gesture is open.
    #[must_use]
    pub const fn is_editing(&self) -> bool {
        self.gesture.is_some() || self.group.is_some()
    }

    /// Returns the parameter of the open single-parameter gesture.
    #[must_use]
    pub fn edited_parameter(&self) -> Option<u32> {
        self.gesture.as_ref().map(|gesture| gesture.id)
    }

    /// Reports whether refreshes have finished file work or an idle edit to look for.
    #[must_use]
    pub const fn has_pending_work(&self) -> bool {
        self.presets.busy() || self.gesture.is_some()
    }

    /// Reports whether a callout covers the controls, which blocks their input and focus.
    #[must_use]
    pub const fn modal_shown(&self) -> bool {
        self.settings_shown || self.presets.shown
    }

    /// Keeps global sound shortcuts out of modal dialogs and uncommitted text fields.
    #[must_use]
    pub const fn sound_shortcuts_enabled(&self) -> bool {
        !self.modal_shown() && self.numeric_draft.is_none()
    }

    /// Reads a parameter's normalized value, or zero for an unknown id.
    #[must_use]
    pub fn normalized(&self, id: u32) -> f64 {
        self.parameters.get(id).unwrap_or_default()
    }

    /// Reads a parameter's plain value, or zero for an unknown id.
    #[must_use]
    pub fn plain(&self, id: u32) -> f64 {
        self.specification(id)
            .map_or(0.0, |spec| spec.normalized_to_plain(self.normalized(id)))
    }

    /// Resolves the open value entry and gestures before another command, and returns the command's generation.
    /// Returns nothing when a host callback restored a project or closed the editor meanwhile.
    pub fn prepare_command(&mut self) -> Option<u64> {
        let generation = self.parameters.restore_generation();
        if !self.binding.is_open() {
            return None;
        }
        self.finish_numeric();
        if !self.accepts(generation) {
            return None;
        }
        self.end_gesture();
        self.accepts(generation).then_some(generation)
    }

    /// Starts a captured pointer gesture only if resolving the previous draft did not trigger a host recall.
    pub fn begin_pointer_gesture(&mut self, id: u32) {
        let generation = self.parameters.restore_generation();
        self.input_cancelled = false;
        self.finish_numeric();
        if generation == self.parameters.restore_generation() {
            self.held_input = Some(HeldInput::Pointer);
            self.begin_gesture(id);
        }
    }

    /// Rejects remaining movement after a recall, including when the raw press arrives after its first slider update.
    pub fn change_parameter(&mut self, id: u32, value: f64) {
        if self.input_cancelled {
            return;
        }
        let generation = self.parameters.restore_generation();
        self.finish_numeric();
        if generation == self.parameters.restore_generation() {
            self.change(id, value);
        }
        self.input_cancelled |= generation != self.parameters.restore_generation();
    }

    /// Flips a switch as one host gesture after any pending value entry is resolved.
    pub fn toggle_parameter(&mut self, id: u32) {
        self.write_complete(id, |value| f64::from(value < 0.5));
    }

    /// Writes one value as a complete host gesture after any pending value entry is resolved.
    /// Selecting the current value writes nothing.
    pub fn select_value(&mut self, id: u32, value: f64) {
        if self
            .parameters
            .get(id)
            .is_some_and(|current| current.to_bits() != value.to_bits())
        {
            self.write_complete(id, |_| value);
        }
    }

    /// Restores the default of a parameter as one complete host gesture.
    /// A linked parameter moves by the same amount, and a parameter at its default writes nothing.
    pub fn reset_parameter(&mut self, id: u32) {
        if self.prepare_command().is_none() {
            return;
        }
        self.input_cancelled = false;
        if let Some(default) = self.specification(id).map(|spec| spec.default_normalized)
            && self.normalized(id).to_bits() != default.to_bits()
        {
            self.change_parameter(id, default);
            self.end_gesture();
        }
    }

    /// Opens the host gestures of several parameters that one pointer drag moves together.
    pub fn begin_group(&mut self, ids: impl IntoIterator<Item = u32>) {
        let Some(generation) = self.prepare_command() else {
            return;
        };
        self.parameters.with_editing(|editing, _| editing.begin());
        let mut opened = Vec::new();
        for id in ids {
            self.binding.begin_edit(id);
            opened.push(id);
            if !self.accepts(generation) {
                break;
            }
        }
        self.group = Some(GroupGesture {
            generation,
            ids: opened,
        });
        self.held_input = Some(HeldInput::Pointer);
    }

    /// Writes the normalized value of every parameter in the open group.
    pub fn change_group(&self, value: impl Fn(u32) -> f64) {
        if let Some(group) = &self.group {
            for &id in &group.ids {
                self.write(id, value(id), group.generation);
            }
        }
    }

    /// Releases the held input and closes every open gesture, as after a release or a window resize.
    pub fn interrupt(&mut self) {
        self.held_input = None;
        self.end_gesture();
    }

    /// Closes every captured participant even if the plugin's rules changed during the edit.
    pub fn end_gesture(&mut self) {
        end_gestures(&self.parameters, &*self.binding, self.group.take(), self.gesture.take());
    }

    /// Closes every open gesture after its input was released, and accepts the movement of the next input.
    fn release_input(&mut self) {
        self.input_cancelled = false;
        self.interrupt();
    }

    /// Returns one parameter's specification.
    fn specification(&self, id: u32) -> Option<ParameterSpec> {
        self.parameters.schema().parameter(id)
    }

    /// Reports whether the editor is open and no restore happened since a command began.
    fn accepts(&self, generation: u64) -> bool {
        self.binding.is_open() && generation == self.parameters.restore_generation()
    }

    /// Writes a value derived from the current one between the edges of its own host gesture.
    fn write_complete(&mut self, id: u32, derive: impl FnOnce(f64) -> f64) {
        let generation = self.parameters.restore_generation();
        self.finish_numeric();
        self.end_gesture();
        if generation != self.parameters.restore_generation() {
            return;
        }
        if let Some(value) = self.parameters.get(id) {
            self.parameters.with_editing(|editing, _| editing.begin());
            self.binding.begin_edit(id);
            self.write(id, derive(value), generation);
            self.binding.end_edit(id);
            self.parameters.with_editing(EditingState::end);
        }
    }

    /// Captures the follower's starting values once, so incoming automation never drives it recursively.
    fn begin_gesture(&mut self, id: u32) {
        let generation = self.parameters.restore_generation();
        if self
            .gesture
            .as_ref()
            .is_some_and(|gesture| gesture.id == id && gesture.generation == generation)
        {
            return;
        }
        self.end_gesture();
        if self.specification(id).is_none() || !self.accepts(generation) {
            return;
        }
        let follower = self.rules.follower(id).map(|follower| Follower {
            id: follower,
            leader_start: self.plain(id),
            start: self.plain(follower),
        });
        self.binding.begin_edit(id);
        if !self.accepts(generation) {
            self.binding.end_edit(id);
            return;
        }
        if let Some(follower) = follower {
            self.binding.begin_edit(follower.id);
            if !self.accepts(generation) {
                self.binding.end_edit(follower.id);
                self.binding.end_edit(id);
                return;
            }
        }
        self.parameters.with_editing(|editing, _| editing.begin());
        self.gesture = Some(Gesture {
            generation,
            id,
            follower,
            last_change: Instant::now(),
        });
    }

    /// Writes finite normalized values and moves the follower by the same plain amount.
    /// A follower at the bottom of its range stays there, because a muted trim has no level to offset.
    fn change(&mut self, id: u32, value: f64) {
        let generation = self.parameters.restore_generation();
        let Some(spec) = self
            .specification(id)
            .filter(|_| value.is_finite() && (0.0..=1.0).contains(&value))
        else {
            return;
        };
        let value = self.rules.constrain(&self.parameters, id, value);
        self.begin_gesture(id);
        let Some(gesture) = &mut self.gesture else {
            return;
        };
        if generation != gesture.generation || generation != self.parameters.restore_generation() {
            return;
        }
        gesture.last_change = Instant::now();
        let follower = gesture.follower;
        self.write(id, value, generation);
        if let Some(follower) = follower
            && let Some(follower_spec) = self.specification(follower.id)
            && follower.start > follower_spec.range().minimum
        {
            let plain = follower.start + spec.normalized_to_plain(value) - follower.leader_start;
            self.write(follower.id, follower_spec.plain_to_normalized(plain), generation);
        }
    }

    /// Lets the adapter admit automation transport before it changes the authoritative value.
    fn write(&self, id: u32, value: f64, generation: u64) {
        if self.accepts(generation) {
            if let Some(before) = self.parameters.get(id) {
                self.parameters.with_editing(|editing, _| editing.touch(id, before));
            }
            self.binding.publish_value(&self.parameters, id, value);
        }
    }
}

impl<Parameters, Rules> Drop for SoundEditor<Parameters, Rules>
where
    Parameters: Deref<Target = ParameterStore>,
{
    /// Ends the open host gestures when the editor closes during an edit.
    fn drop(&mut self) {
        end_gestures(&self.parameters, &*self.binding, self.group.take(), self.gesture.take());
    }
}

impl ControlMessage {
    /// Reports whether the message continues an edit that began before a restore,
    /// so it must not reach the restored sound.
    #[must_use]
    pub const fn continues_edit(&self) -> bool {
        matches!(
            self,
            Self::Change(..) | Self::NumericDraft(..) | Self::NumericCommit(_) | Self::NumericBlur(_)
        )
    }

    /// Reports whether the message is a sound command, which dialogs and value entry suppress as a shortcut.
    #[must_use]
    pub const fn is_sound_shortcut(&self) -> bool {
        matches!(self, Self::Undo | Self::Redo | Self::Toggle(_) | Self::Select(..))
    }
}

/// Returns the message that keeps gestures open while a button, finger, or key is held,
/// and the one that closes them after its release or when the window loses the focus.
///
/// An editor maps every raw event with it, even when a control used the event.
/// Modifier keys only select the steps of an edit, so they hold and release nothing.
#[must_use]
pub const fn held_input_message(event: &Event) -> Option<ControlMessage> {
    match event {
        Event::Keyboard(
            keyboard::Event::KeyPressed {
                key: Key::Named(modifier),
                ..
            }
            | keyboard::Event::KeyReleased {
                key: Key::Named(modifier),
                ..
            },
        ) if is_modifier(*modifier) => None,
        Event::Keyboard(keyboard::Event::KeyPressed { .. }) => Some(ControlMessage::HoldKey),
        Event::Keyboard(keyboard::Event::KeyReleased { .. }) => Some(ControlMessage::ReleaseKey),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        | Event::Touch(touch::Event::FingerPressed { .. }) => Some(ControlMessage::Hold),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. })
        | Event::Window(window::Event::Unfocused) => Some(ControlMessage::EndGesture),
        _ => None,
    }
}

/// Returns whether a named key only modifies other input.
const fn is_modifier(key: Named) -> bool {
    matches!(
        key,
        Named::Shift | Named::Control | Named::Alt | Named::AltGraph | Named::Super | Named::Meta | Named::Hyper
    )
}

/// Ends the host gestures and the local history commands of taken gestures.
fn end_gestures(
    parameters: &ParameterStore,
    binding: &dyn EditorBinding,
    group: Option<GroupGesture>,
    gesture: Option<Gesture>,
) {
    if let Some(group) = group {
        for id in group.ids.iter().rev() {
            binding.end_edit(*id);
        }
        parameters.with_editing(EditingState::end);
    }
    if let Some(gesture) = gesture {
        if let Some(follower) = gesture.follower {
            binding.end_edit(follower.id);
        }
        binding.end_edit(gesture.id);
        parameters.with_editing(EditingState::end);
    }
}
