//! The latency and tail that an instance has now, and the changes of it that a host still has to hear about.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::description::{PluginDescription, PreparedProcessing};

/// Latency and tail of an instance, derived from its last preparation and its current parameters.
///
/// Nothing stores the derived values, so a report always describes the newest preparation and parameters,
/// whatever thread changed them last.
pub struct Timing<P: PluginDescription> {
    /// Parameters that select the latency.
    parameters: Arc<P::Parameters>,
    /// Latency and tail of the last successful preparation, packed so that both change together.
    prepared: AtomicU64,
}

/// Remembers that the latency changed until an adapter tells the host.
///
/// Any thread may observe the latency, including the audio thread, because that takes only atomics.
/// Hosts accept the report itself on their main thread, where the adapter takes the change.
#[derive(Debug, Default)]
pub struct LatencyChange {
    /// Latency at the last observation.
    observed: AtomicU32,
    /// Whether an observed change waits for the main thread.
    pending: AtomicBool,
}

impl<P: PluginDescription> Timing<P> {
    /// Starts without a preparation, which has neither latency nor a tail.
    pub(crate) const fn new(parameters: Arc<P::Parameters>) -> Self {
        Self {
            parameters,
            prepared: AtomicU64::new(0),
        }
    }

    /// Returns the latency and tail with the current parameters, without allocating, locking, or waiting.
    #[must_use]
    pub fn current(&self) -> PreparedProcessing {
        let packed = self.prepared.load(Ordering::Acquire);
        P::current_processing(
            &self.parameters,
            PreparedProcessing {
                latency_samples: (packed >> u32::BITS) as u32,
                tail_samples: packed as u32,
            },
        )
    }

    /// Stores the result of a successful preparation.
    pub(crate) fn publish(&self, prepared: PreparedProcessing) {
        let packed = u64::from(prepared.latency_samples) << u32::BITS | u64::from(prepared.tail_samples);
        self.prepared.store(packed, Ordering::Release);
    }
}

impl LatencyChange {
    /// Remembers a latency that differs from the last observed one, and returns whether it does.
    pub fn observe(&self, latency_samples: u32) -> bool {
        let changed = self.observed.swap(latency_samples, Ordering::AcqRel) != latency_samples;
        if changed {
            self.request();
        }
        changed
    }

    /// Asks for a report, whether or not the latency changed.
    pub fn request(&self) {
        self.pending.store(true, Ordering::Release);
    }

    /// Whether a change waits for its report.
    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    /// Takes the waiting change, so that only one caller reports it.
    pub fn take(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }

    /// Forgets every change up to a latency that the host already knows or no longer needs.
    pub fn clear(&self, latency_samples: u32) {
        self.observed.store(latency_samples, Ordering::Release);
        self.pending.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::description::BusLayout;
    use crate::runtime::Instance;
    use crate::test_plugin::TestPlugin;
    use crate::test_schema::MODE;

    /// The report follows the preparation and the parameters without a new preparation.
    #[test]
    fn timing_follows_the_preparation_and_the_parameters() {
        let instance = Instance::<TestPlugin>::new();
        let delayed = |latency_samples| PreparedProcessing {
            latency_samples,
            tail_samples: 2 * latency_samples,
        };
        assert_eq!(instance.timing.current(), PreparedProcessing::default());
        assert_eq!(
            instance.prepare(48_000.0, BusLayout::STEREO, true, 64),
            Some(delayed(480))
        );
        assert!(instance.parameters.set(MODE, 1.0));
        assert_eq!(instance.timing.current(), PreparedProcessing::default());
        assert_eq!(
            instance.prepare(96_000.0, BusLayout::STEREO, true, 64),
            Some(PreparedProcessing::default()),
            "a preparation reports the current mode"
        );
        assert!(instance.parameters.set(MODE, 0.0));
        assert_eq!(instance.timing.current(), delayed(960));
        assert_eq!(instance.prepare(3_000_000.0, BusLayout::STEREO, true, 64), None);
        assert_eq!(
            instance.timing.current(),
            delayed(960),
            "a failed preparation changes nothing"
        );
    }

    /// Only a different latency is a change, which one caller takes, and which a known latency clears.
    #[test]
    fn changes_wait_for_one_report() {
        let change = LatencyChange::default();
        assert!(!change.observe(0));
        assert!(!change.is_pending());
        assert!(change.observe(480));
        assert!(!change.observe(480));
        assert!(change.is_pending());
        assert!(change.take());
        assert!(!change.take());
        assert!(change.observe(0));
        change.clear(480);
        assert!(!change.is_pending());
        assert!(!change.observe(480));
    }
}
