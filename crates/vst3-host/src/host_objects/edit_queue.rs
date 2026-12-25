//! The queue that carries parameter edits from a plugin's controller and the host to its audio processor.
//!
//! Edits arrive through `performEdit` and `set_parameter`, usually on the UI thread,
//! and a processor handle takes them at the start of its next block.
//! A lock-free ring holds them in the order they were made.
//! Nothing takes edits out while no processing runs, such as while playback is stopped,
//! so an edit that finds the ring full goes into an overflow that keeps only the newest value of each parameter.
//! A full ring therefore never costs a parameter its last value, however many edits arrive,
//! and the overflow never grows past one edit for each parameter.
//!
//! No call locks.
//! The overflow lives in a slot that one thread at a time takes it out of.
//! Producers and the UI thread wait their turn for it,
//! and the processing thread tries once and comes back with its next block.
//! Taking edits out never allocates.
//! The overflow reserves room for as many parameters as the ring holds edits,
//! so putting an edit into it allocates only when more parameters than that wait there.

use std::collections::VecDeque;
use std::mem;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::thread;

use crossbeam_queue::ArrayQueue;

/// How many parameter edits wait in the order they were made for the next `process` call.
/// Edits beyond that keep only the newest value of each parameter until there is room again.
pub const EDIT_QUEUE_CAPACITY: usize = 1024;

/// One parameter change made in a plugin's controller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParameterEdit {
    /// Parameter id.
    pub id: u32,
    /// New normalized value between 0 and 1.
    pub value: f64,
}

/// Parameter edits waiting for the audio processor.
///
/// Any thread may `push`, and one thread at a time takes edits out,
/// which the processing mark of the instance ensures for `pop` and `drain`.
/// The edits of one parameter leave in the order one thread made them, and the last one is never lost.
/// Edits of one parameter made on two threads at once have no order to keep.
pub struct EditQueue {
    /// The edits in the order they were made, up to the capacity.
    ring: ArrayQueue<ParameterEdit>,
    /// The single slot of the overflow, which is empty while a thread works on the overflow.
    /// The overflow holds the newest value of each parameter that found the ring full,
    /// ordered by when that value was set, and every edit in it is newer than the edits of its parameter in the ring.
    overflow: ArrayQueue<VecDeque<ParameterEdit>>,
    /// Number of edits in the overflow.
    /// While it is not zero every new edit goes through the overflow, so none overtakes an older one waiting there.
    overflowed: AtomicUsize,
    /// Number of edits pushed so far.
    revision: AtomicU64,
}

/// Exclusive use of the overflow, which goes back into its slot when this is dropped.
struct OverflowAccess<'a> {
    /// The queue the overflow belongs to.
    queue: &'a EditQueue,
    /// The overflow, taken out of its slot.
    edits: VecDeque<ParameterEdit>,
}

impl EditQueue {
    /// Creates an empty queue whose ring holds `capacity` edits, at least one,
    /// and whose overflow has room for the same number of parameters before it allocates.
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        let overflow = ArrayQueue::new(1);
        // The fresh slot is empty, so it takes the overflow.
        let _ = overflow.push(VecDeque::with_capacity(capacity));
        Self {
            ring: ArrayQueue::new(capacity),
            overflow,
            overflowed: AtomicUsize::new(0),
            revision: AtomicU64::new(0),
        }
    }

    /// Adds an edit behind every earlier one.
    ///
    /// Lock-free and free of allocation while the ring has room.
    /// With a full ring the edit replaces the waiting value of its parameter in the overflow,
    /// which briefly waits for another thread that works on the overflow,
    /// and allocates only when more parameters wait there than the ring holds edits.
    /// VST3 makes edits on the UI thread, so that happens there for a plugin that follows the rules.
    pub fn push(&self, edit: ParameterEdit) {
        self.revision.fetch_add(1, Ordering::AcqRel);
        if self.overflowed.load(Ordering::Acquire) == 0 && self.ring.push(edit).is_ok() {
            return;
        }
        let mut overflow = self.wait_for_overflow();
        overflow.replace(edit);
        overflow.spill();
    }

    /// Takes the oldest edit, for the processing thread.
    ///
    /// Never locks, waits, or allocates.
    /// It returns `None` although edits wait in the overflow while a producer works on it,
    /// and the next block takes them then.
    pub fn pop(&self) -> Option<ParameterEdit> {
        if let Some(edit) = self.ring.pop() {
            return Some(edit);
        }
        if self.overflowed.load(Ordering::Acquire) == 0 {
            return None;
        }
        let mut overflow = self.try_overflow()?;
        // No edit moves from the overflow to the ring while this call holds the overflow,
        // so one that moved since the ring looked empty comes first.
        self.ring.pop().or_else(|| overflow.edits.pop_front())
    }

    /// Takes every edit that waits when the call starts, oldest first, for a thread outside audio processing.
    ///
    /// It waits for a producer that works on the overflow, and allocates the returned list.
    /// Edits made during the call stay queued behind the returned ones.
    pub fn drain(&self) -> Vec<ParameterEdit> {
        let mut overflow = self.wait_for_overflow();
        let waiting = self.ring.len();
        let mut edits = Vec::with_capacity(waiting + overflow.edits.len());
        edits.extend((0..waiting).map_while(|_| self.ring.pop()));
        edits.extend(overflow.edits.drain(..));
        edits
    }

    /// Returns the number of waiting edits, which is a snapshot while other threads use the queue.
    pub fn len(&self) -> usize {
        self.overflowed.load(Ordering::Acquire) + self.ring.len()
    }

    /// Returns true when no edit waits.
    /// The overflow is read first, because edits only move from it to the ring,
    /// so an edit that moves between the two reads is still seen.
    pub fn is_empty(&self) -> bool {
        self.overflowed.load(Ordering::Acquire) == 0 && self.ring.is_empty()
    }

    /// Returns the number of edits pushed so far, which tells whether any arrived since an earlier look.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Takes the overflow out of its slot, waiting while another thread has it.
    /// A thread holds it only for a few queue operations, never across a call into a plugin.
    fn wait_for_overflow(&self) -> OverflowAccess<'_> {
        loop {
            if let Some(access) = self.try_overflow() {
                return access;
            }
            thread::yield_now();
        }
    }

    /// Takes the overflow out of its slot, or returns `None` while another thread has it.
    fn try_overflow(&self) -> Option<OverflowAccess<'_>> {
        self.overflow.pop().map(|edits| OverflowAccess { queue: self, edits })
    }
}

