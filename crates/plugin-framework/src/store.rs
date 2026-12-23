//! Authoritative parameter values shared by the host adapters, the editor, and the audio thread.
//!
//! Only the exclusive audio owner publishes values to a processor.
//! State callbacks never touch mutable processing or editor state.

use std::sync::atomic::{AtomicU64, Ordering, fence};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::editing::EditingState;
use crate::schema::SoundSchema;
use crate::sound::{RecalledSound, SoundSnapshot};
use crate::values::{MAXIMUM_PARAMETERS, NormalizedValues};

/// Authoritative per-parameter atomics shared with host interfaces and the editor.
/// No mutable processor, host callback, GUI reference, or lock of the audio thread is retained here.
pub struct ParameterStore {
    /// Description of the plugin whose parameters these are.
    schema: &'static SoundSchema,
    /// Independent values prevent unrelated UI and automation edits from overwriting each other.
    values: Box<[AtomicU64]>,
    /// Successful detached recalls invalidate precomputed UI writes without changing ordinary automation semantics.
    restore_generation: AtomicU64,
    /// Odd while a restore stores its values. Audio publication rejects a read that a restore overlapped,
    /// so every block samples either the whole state before a restore or the whole restored state.
    restore_sequence: AtomicU64,
    /// Non-audio local history and comparison ownership, never read by processing or automation publication.
    editing: Mutex<EditingState>,
}

impl ParameterStore {
    /// Initializes every parameter of the schema to its fixed default.
    ///
    /// # Panics
    ///
    /// Panics when a plugin registers more than [`MAXIMUM_PARAMETERS`] parameters.
    #[must_use]
    pub fn new(schema: &'static SoundSchema) -> Self {
        assert!(
            schema.parameters.len() <= MAXIMUM_PARAMETERS,
            "the plugin registers too many parameters"
        );
        let defaults = schema.defaults();
        Self {
            schema,
            values: defaults.iter().map(|value| AtomicU64::new(value.to_bits())).collect(),
            restore_generation: AtomicU64::new(0),
            restore_sequence: AtomicU64::new(0),
            editing: Mutex::new(EditingState::new(schema, &defaults)),
        }
    }

