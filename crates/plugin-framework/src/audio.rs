//! Safe single-attempt admission to exclusively borrowed processing history.
//!
//! The processor is never shared immutably. Atomic borrowing admits one callback without a mutex or allocation.

use atomic_refcell::AtomicRefCell;
use sync_wrapper::SyncWrapper;

/// Only an admitted mutable borrow can access the processor, including lifecycle preparation and reset.
pub struct AudioState<Processor> {
    /// `SyncWrapper` exposes only mutable access, so the processor needs `Send` but does not have to be `Sync`.
    processor: AtomicRefCell<SyncWrapper<Processor>>,
}

impl<Processor> AudioState<Processor> {
    /// Takes processor ownership before exposing the instance to host callbacks.
    pub const fn new(processor: Processor) -> Self {
        Self {
            processor: AtomicRefCell::new(SyncWrapper::new(processor)),
        }
    }

    /// Attempts one atomic exclusive borrow and rejects overlapping or reentrant host calls immediately.
    /// The guard releases admission on return or unwinding. No mutable reference can escape this closure.
    pub fn try_with<R>(&self, operation: impl FnOnce(&mut Processor) -> R) -> Option<R> {
        let mut processor = self.processor.try_borrow_mut().ok()?;
        Some(operation(processor.get_mut()))
    }
}

#[cfg(test)]
mod tests {
    use super::AudioState;

    /// A nested attempt is rejected, and the outer one keeps and then returns its ownership.
    #[test]
    fn processor_ownership_returns_after_nested_rejection() {
        let audio = AudioState::new(1);
        audio
            .try_with(|value| {
                assert!(audio.try_with(|_| ()).is_none());
                *value += 1;
            })
            .expect("first admission");
        assert_eq!(audio.try_with(|value| *value), Some(2));
    }

    /// Unwinding out of an admitted operation releases the admission.
    #[test]
    fn admission_releases_after_an_unwind() {
        let audio = AudioState::new(1);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            audio.try_with(|_| panic!("exercise admission guard unwinding"));
        }));
        assert!(result.is_err());
        assert!(audio.try_with(|_| ()).is_some());
    }
}