impl OverflowAccess<'_> {
    /// Puts an edit at the end of the overflow, in place of the waiting value of its parameter.
    fn replace(&mut self, edit: ParameterEdit) {
        if let Some(index) = self.edits.iter().position(|waiting| waiting.id == edit.id) {
            self.edits.remove(index);
        }
        self.edits.push_back(edit);
    }

    /// Moves the oldest edits of the overflow into the ring while it has room.
    fn spill(&mut self) {
        while let Some(edit) = self.edits.front() {
            if self.queue.ring.push(*edit).is_err() {
                break;
            }
            self.edits.pop_front();
        }
    }
}

impl Drop for OverflowAccess<'_> {
    /// Publishes the size of the overflow and puts it back with its reserved room, neither of which allocates.
    fn drop(&mut self) {
        self.queue.overflowed.store(self.edits.len(), Ordering::Release);
        // The slot is empty while this access exists, so it takes the overflow back.
        let _ = self.queue.overflow.push(mem::take(&mut self.edits));
    }
}

#[cfg(test)]
mod test_edit_queue {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use proptest::collection::vec;
    use proptest::prelude::*;

    use super::*;

    /// One step of a generated queue history.
    #[derive(Debug, Clone)]
    enum Step {
        /// A producer edits the parameter with this id.
        Push(u32),
        /// The processor takes up to this many edits, as one block does.
        Pop(usize),
        /// The UI thread takes everything that waits, as a state capture does.
        Drain,
    }

    /// The last value of each parameter, as `f64` bits, so the comparison is exact.
    type LastValues = BTreeMap<u32, u64>;

    /// Returns an edit of a parameter.
    const fn edit(id: u32, value: f64) -> ParameterEdit {
        ParameterEdit { id, value }
    }

