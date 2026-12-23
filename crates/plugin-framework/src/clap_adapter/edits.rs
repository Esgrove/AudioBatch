//! Bounded transport of editor edits from the UI thread to the host's event output.

use std::sync::atomic::{AtomicU64, Ordering};

use clack_plugin::events::event_types::{ParamGestureBeginEvent, ParamGestureEndEvent, ParamValueEvent};
use clack_plugin::prelude::*;
use crossbeam_queue::ArrayQueue;

use crate::store::ParameterStore;
use crate::values::MAXIMUM_PARAMETERS;

/// Fixed event storage leaves one end event for every simultaneously open parameter gesture.
pub(super) const EDIT_CAPACITY: usize = 1024;
/// Maximum event drain per callback, including one retry from the previous host rejection.
const MAXIMUM_OUTPUT_EVENTS: usize = EDIT_CAPACITY + 1;

/// Independent bounded queues keep a rejected front event ahead of later gesture events.
/// When the queue is full, each parameter's newest value waits in a fixed slot instead,
/// so a burst of edits never drops the value the parameter ends at.
pub(super) struct EditQueue {
    /// Queue length at which new values fold into per-parameter slots instead of the queue.
    /// The slots above it let every open gesture report its folded value and its end.
    pub(super) admission_limit: usize,
    /// UI produces, CLAP's mutually exclusive process/flush consumer removes.
    pub(super) queue: ArrayQueue<Edit>,
    /// A host-rejected event is retried before consuming any later event.
    pub(super) retry: ArrayQueue<Edit>,
    /// Newest folded plain value per parameter, as `f64` bits.
    folded_values: [AtomicU64; MAXIMUM_PARAMETERS],
    /// Restore generation at which each folded value was set.
    folded_generations: [AtomicU64; MAXIMUM_PARAMETERS],
    /// One bit per parameter whose folded value has not been reported.
    folded: AtomicU64,
}

/// Copyable host notification, whose lifetime never owns editor or processing resources.
#[derive(Clone, Copy)]
pub(super) enum Edit {
    Begin(u32),
    Value(u32, f64, u64),
    End(u32),
}

impl EditQueue {
    /// Allocates all transport capacity before audio activation.
    pub(super) fn new(parameter_count: usize) -> Self {
        Self {
            admission_limit: EDIT_CAPACITY.saturating_sub(2 * parameter_count),
            queue: ArrayQueue::new(EDIT_CAPACITY),
            retry: ArrayQueue::new(1),
            folded_values: std::array::from_fn(|_| AtomicU64::new(0)),
            folded_generations: std::array::from_fn(|_| AtomicU64::new(0)),
            folded: AtomicU64::new(0),
        }
    }

    /// Drains only a bounded prefix and retains the first rejected event without reordering.
    pub(super) fn flush(&self, output: &mut OutputEvents, parameters: &ParameterStore) {
        for _ in 0..MAXIMUM_OUTPUT_EVENTS {
            let Some(edit) = self.retry.pop().or_else(|| self.queue.pop()) else {
                break;
            };
            let result = match edit {
                Edit::Begin(id) => output.try_push(ParamGestureBeginEvent::new(0, ClapId::new(id))),
                Edit::Value(id, value, generation) => {
                    if generation != parameters.restore_generation() {
                        continue;
                    }
                    output.try_push(ParamValueEvent::new(0, ClapId::new(id), Pckn::match_all(), value))
                }
                Edit::End(id) => output.try_push(ParamGestureEndEvent::new(0, ClapId::new(id))),
            };
            if result.is_err() {
                // CLAP serializes all process/flush consumers, so this slot is empty after its pop.
                let _ = self.retry.push(edit);
                return;
            }
        }
        // Folded values are newer than every queued event, so they follow only a fully drained queue.
        if !self.queue.is_empty() || !self.retry.is_empty() {
            return;
        }
        for id in 0..MAXIMUM_PARAMETERS as u32 {
            let Some(Edit::Value(id, value, generation)) = self.take_folded(id) else {
                continue;
            };
            if generation != parameters.restore_generation() {
                continue;
            }
            let event = ParamValueEvent::new(0, ClapId::new(id), Pckn::match_all(), value);
            if output.try_push(event).is_err() {
                self.fold(id, value, generation);
                return;
            }
        }
    }

