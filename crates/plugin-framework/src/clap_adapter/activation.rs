//! Activation state and the latency that a CLAP host knows, with restart requests when it no longer applies.
//!
//! The latency of a CLAP plugin may change only while it is activated,
//! so a changed parameter asks the host to restart the plugin instead of reporting a new value.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use clack_plugin::prelude::*;

use crate::description::PluginDescription;
use crate::timing::{LatencyChange, Timing};

/// Activation of one instance, shared with the editor binding.
pub(super) struct Activation<P: PluginDescription> {
    /// Latency of the instance with its current parameters.
    timing: Arc<Timing<P>>,
    /// Whether the host has activated the plugin.
    active: AtomicBool,
    /// Latency that the host learned at the last activation.
    announced: AtomicU32,
    /// A change that still needs a restart.
    change: LatencyChange,
}

impl<P: PluginDescription> Activation<P> {
    /// Starts inactive.
    pub(super) fn new(timing: Arc<Timing<P>>) -> Self {
        Self {
            timing,
            active: AtomicBool::new(false),
            announced: AtomicU32::new(0),
            change: LatencyChange::default(),
        }
    }

    /// Announces the latency of a new activation, which answers every earlier change.
    pub(super) fn begin(&self, latency_samples: u32) {
        self.announced.store(latency_samples, Ordering::Release);
        self.change.clear(latency_samples);
        self.active.store(true, Ordering::Release);
    }

    /// Ends the activation. The next one announces its own latency.
    pub(super) fn end(&self) {
        self.active.store(false, Ordering::Release);
    }

    /// Whether the plugin is active, which rejects configuration changes.
    pub(super) fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    /// Returns the announced latency while active, and the current one otherwise.
    pub(super) fn latency_samples(&self) -> u32 {
        if self.is_active() {
            self.announced.load(Ordering::Acquire)
        } else {
            self.timing.current().latency_samples
        }
    }

    /// Returns the current tail.
    pub(super) fn tail_samples(&self) -> u32 {
        self.timing.current().tail_samples
    }

    /// Remembers a changed latency from any thread and asks the host for its next main-thread call.
    /// Neither allocates, locks, nor waits, as the host promises the same for the request.
    pub(super) fn observe(&self, host: HostSharedHandle<'_>) {
        if self.change.observe(self.timing.current().latency_samples) {
            host.request_callback();
        }
    }

    /// Requests a restart on the main thread when an active host knows another latency.
    pub(super) fn publish(&self, host: HostSharedHandle<'_>) {
        let latency_samples = self.timing.current().latency_samples;
        self.change.observe(latency_samples);
        if self.change.take() && self.is_active() && self.announced.load(Ordering::Acquire) != latency_samples {
            host.request_restart();
        }
    }
}