    /// Returns the description of the plugin.
    #[must_use]
    pub const fn schema(&self) -> &'static SoundSchema {
        self.schema
    }

    /// Reads a known parameter independently, without allocation or locking.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<f64> {
        self.values
            .get(id as usize)
            .map(|slot| f64::from_bits(slot.load(Ordering::Relaxed)))
    }

    /// Rejects unknown ids and non-finite input, then accepts the declared plain-unit editing steps.
    pub fn set(&self, id: u32, value: f64) -> bool {
        let Some(slot) = self.values.get(id as usize).filter(|_| value.is_finite()) else {
            return false;
        };
        let Some(spec) = self.schema.parameter(id) else {
            return false;
        };
        slot.store(spec.snap_normalized(value).to_bits(), Ordering::Relaxed);
        true
    }

    /// Samples the independent atomics in id order without allocating.
    /// Recall is not a sample-atomic transaction.
    #[must_use]
    pub fn values(&self) -> NormalizedValues {
        self.values
            .iter()
            .map(|slot| f64::from_bits(slot.load(Ordering::Relaxed)))
            .collect()
    }

    /// Samples the current sound, without the audition controls.
    #[must_use]
    pub fn sound(&self) -> SoundSnapshot {
        self.schema.sound(&self.values())
    }

    /// Samples the atomics, or returns `None` when a restore overlapped the read.
    /// Edits of single parameters stay independent. Only restores are applied as a whole.
    /// Runs without allocation or locking.
    #[must_use]
    pub fn coherent_values(&self) -> Option<NormalizedValues> {
        let before = self.restore_sequence.load(Ordering::Acquire);
        if before & 1 != 0 {
            return None;
        }
        let values = self.values();
        fence(Ordering::Acquire);
        (self.restore_sequence.load(Ordering::Relaxed) == before).then_some(values)
    }

    /// Applies entirely validated detached values without entering processing history or UI objects,
    /// and starts both comparison slots from their sound.
    /// Detached recalls retain their validated normalized values. Only new host/editor edits apply editing steps.
    pub fn restore(&self, values: &NormalizedValues) -> bool {
        if values.len() != self.values.len() || !values.is_valid() {
            return false;
        }
        let mut editing = self.lock_editing();
        self.restore_values(values);
        editing.synchronize(self.restore_generation(), values);
        drop(editing);
        true
    }

    /// Publishes a validated sound of a saved state together with its comparison.
    /// The recall clears the local history, which is never part of a state.
    pub fn recall(&self, recalled: RecalledSound) {
        let mut editing = self.lock_editing();
        self.restore_values(&recalled.parameters);
        editing.synchronize(self.restore_generation(), &recalled.parameters);
        editing.restore_comparison(recalled.comparison);
        drop(editing);
    }

    /// Reads successful recall publication, independent of automation and without entering processing or GUI state.
    #[must_use]
    pub fn restore_generation(&self) -> u64 {
        self.restore_generation.load(Ordering::Acquire)
    }

    /// Runs a short non-audio editing operation. Host callbacks must happen after this returns.
    pub fn with_editing<T>(&self, operation: impl FnOnce(&mut EditingState, &NormalizedValues) -> T) -> T {
        let mut editing = self.lock_editing();
        let values = self.values();
        editing.synchronize(self.restore_generation(), &values);
        let result = operation(&mut editing, &values);
        drop(editing);
        result
    }

    /// Takes the editing owner. A panic of another holder leaves the editing state usable.
    fn lock_editing(&self) -> MutexGuard<'_, EditingState> {
        self.editing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Publishes validated restore values while the non-audio editing owner excludes stale local transactions.
    /// Callers hold that owner, so restores never overlap each other.
    /// The sequence is odd while the values change, which marks a concurrent audio read as torn.
    fn restore_values(&self, values: &NormalizedValues) {
        self.restore_sequence.fetch_add(1, Ordering::Relaxed);
        fence(Ordering::Release);
        for (slot, value) in self.values.iter().zip(values.iter()) {
            slot.store(value.to_bits(), Ordering::Relaxed);
        }
        self.restore_sequence.fetch_add(1, Ordering::Release);
        self.restore_generation.fetch_add(1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::ParameterStore;
    use crate::test_schema::SCHEMA;
    use crate::values::NormalizedValues;

    /// Builds a valid set of values that all equal the given one.
    fn uniform(value: f64) -> NormalizedValues {
        std::iter::repeat_n(value, SCHEMA.parameters.len()).collect()
    }

    /// A block samples either the whole state before a concurrent restore or the whole restored state.
    #[test]
    #[cfg_attr(miri, ignore = "the race needs many native iterations")]
    fn sampled_values_never_mix_two_restores() {
        let parameters = Arc::new(ParameterStore::new(&SCHEMA));
        parameters.restore_values(&uniform(0.25));
        let stop = Arc::new(AtomicBool::new(false));
        let writer = {
            let parameters = Arc::clone(&parameters);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                for iteration in 0..200_000 {
                    parameters.restore_values(&uniform(if iteration % 2 == 0 { 0.75 } else { 0.25 }));
                }
                stop.store(true, Ordering::Release);
            })
        };
        let mut torn = 0_usize;
        let mut coherent = 0_usize;
        while !stop.load(Ordering::Acquire) {
            let Some(values) = parameters.coherent_values() else {
                continue;
            };
            coherent += 1;
            let first = values[0].to_bits();
            if values.iter().any(|value| value.to_bits() != first) {
                torn += 1;
            }
        }
        writer.join().expect("writer");
        assert!(coherent > 0, "no read completed between restores");
        assert_eq!(torn, 0, "{torn} sampled control sets mixed two restores");
    }

    /// A read while a restore stores its values is rejected, and the read after it sees the restored state.
    #[test]
    fn reads_during_a_restore_are_rejected() {
        let parameters = ParameterStore::new(&SCHEMA);
        parameters.restore_sequence.fetch_add(1, Ordering::Relaxed);
        assert!(parameters.coherent_values().is_none());
        parameters.restore_sequence.fetch_add(1, Ordering::Relaxed);
        parameters.restore_values(&uniform(0.75));
        let values = parameters.coherent_values().expect("no restore in progress");
        assert!(values.has_same_bits(&uniform(0.75)));
    }

    /// Incomplete, oversized, and out-of-range values leave the store and its recall identity unchanged.
    #[test]
    fn invalid_values_are_never_restored() {
        let parameters = ParameterStore::new(&SCHEMA);
        for invalid in [
            uniform(1.5),
            uniform(f64::NAN),
            std::iter::empty().collect(),
            std::iter::repeat_n(0.5, SCHEMA.parameters.len() + 1).collect(),
        ] {
            assert!(!parameters.restore(&invalid));
        }
        assert_eq!(parameters.restore_generation(), 0);
        assert_eq!(parameters.values(), SCHEMA.defaults());
    }
}
