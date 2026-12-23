//! Editor-side automation seam and the ownership of an editor's non-audio worker.

use std::sync::atomic::Ordering;

use crate::geometry::LogicalSize;
use crate::host_menu::{HostMenuAction, HostMenuItem};
use crate::store::ParameterStore;

/// Independent non-audio worker retirement retained by the native editor binding, not the widget cache.
#[derive(Clone, Default)]
pub struct EditorShutdown(std::sync::Arc<EditorWorker>);

/// UI-only automation seam. Implementations release any host-handler lock before invoking host code.
pub trait EditorBinding {
    /// Reports whether this UI lifetime still accepts edits after potentially reentrant host callbacks.
    fn is_open(&self) -> bool {
        true
    }
    /// Starts a host gesture for a validated stable id.
    fn begin_edit(&self, id: u32);
    /// Writes one finite normalized value and reports the edit to the host.
    fn set_value(&self, id: u32, normalized: f64);
    /// Admits transport before authoritative publication.
    /// Queue-backed adapters may reject overload without changing sound.
    fn publish_value(&self, parameters: &ParameterStore, id: u32, normalized: f64) -> bool {
        let Some(accepted) = parameters
            .schema()
            .parameter(id)
            .filter(|_| normalized.is_finite())
            .map(|spec| spec.snap_normalized(normalized))
        else {
            return false;
        };
        if !parameters.set(id, accepted) {
            return false;
        }
        self.set_value(id, accepted);
        true
    }
    /// Ends the matching gesture, including interrupted editor teardown.
    fn end_edit(&self, id: u32);
    /// Marks a changed persisted non-sound preference on the UI thread, without a sound gesture.
    fn mark_dirty(&self) {}
    /// Registers independent non-audio worker ownership for synchronous native removal.
    fn register_shutdown(&self, _shutdown: EditorShutdown) {}
    /// Balances remaining gestures synchronously when the native editor is removed.
    fn close(&self) {}
    /// Negotiates an editor-originated logical size through the retained host frame.
    fn request_resize(&self, _width: u32, _height: u32) -> bool {
        false
    }
    /// Negotiates an editor-originated logical size that may have fractions.
    ///
    /// Native windows have whole sizes, so at a display scale such as 150 percent the content size often has not.
    /// Asking for the exact one brings back the same window, where a rounded one could miss it by a pixel.
    fn request_exact_resize(&self, size: LogicalSize) -> bool {
        self.request_resize(size.width.round() as u32, size.height.round() as u32)
    }
    /// Lists the host's own context menu items for a parameter, such as automation and controller commands,
    /// for the editor to draw in its menu.
    ///
    /// Returns `None` when they are not available, because the format or the host has none.
    /// VST3 hosts list them through `IComponentHandler3` and CLAP hosts through the context menu extension.
    /// Both return the items as data, so an editor never needs the popup of the host.
    /// Audio Unit version 2 has no such interface.
    /// Listing another menu ends the previous one.
    fn host_menu(&self, _id: u32) -> Option<Vec<HostMenuItem>> {
        None
    }
    /// Invokes a command of the menu from [`host_menu`](Self::host_menu), which ends that menu.
    /// Returns whether the host performed the command.
    /// The host may edit parameters, restore a state, or close the editor before this returns.
    fn invoke_host_menu(&self, _action: HostMenuAction) -> bool {
        false
    }
    /// Releases the listed menu after the editor closed its own without choosing a command of the host.
    fn dismiss_host_menu(&self) {}
}

/// Admission and join ownership outlive a borrowed editor program and cannot reopen after native removal.
#[derive(Default)]
struct EditorWorker {
    /// Permanent retirement is independent of the lifetime of any particular worker operation.
    closed: std::sync::atomic::AtomicBool,
    /// Admission and installation share the same lock as retirement, preventing an unowned late spawn.
    worker: std::sync::Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl EditorShutdown {
    /// Rejects work after native removal, including callbacks that still retain the editor program.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.0.closed.load(Ordering::Acquire)
    }

    /// Starts and retains a worker atomically with admission, without invoking UI or host callbacks.
    /// Returns false when retirement closed admission or an operation is still retained.
    ///
    /// # Errors
    ///
    /// Returns the error of a thread that could not start, which retains no detached worker.
    pub fn spawn(&self, operation: impl FnOnce() + Send + 'static) -> std::io::Result<bool> {
        let mut worker = self.0.worker.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.is_closed() || worker.is_some() {
            return Ok(false);
        }
        *worker = Some(
            std::thread::Builder::new()
                .name("plugin-presets".into())
                .spawn(operation)?,
        );
        drop(worker);
        Ok(true)
    }

    /// Joins one completed operation without closing admission for the next explicit command.
    pub fn finish(&self) {
        let worker = self
            .0
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }

    /// Permanently closes admission before joining outside the mutex. Repeated retirement is harmless.
    pub fn shutdown(&self) {
        let worker = {
            let mut worker = self.0.worker.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            self.0.closed.store(true, Ordering::Release);
            worker.take()
        };
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}
