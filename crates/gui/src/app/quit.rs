//! Quitting the app, which stops the running files before gpui is told to quit.
//!
//! gpui waits only 200 ms for its quit handlers and the process ends right after them,
//! which can leave the unfinished output of a file next to its source.

use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui_kit::{App, Context, Task};

use super::{AppView, gain_writer};
use crate::menus::Quit;

/// Longest wait for the workers of an analysis or normalization run, which check for cancellation between blocks.
/// The C++ application waits as long.
const FILE_STOP_LIMIT: Duration = Duration::from_secs(30);

/// Longest wait for the workers of a plugin processing run, the same as in the C++ application.
/// A plugin does not check for cancellation, so one that hangs must not keep the app from quitting.
const PLUGIN_STOP_LIMIT: Duration = Duration::from_secs(60);

/// Time between two checks whether the workers have stopped.
const STOP_POLL_INTERVAL: Duration = Duration::from_millis(20);

impl AppView {
    /// Cancels the running files and quits once their workers have stopped, or after the time limit of the run.
    /// The event loop keeps running meanwhile, because the workers of a processing run hand their plugins back to it.
    pub(super) fn request_quit(&mut self, cx: &mut Context<Self>) {
        if self.quit_task.is_some() {
            return;
        }
        let limit = if self.is_processing() || self.process_winding_down {
            PLUGIN_STOP_LIMIT
        } else {
            FILE_STOP_LIMIT
        };
        self.cancel_run(cx);
        self.quit_task = Some(cx.spawn(async move |this, cx| {
            let started = cx.background_executor().now();
            while this.read_with(cx, |view, _| view.has_workers()).unwrap_or(false) {
                if cx.background_executor().now().duration_since(started) >= limit {
                    tracing::error!(
                        "The running files did not stop within {} s, so the app quits without waiting for them",
                        limit.as_secs()
                    );
                    break;
                }
                cx.background_executor().timer(STOP_POLL_INTERVAL).await;
            }
            cx.update(|cx| cx.quit());
        }));
        self.sync_action_menus(cx);
    }

    /// Invalidates readers and drains ordered explicit gains off the message thread before application quit.
    /// A quit that the system starts comes here without `request_quit`, so the running files are cancelled here too.
    pub(super) fn prepare_quit(&mut self, cx: &mut Context<Self>) -> Task<()> {
        self.cancel_run(cx);
        #[cfg(target_os = "macos")]
        self.invalidate_device_refresh(true);
        if let Some((stop, _)) = &self.cache_prune {
            stop.store(true, Ordering::Release);
        }
        self.flush_gain_store(cx);
        if self.normalize_target_store_task.is_some() {
            self.store_normalize_target(cx);
        }
        self.save_plugin_chain();
        self.invalidate_artwork(cx);
        self.enrichment.invalidate();
        self.gain_prediction.stopped = true;
        self.gain_prediction.cancel();
        let writer = self.gain_writer.as_mut().and_then(gain_writer::GainWriter::finish);
        cx.background_executor().spawn(async move {
            if let Some(writer) = writer {
                let _ = writer.join();
            }
        })
    }

    /// Returns true while a worker still has a file of a running, cancelled, or replaced run.
    fn has_workers(&self) -> bool {
        self.analysis_workers > 0 || self.is_normalizing() || self.is_processing() || self.has_cancelled_writers()
    }
}

/// Makes the Quit action of the menus and the main window go through the view.
/// The action quits at once when the view is gone, through the handler that the menus install.
pub(super) fn handle_quit_action(cx: &mut Context<AppView>) {
    let view = cx.weak_entity();
    App::on_action(cx, move |_: &Quit, cx| {
        if view.update(cx, AppView::request_quit).is_ok() {
            cx.stop_propagation();
        } else {
            cx.propagate();
        }
    });
}