    /// Returns the property test configuration, which keeps failures as named unit tests
    /// instead of persisted seed files, and honors `PROPTEST_CASES`.
    fn config() -> ProptestConfig {
        ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        }
    }

    /// Generates queue histories over a few parameters, so the same parameter repeats and overflows often.
    fn steps() -> impl Strategy<Value = Vec<Step>> {
        vec(
            prop_oneof![
                6 => (0_u32..6).prop_map(Step::Push),
                2 => (0_usize..4).prop_map(Step::Pop),
                1 => Just(Step::Drain),
            ],
            0..300,
        )
    }

    /// Records a delivered edit, and fails when it is not newer than the last delivered value of its parameter.
    fn deliver(delivered: &mut LastValues, edit: ParameterEdit) -> Result<(), TestCaseError> {
        let previous = delivered.insert(edit.id, edit.value.to_bits());
        prop_assert!(
            previous.is_none_or(|previous| f64::from_bits(previous) < edit.value),
            "parameter {} got {} after {previous:?}",
            edit.id,
            edit.value
        );
        Ok(())
    }

    #[test]
    fn edits_leave_in_the_order_they_were_made() {
        let queue = EditQueue::new(4);
        assert!(queue.is_empty());
        for (id, value) in [(3, 0.25), (5, 0.5), (3, 0.75)] {
            queue.push(edit(id, value));
        }
        assert_eq!(queue.len(), 3);
        assert_eq!(queue.revision(), 3);
        assert_eq!(queue.pop(), Some(edit(3, 0.25)));
        assert_eq!(queue.drain(), [edit(5, 0.5), edit(3, 0.75)]);
        assert!(queue.is_empty());
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn a_full_queue_keeps_the_last_value_of_every_parameter() {
        let queue = EditQueue::new(2);
        for (id, value) in [(1, 0.1), (2, 0.2), (3, 0.3), (3, 0.4), (2, 0.5), (3, 0.6)] {
            queue.push(edit(id, value));
        }
        assert_eq!(queue.drain(), [edit(1, 0.1), edit(2, 0.2), edit(2, 0.5), edit(3, 0.6)]);
        assert!(queue.is_empty());
    }

    #[test]
    fn overflowing_edits_of_one_parameter_wait_in_one_place() {
        let queue = EditQueue::new(2);
        queue.push(edit(1, 0.5));
        for step in 0..2000_u32 {
            queue.push(edit(7, f64::from(step)));
        }
        assert_eq!(queue.len(), 3);
        assert_eq!(queue.pop(), Some(edit(1, 0.5)));
        assert_eq!(queue.pop(), Some(edit(7, 0.0)));
        assert_eq!(queue.pop(), Some(edit(7, 1999.0)));
        assert_eq!(queue.pop(), None);
        assert!(queue.is_empty());
    }

    #[test]
    fn an_edit_after_an_overflow_stays_behind_the_waiting_values() {
        let queue = EditQueue::new(2);
        for (id, value) in [(1, 0.1), (2, 0.2), (3, 0.3)] {
            queue.push(edit(id, value));
        }
        assert_eq!(queue.pop(), Some(edit(1, 0.1)));
        // The ring has room again, and the newer edits still may not pass the value that waits in the overflow.
        queue.push(edit(4, 0.4));
        queue.push(edit(3, 0.5));
        assert_eq!(queue.pop(), Some(edit(2, 0.2)));
        assert_eq!(queue.pop(), Some(edit(3, 0.3)));
        assert_eq!(queue.pop(), Some(edit(4, 0.4)));
        assert_eq!(queue.pop(), Some(edit(3, 0.5)));
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn the_processor_takes_overflowed_edits_without_help() {
        let queue = EditQueue::new(1);
        for (id, value) in [(1, 0.1), (2, 0.2), (3, 0.3)] {
            queue.push(edit(id, value));
        }
        let taken: Vec<_> = std::iter::from_fn(|| queue.pop()).collect();
        assert_eq!(taken, [edit(1, 0.1), edit(2, 0.2), edit(3, 0.3)]);
        assert!(queue.is_empty());
    }

    #[test]
    fn a_processor_draining_during_edits_receives_every_last_value_in_order() {
        const PARAMETERS: u32 = 5;
        let rounds: u32 = if cfg!(miri) { 40 } else { 4000 };
        let queue = Arc::new(EditQueue::new(4));
        let finished = Arc::new(AtomicBool::new(false));
        let producer = {
            let queue = Arc::clone(&queue);
            let finished = Arc::clone(&finished);
            thread::spawn(move || {
                for round in 1..=rounds {
                    for id in 0..PARAMETERS {
                        queue.push(edit(id, f64::from(round)));
                    }
                }
                finished.store(true, Ordering::Release);
            })
        };
        let mut latest = BTreeMap::new();
        loop {
            // Read before the attempt, so an edit made between the two is not taken for the end.
            let done = finished.load(Ordering::Acquire);
            match queue.pop() {
                Some(edit) => {
                    let previous = latest.insert(edit.id, edit.value);
                    assert!(
                        previous.is_none_or(|previous| previous < edit.value),
                        "parameter {} got {} after {previous:?}",
                        edit.id,
                        edit.value
                    );
                }
                None if done && queue.is_empty() => break,
                None => thread::yield_now(),
            }
        }
        producer.join().expect("producer thread");
        assert!(latest.keys().copied().eq(0..PARAMETERS), "{latest:?}");
        assert!(
            latest
                .values()
                .all(|value| (value - f64::from(rounds)).abs() < f64::EPSILON),
            "{latest:?}"
        );
    }

    proptest! {
        #![proptest_config(config())]

        #[test]
        #[cfg_attr(miri, ignore = "property cases multiply the run time under Miri")]
        fn the_last_value_of_every_parameter_survives_any_sequence(capacity in 1_usize..6, steps in steps()) {
            let queue = EditQueue::new(capacity);
            let mut pushed = LastValues::new();
            let mut delivered = LastValues::new();
            let mut serial = 0_u32;
            for step in steps {
                match step {
                    Step::Push(id) => {
                        serial += 1;
                        let value = f64::from(serial);
                        queue.push(edit(id, value));
                        pushed.insert(id, value.to_bits());
                    }
                    Step::Pop(count) => {
                        for edit in (0..count).map_while(|_| queue.pop()) {
                            deliver(&mut delivered, edit)?;
                        }
                    }
                    Step::Drain => {
                        for edit in queue.drain() {
                            deliver(&mut delivered, edit)?;
                        }
                    }
                }
                // The ring holds its capacity, and the overflow one edit for each parameter.
                prop_assert!(queue.len() <= capacity + pushed.len());
            }
            for edit in queue.drain() {
                deliver(&mut delivered, edit)?;
            }
            prop_assert!(queue.is_empty());
            prop_assert_eq!(delivered, pushed);
        }
    }
}