    /// Keeps the newest value of one parameter while the queue is full. Runs on the UI thread.
    pub(super) fn fold(&self, id: u32, value: f64, generation: u64) {
        let (Some(slot), Some(slot_generation)) = (
            self.folded_values.get(id as usize),
            self.folded_generations.get(id as usize),
        ) else {
            return;
        };
        slot.store(value.to_bits(), Ordering::Relaxed);
        slot_generation.store(generation, Ordering::Relaxed);
        self.folded.fetch_or(1_u64 << id, Ordering::Release);
    }

    /// Removes one parameter's unreported folded value and its restore generation.
    pub(super) fn take_folded(&self, id: u32) -> Option<Edit> {
        let bit = 1_u64.checked_shl(id)?;
        if self.folded.fetch_and(!bit, Ordering::AcqRel) & bit == 0 {
            return None;
        }
        let value = f64::from_bits(self.folded_values.get(id as usize)?.load(Ordering::Relaxed));
        let generation = self.folded_generations.get(id as usize)?.load(Ordering::Relaxed);
        Some(Edit::Value(id, value, generation))
    }
}

#[cfg(test)]
mod tests {
    use clack_plugin::events::io::EventBuffer;

    use super::*;
    use crate::test_schema::SCHEMA;

    /// Number of parameters of the test plugin.
    const PARAMETER_COUNT: usize = SCHEMA.parameters.len();

    /// A detached recall cancels queued value writes while retaining balanced host gesture edges.
    #[test]
    fn state_restore_discards_queued_values_without_losing_gesture_ends() {
        let parameters = ParameterStore::new(&SCHEMA);
        let edits = EditQueue::new(PARAMETER_COUNT);
        assert!(edits.queue.push(Edit::Begin(0)).is_ok());
        assert!(
            edits
                .queue
                .push(Edit::Value(0, 6.0, parameters.restore_generation()))
                .is_ok()
        );
        assert!(edits.queue.push(Edit::End(0)).is_ok());
        assert!(parameters.restore(&SCHEMA.defaults()));
        let mut output = EventBuffer::new();
        edits.flush(&mut OutputEvents::from_buffer(&mut output), &parameters);
        let input = InputEvents::from_buffer(&output);
        assert_eq!(input.len(), 2);
        assert!(
            input
                .get(0)
                .expect("queued event")
                .as_event::<ParamGestureBeginEvent>()
                .is_some()
        );
        assert!(
            input
                .get(1)
                .expect("queued event")
                .as_event::<ParamGestureEndEvent>()
                .is_some()
        );
    }

    /// Host backpressure cannot reorder values ahead of gesture begin or lose a matching end.
    #[test]
    fn host_backpressure_preserves_order_and_balanced_gestures() {
        struct Reject;
        impl clack_plugin::events::io::OutputEventBuffer for Reject {
            fn try_push(&mut self, _event: &UnknownEvent) -> Result<(), clack_plugin::events::io::TryPushError> {
                Err(clack_plugin::events::io::TryPushError::new())
            }
        }
        let parameters = ParameterStore::new(&SCHEMA);
        let edits = EditQueue::new(PARAMETER_COUNT);
        assert!(edits.queue.push(Edit::Begin(0)).is_ok());
        assert!(
            edits
                .queue
                .push(Edit::Value(0, 6.0, parameters.restore_generation()))
                .is_ok()
        );
        assert!(edits.queue.push(Edit::End(0)).is_ok());
        edits.flush(&mut OutputEvents::from_buffer(&mut Reject), &parameters);
        assert_eq!(edits.retry.len(), 1);
        assert_eq!(edits.queue.len(), 2);
        let mut output = EventBuffer::new();
        edits.flush(&mut OutputEvents::from_buffer(&mut output), &parameters);
        let input = InputEvents::from_buffer(&output);
        assert_eq!(input.len(), 3);
        assert!(
            input
                .get(0)
                .expect("queued event")
                .as_event::<ParamGestureBeginEvent>()
                .is_some()
        );
        assert_eq!(
            input
                .get(1)
                .expect("queued event")
                .as_event::<ParamValueEvent>()
                .expect("queued event")
                .value(),
            6.0
        );
        assert!(
            input
                .get(2)
                .expect("queued event")
                .as_event::<ParamGestureEndEvent>()
                .is_some()
        );
    }
}
