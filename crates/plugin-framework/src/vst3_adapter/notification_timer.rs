//! Interface-thread timer that delivers the latency changes of other threads without an open editor.

use std::mem;
use std::ops::ControlFlow;
use std::sync::{Arc, PoisonError};
use std::thread::{self, ThreadId};
use std::time::Duration;

use super::LatencyNotifications;
use crate::deferred::Deferred;
use crate::description::PluginDescription;

/// Longest usual delay until a change on another thread reaches the host.
const NOTIFICATION_INTERVAL: Duration = Duration::from_millis(50);

/// Repeating timer that belongs to the interface thread, although any thread may release the component.
pub(super) struct NotificationTimer {
    /// Thread that created the timer and alone may touch it.
    owner: ThreadId,
    /// Present until the final release, which leaks the timer on a wrong thread.
    timer: Option<Deferred>,
}

#[expect(
    clippy::non_send_fields_in_send_ty,
    reason = "only the owner thread touches the timer, whichever thread releases it"
)]
// SAFETY: every use of the timer checks its owner thread first,
// and a release on another thread leaks the timer without touching it.
unsafe impl Send for NotificationTimer {}

impl NotificationTimer {
    /// Starts a timer on this thread that stops itself when the notifications are gone.
    /// Returns nothing where the platform allows no timer, such as off the macOS main thread.
    fn start<P: PluginDescription>(notifications: &Arc<LatencyNotifications<P>>) -> Option<Self> {
        let notifications = Arc::downgrade(notifications);
        let timer = Deferred::repeating(NOTIFICATION_INTERVAL, move || {
            notifications.upgrade().map_or(ControlFlow::Break(()), |notifications| {
                notifications.publish();
                ControlFlow::Continue(())
            })
        });
        timer.schedule().ok()?;
        Some(Self {
            owner: thread::current().id(),
            timer: Some(timer),
        })
    }
}

impl Drop for NotificationTimer {
    /// Cancels the timer on its own thread. A broken host's release on another thread leaks it instead,
    /// and its next callback stops it.
    fn drop(&mut self) {
        if self.owner != thread::current().id() {
            mem::forget(self.timer.take());
        }
    }
}

impl<P: PluginDescription> LatencyNotifications<P> {
    /// Keeps one timer running on this interface thread while a host handler is installed.
    pub(super) fn watch(self: &Arc<Self>) {
        if self.handler.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
            self.unwatch();
            return;
        }
        let running = self
            .timer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|timer| timer.owner == thread::current().id());
        if running {
            return;
        }
        let timer = NotificationTimer::start(self);
        let previous = mem::replace(&mut *self.timer.lock().unwrap_or_else(PoisonError::into_inner), timer);
        drop(previous);
    }

    /// Stops the timer.
    pub(super) fn unwatch(&self) {
        let timer = self.timer.lock().unwrap_or_else(PoisonError::into_inner).take();
        drop(timer);
    }
}
