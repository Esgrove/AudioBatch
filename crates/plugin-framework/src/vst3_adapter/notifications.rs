//! Coalesced VST3 latency notifications, delivered only on the thread that the host uses for its interface.
//!
//! No editor and no mutable processing takes part in the delivery.
//! Changes on another thread only set an atomic flag,
//! which the next interface call delivers, or a timer on the interface thread when no such call follows.

#![expect(
    unsafe_code,
    reason = "calls the retained VST3 host handler from SDK-defined UI lifecycle callbacks"
)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, ThreadId};

use vst3::ComPtr;
use vst3::Steinberg::Vst::{IComponentHandler, IComponentHandlerTrait as _, RestartFlags_};

use super::enums::to_i32;
use crate::description::PluginDescription;
use crate::timing::{LatencyChange, Timing};

#[cfg(feature = "editor")]
#[path = "notification_timer.rs"]
mod timer;

/// One notification and one coalesced follow-up bound host-induced reconfiguration during delivery.
/// Further changes remain pending for the next interface call or timer.
const MAXIMUM_RESTARTS_PER_FLUSH: usize = 2;

/// Host handler shared by the component, its views, and the notifications, whose lock never spans a host call.
pub(super) type HandlerSlot = Arc<Mutex<Option<Arc<ComPtr<IComponentHandler>>>>>;

/// Detached latency dirtiness survives an absent handler, while exclusive delivery prevents recursive callbacks.
pub(super) struct LatencyNotifications<P: PluginDescription> {
    /// Latency of the instance.
    timing: Arc<Timing<P>>,
    /// Current host handler.
    handler: HandlerSlot,
    /// A change since the last notification was taken.
    change: LatencyChange,
    /// The outer UI callback owns delivery, including reference-count callbacks while releasing its handler.
    flushing: AtomicBool,
    /// Thread of the last call that the SDK allows only on the interface thread.
    /// The construction thread does not count, because hosts may construct components elsewhere.
    interface_thread: Mutex<Option<ThreadId>>,
    /// Delivers changes of other threads while the host makes no interface calls.
    #[cfg(feature = "editor")]
    timer: Mutex<Option<timer::NotificationTimer>>,
}

/// Releases notification admission on ordinary returns and Rust unwinding without touching host references.
struct FlushGuard<'a>(&'a AtomicBool);

impl<P: PluginDescription> LatencyNotifications<P> {
    /// Starts without unpublished latency, a known interface thread, or an active host callback.
    pub(super) fn new(timing: Arc<Timing<P>>, handler: HandlerSlot) -> Arc<Self> {
        Arc::new(Self {
            timing,
            handler,
            change: LatencyChange::default(),
            flushing: AtomicBool::new(false),
            interface_thread: Mutex::new(None),
            #[cfg(feature = "editor")]
            timer: Mutex::new(None),
        })
    }

    /// Asks for a notification without a latency change.
    #[cfg(test)]
    pub(super) fn request(&self) {
        self.change.request();
    }

    /// Whether a change waits for the interface thread.
    #[cfg(test)]
    pub(super) fn is_pending(&self) -> bool {
        self.change.is_pending()
    }

    /// Remembers a changed latency without invoking any host code.
    /// Runs on any thread, including the audio thread, without allocating, locking, or waiting.
    pub(super) fn observe(&self) {
        self.change.observe(self.timing.current().latency_samples);
    }

    /// Remembers a changed latency, and delivers it at once when this is the interface thread.
    /// The audio thread calls [`Self::observe`] instead.
    pub(super) fn publish(&self) {
        self.observe();
        if self.change.is_pending() && self.is_interface_thread() {
            // SAFETY: the host identified this thread through an SDK call that it makes only on its UI thread.
            unsafe { self.flush() };
        }
    }

    /// Learns the interface thread from a host call, and delivers changes of other threads from now on.
    ///
    /// # Safety
    /// The caller must be a host callback that the native VST3 SDK annotates as UI-thread.
    pub(super) unsafe fn enter_interface_thread(self: &Arc<Self>) {
        *self.interface_thread.lock().unwrap_or_else(PoisonError::into_inner) = Some(thread::current().id());
        #[cfg(feature = "editor")]
        self.watch();
        self.publish();
    }

    /// Discards notifications when the component disconnects from its host during termination.
    pub(super) fn disconnect(&self) {
        self.change.clear(self.timing.current().latency_samples);
        #[cfg(feature = "editor")]
        self.unwatch();
    }

    /// Whether this is the thread of the last interface call.
    fn is_interface_thread(&self) -> bool {
        *self.interface_thread.lock().unwrap_or_else(PoisonError::into_inner) == Some(thread::current().id())
    }

    /// Delivers pending latency changes outside every plugin lock and mutable DSP admission.
    /// Reentrant setup and handler replacement queue work for the outer delivery instead of recursing.
    /// A failing host result is not retried automatically, avoiding a host rejection loop.
    ///
    /// # Safety
    /// The caller must be in the host UI-thread context, as required by `IComponentHandler::restartComponent`.
    unsafe fn flush(&self) {
        if self
            .flushing
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        let _guard = FlushGuard(&self.flushing);
        for _ in 0..MAXIMUM_RESTARTS_PER_FLUSH {
            if !self.change.is_pending() {
                break;
            }
            // Arc cloning cannot call host AddRef. The handler lock ends before host code executes.
            let handler = self
                .handler
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .map(Arc::clone);
            let Some(handler) = handler else {
                break;
            };
            if !self.change.take() {
                break;
            }
            // SAFETY: the caller guarantees the SDK's UI-thread context, and the Arc retains a live COM owner.
            unsafe { handler.restartComponent(to_i32(RestartFlags_::kLatencyChanged)) };
            // Keep delivery admitted through Release, which may replace the handler or prepare another latency.
            drop(handler);
        }
    }
}

impl Drop for FlushGuard<'_> {
    /// Allows the next UI lifecycle callback to flush any remaining pending notification.
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
