//! Normalizing files from the main view, and the result handling it shares with plugin processing.
//!
//! A run normalizes the selected file, or every analyzed file after a confirmation,
//! on the normalization coordinator, which shares the analysis cache.
//! Analysis, normalization, and plugin processing never run at the same time,
//! and changes to the list wait for a run to finish.
//! Each result replaces the row of its source: a converted source makes way for its `.aif` output,
//! and a failure keeps the row with the reason in its Status column.
//! The end of a run shows its summary in the status bar and lists any failures in a dialog.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use audiobatch_core::operation::{OperationOutcome, OperationResult};
use audiobatch_core::{AnalysisRecord, NormalizeEvent};
use crossbeam_channel::Receiver;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{Context, Entity, PromptLevel, SharedString, Task, Window};

use super::analysis::ANALYSIS_POLL_INTERVAL;
use super::{AppView, drain_events};
use crate::normalization::{
    ALREADY_NORMALIZING, BLOCKED_BY_ANALYSIS, BLOCKED_BY_PROCESSING, NORMALIZATION_IN_PROGRESS, describe_target,
    normalization_options, set_target, target_range,
};
use crate::operation_run::{OperationKind, OperationRun, discard_run, finish_drain};
use crate::results::RowMessage;
use crate::settings::NormalizeMode;

/// Status text when the list is changed or a run is started while a cancelled run finishes its last files.
pub(super) const CANCELLED_RUN_FINISHING: &str = "The cancelled run is finishing its last files";

/// Status text when the list is changed while files are being processed with plugins.
const PROCESSING_IN_PROGRESS: &str = "Plugin processing in progress";

/// Quiet interval before target edits are saved without waiting for pointer release.
const TARGET_STORE_DELAY: Duration = Duration::from_millis(500);

impl AppView {
    /// Returns true while a normalization run is in progress.
    pub(super) fn is_normalizing(&self) -> bool {
        self.normalize_task.is_some() && self.normalize_run.as_ref().is_some_and(|run| !run.completed)
    }

    /// Returns true when the selected files can be normalized now.
    /// Normalization is all-or-nothing across a multi-selection.
    pub(super) fn can_normalize_selected(&self, cx: &Context<Self>) -> bool {
        self.can_start_normalization() && self.table.read(cx).delegate().selection_is_normalizable()
    }

    /// Returns true when a normalization could start now, whatever is selected.
    pub(super) fn can_start_normalization(&self) -> bool {
        !self.is_demo() && self.normalize_coordinator.is_some() && self.normalization_blocked_reason().is_none()
    }

    /// Shows that the list cannot change while files are being normalized or processed with plugins.
    /// Returns true when the change has to wait.
    pub(super) fn blocked_by_file_operation(&mut self, cx: &mut Context<Self>) -> bool {
        let reason = if self.is_normalizing() {
            NORMALIZATION_IN_PROGRESS
        } else if self.is_processing() {
            PROCESSING_IN_PROGRESS
        } else if self.is_winding_down() {
            CANCELLED_RUN_FINISHING
        } else {
            return false;
        };
        self.status = SharedString::from(reason);
        self.status_sticky = true;
        cx.notify();
        true
    }

    /// Normalizes the selected files to the target when every selected file is ready.
    pub(super) fn normalize_selected(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(records) = self.selected_normalizable_records(cx) else {
            self.status = SharedString::from("Select an analyzed file to normalize");
            self.status_sticky = true;
            cx.notify();
            return;
        };
        if records.iter().any(|record| !record.path.is_file()) {
            self.status = SharedString::from("A selected file no longer exists");
            self.status_sticky = true;
            cx.notify();
            return;
        }
        self.start_normalization(records, window, cx);
    }

    /// Asks for confirmation, then normalizes every analyzed file in the list to the target.
    pub(super) fn normalize_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.report_blocked_normalization(cx) {
            return;
        }
        let records: Vec<AnalysisRecord> = {
            let delegate = self.table.read(cx).delegate();
            (0..delegate.len())
                .filter_map(|index| delegate.row(index).and_then(|row| row.ready_record()).cloned())
                .filter(|record| record.path.is_file())
                .collect()
        };
        if records.is_empty() {
            self.status = SharedString::from("No analyzed files to normalize");
            cx.notify();
            return;
        }
        let files = if records.len() == 1 { "file" } else { "files" };
        let detail = format!(
            "Normalize {} {files} to {}?\n\nEach file is written as AIFF next to its source, \
             and converted sources are moved to the system trash.",
            records.len(),
            describe_target(&self.settings)
        );
        let confirmed_paths: HashSet<PathBuf> = records.iter().map(|record| record.path.clone()).collect();
        let answer = window.prompt(
            PromptLevel::Warning,
            "Normalize All Files",
            Some(&detail),
            &["Normalize", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |view, window, cx| {
                    let current: Vec<AnalysisRecord> = {
                        let delegate = view.table.read(cx).delegate();
                        (0..delegate.len())
                            .filter_map(|index| delegate.row(index).and_then(|row| row.ready_record()).cloned())
                            .filter(|record| confirmed_paths.contains(&record.path) && record.path.is_file())
                            .collect()
                    };
                    view.start_normalization(current, window, cx);
                });
            }
        })
        .detach();
    }

    /// Switches the normalization mode and saves it.
    pub(super) fn set_normalize_mode(&mut self, mode: NormalizeMode, cx: &mut Context<Self>) {
        if self.settings.normalize_mode != mode {
            self.settings.normalize_mode = mode;
            self.store_normalize_target(cx);
        }
        cx.notify();
    }

    /// Returns the target slider of a normalization mode.
    pub(super) const fn normalize_target_slider(&self, mode: NormalizeMode) -> &Entity<SliderState> {
        match mode {
            NormalizeMode::Peak => &self.peak_target_slider,
            NormalizeMode::Loudness => &self.loudness_target_slider,
        }
    }

    /// Updates targets immediately and saves after edits rest or the pointer is released.
    pub(super) fn on_target_slider_event(&mut self, mode: NormalizeMode, event: &SliderEvent, cx: &mut Context<Self>) {
        match event {
            SliderEvent::Change(value) => self.change_normalize_target(mode, value.start(), cx),
            SliderEvent::Release(_) => self.store_normalize_target(cx),
        }
    }

    /// Resets the target of the current mode to its default.
    pub(super) fn reset_normalize_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = self.settings.normalize_mode;
        let default = target_range(mode).default;
        self.normalize_target_slider(mode)
            .clone()
            .update(cx, |slider, cx| slider.set_value(default, window, cx));
        set_target(&mut self.settings, mode, default);
        self.store_normalize_target(cx);
        cx.notify();
    }

    /// Cancels pending target work and saves the latest settings, never a snapshot from an earlier edit.
    pub(super) fn store_normalize_target(&mut self, cx: &mut Context<Self>) {
        self.normalize_target_store_task = None;
        self.save_settings();
        self.refresh_normalize_menus(cx);
    }

    /// Cancels the normalization run from the Cancel action.
    /// Files in progress stop before they are committed and keep their originals,
    /// and their rows show their records again.
    /// The events of the run are still drained, since a file that was already past normalizing may still commit,
    /// and its row must then show the output that replaced the source.
    pub(super) fn cancel_normalization_run(&mut self, cx: &mut Context<Self>) {
        if !self.is_normalizing() {
            return;
        }
        if let Some(coordinator) = &self.normalize_coordinator {
            coordinator.cancel();
        }
        if let Some(run) = &mut self.normalize_run {
            run.cancelled = true;
            run.completed = true;
        }
        self.normalize_winding_down = true;
        self.table.update(cx, |state, cx| {
            state.delegate_mut().finish_interrupted_rows();
            cx.notify();
        });
        self.status = SharedString::from("Normalization cancelled");
        cx.notify();
    }

    /// Discards presentation of the run but retains its drain until every writer has returned.
    /// A source past its last cancellation check can still commit after the list is cleared.
    pub(super) fn cancel_normalization(&mut self) {
        if let Some(coordinator) = &self.normalize_coordinator {
            coordinator.cancel();
        }
        // Removing the run rejects queued results, not the receiver's terminal disconnect.
        discard_run(&mut self.normalize_run, &mut self.normalize_winding_down);
    }

    /// Returns true while a cancelled normalization or processing run still has files that may commit,
    /// and while the app waits for its workers to quit, since no other run may start then.
    pub(super) const fn is_winding_down(&self) -> bool {
        self.has_cancelled_writers() || self.quit_task.is_some()
    }

    /// Returns true while a cancelled normalization or processing run still has files that may commit.
    pub(super) const fn has_cancelled_writers(&self) -> bool {
        self.normalize_winding_down || self.process_winding_down
    }

    /// Replaces the row of a normalized or processed source with its result,
    /// and moves the selection and the listed roots over to a converted output.
    /// The caller sorts the rows and restores the selection after the batch.
    pub(super) fn apply_operation_result(&mut self, result: OperationResult, cx: &mut Context<Self>) {
        let source = result.source;
        self.artwork_rewrites.remove(&source);
        let output_path = match &result.outcome {
            OperationOutcome::Failed { .. } => None,
            OperationOutcome::CommittedButUnanalyzed { output, .. } | OperationOutcome::Succeeded { output, .. } => {
                Some(output.path.clone())
            }
        };
        self.table.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            match result.outcome {
                OperationOutcome::Failed { error } => delegate.fail_operation(&source, &error),
                OperationOutcome::CommittedButUnanalyzed { mut output, error } => {
                    output.spectrogram = None;
                    if self.selected.as_deref() != Some(output.path.as_path()) {
                        output.waveform = None;
                    }
                    let message = RowMessage {
                        text: error,
                        is_error: true,
                    };
                    delegate.replace_after_operation(&source, output, Some(message));
                }
                OperationOutcome::Succeeded { mut output, notice } => {
                    output.spectrogram = None;
                    if self.selected.as_deref() != Some(output.path.as_path()) {
                        output.waveform = None;
                    }
                    let message = notice.map(|text| RowMessage { text, is_error: false });
                    delegate.replace_after_operation(&source, output, message);
                }
            }
            cx.notify();
        });
        if let Some(output_path) = output_path {
            self.excluded.remove(&output_path);
            for root in &mut self.roots {
                if *root == source {
                    root.clone_from(&output_path);
                }
            }
            if self.selected.as_deref() == Some(source.as_path()) {
                self.selected = None;
                self.select_path(&output_path, false, cx);
            }
        } else if self.selected.as_deref() == Some(source.as_path()) {
            self.refresh_selected_waveform(cx);
            self.refresh_artwork(cx);
        }
    }

    /// Reports the end of a normalization or processing run: the log line, and a dialog listing the failures.
    pub(super) fn finish_operation_run(&mut self, run: &OperationRun, window: &mut Window, cx: &mut Context<Self>) {
        tracing::info!("{}", run.log_line());
        if let Some(message) = run.failure_message() {
            let answer = window.prompt(
                PromptLevel::Warning,
                run.kind.dialog_title(),
                Some(&message),
                &["OK"],
                cx,
            );
            cx.spawn(async move |_, _| {
                let _ = answer.await;
            })
            .detach();
        }
        if self.selected.as_deref().is_some_and(|selected| !selected.exists()) {
            self.clear_selection(cx);
        } else {
            self.refresh_artwork(cx);
        }
    }

    /// Stores the target of a mode while its slider moves.
    fn change_normalize_target(&mut self, mode: NormalizeMode, value: f32, cx: &mut Context<Self>) {
        if set_target(&mut self.settings, mode, value) {
            self.refresh_normalize_menus(cx);
            self.normalize_target_store_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(TARGET_STORE_DELAY).await;
                let _ = this.update(cx, Self::store_normalize_target);
            }));
            cx.notify();
        }
    }

    /// Returns why normalization cannot start now, or none when it can.
    fn normalization_blocked_reason(&self) -> Option<&'static str> {
        if self.is_normalizing() {
            Some(ALREADY_NORMALIZING)
        } else if self.is_processing() {
            Some(BLOCKED_BY_PROCESSING)
        } else if self.is_winding_down() {
            Some(CANCELLED_RUN_FINISHING)
        } else if self.is_analyzing() {
            Some(BLOCKED_BY_ANALYSIS)
        } else {
            None
        }
    }

    /// Puts the normalization target into the labels of the normalize menu items.
    fn refresh_normalize_menus(&mut self, cx: &mut Context<Self>) {
        let target = describe_target(&self.settings);
        if self.menu_state.normalize_target != target {
            self.menu_state.normalize_target = target;
            self.refresh_menus(cx);
        }
    }

    /// Shows why normalization cannot start now. Returns true when it cannot.
    fn report_blocked_normalization(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(reason) = self.normalization_blocked_reason() {
            self.status = SharedString::from(reason);
            cx.notify();
            return true;
        }
        false
    }

    /// Starts normalizing the records, unloading any of them from the player first,
    /// so the files can be replaced on every platform.
    fn start_normalization(&mut self, records: Vec<AnalysisRecord>, window: &Window, cx: &mut Context<Self>) {
        if records.is_empty() || self.is_demo() || self.report_blocked_normalization(cx) {
            return;
        }
        let Some(coordinator) = self.normalize_coordinator.clone() else {
            self.status = SharedString::from("Normalization unavailable");
            cx.notify();
            return;
        };
        self.enrichment.invalidate();
        self.artwork_rewrites
            .extend(records.iter().map(|record| record.path.clone()));
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| records.iter().any(|record| &record.path == selected))
        {
            self.invalidate_artwork(cx);
        }
        if let Some(player) = &mut self.player
            && player
                .loaded_path()
                .is_some_and(|loaded| records.iter().any(|record| record.path == loaded))
        {
            self.start_after_cues = None;
            player.unload();
        }
        self.table.update(cx, |state, cx| {
            let delegate = state.delegate_mut();
            for record in &records {
                delegate.mark_pending(&record.path);
            }
            cx.notify();
        });
        let total = records.len();
        let mut options = normalization_options(&self.settings, self.overwrite_existing);
        options.dispose = Arc::clone(&self.dispose);
        let audiobatch_core::normalize_coordinator::NormalizeRun { run_id, receiver } =
            coordinator.start(records, options);
        let run = OperationRun::new(OperationKind::Normalize, run_id, total);
        self.status = run.progress_text().into();
        self.status_sticky = false;
        self.normalize_run = Some(run);
        self.normalize_task = Some(spawn_normalize_drain(receiver, window, cx));
        self.sync_action_menus(cx);
        cx.notify();
    }

    /// Applies a batch of normalization events to the table, the selection, and the status bar.
    fn apply_normalize_events(&mut self, events: Vec<NormalizeEvent>, window: &mut Window, cx: &mut Context<Self>) {
        if self.normalize_run.is_none() {
            return;
        }
        let mut completed = false;
        let mut replaced = false;
        for event in events {
            let result = match &event {
                NormalizeEvent::Finished { result, .. } => Some(result.as_ref()),
                _ => None,
            };
            if self
                .normalize_run
                .as_ref()
                .is_none_or(|run| !run.accepts_event(event.run_id(), result))
            {
                continue;
            }
            match event {
                NormalizeEvent::Started { path, .. } => self.mark_normalizing(&path, 0.0, cx),
                NormalizeEvent::Progress { path, fraction, .. } => self.mark_normalizing(&path, fraction, cx),
                NormalizeEvent::Finished { result, .. } => {
                    if let Some(run) = &mut self.normalize_run {
                        run.record(&result);
                    }
                    self.apply_operation_result(*result, cx);
                    replaced = true;
                }
                NormalizeEvent::Completed { .. } => completed = true,
            }
        }
        // Sorting once per batch keeps normalizing a long list from sorting it again for every file.
        if replaced {
            self.table.update(cx, |state, cx| {
                state.delegate_mut().sort_rows();
                cx.notify();
            });
            self.restore_selection(cx);
        }
        if let Some(run) = self.normalize_run.as_mut().filter(|run| !run.cancelled) {
            run.completed |= completed;
            self.status = if run.completed {
                run.summary()
            } else {
                run.progress_text()
            }
            .into();
        }
        if completed && let Some(run) = self.normalize_run.clone() {
            self.finish_operation_run(&run, window, cx);
        }
        self.sync_action_menus(cx);
        cx.notify();
    }

    /// Shows the normalized fraction of a file in its row.
    fn mark_normalizing(&self, path: &Path, fraction: f32, cx: &mut Context<Self>) {
        self.table.update(cx, |state, cx| {
            state.delegate_mut().mark_normalizing(path, fraction);
            cx.notify();
        });
    }
}

/// Drains the normalization events on a timer and applies them to the view in batches.
/// It runs in the window, because the end of a run can show a dialog.
pub(super) fn spawn_normalize_drain(
    receiver: Receiver<NormalizeEvent>,
    window: &Window,
    cx: &Context<AppView>,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        loop {
            let super::analysis::DrainedEvents { batch, disconnected } = drain_events(&receiver);
            if !batch.is_empty()
                && this
                    .update_in(cx, |view, window, cx| view.apply_normalize_events(batch, window, cx))
                    .is_err()
            {
                break;
            }
            if disconnected {
                let _ = this.update(cx, |view, cx| {
                    finish_drain(&mut view.normalize_run, &mut view.normalize_winding_down);
                    view.sync_action_menus(cx);
                    view.artwork_rewrites.clear();
                    view.refresh_artwork(cx);
                    view.resume_enrichment(cx);
                    cx.notify();
                });
                break;
            }
            cx.background_executor().timer(ANALYSIS_POLL_INTERVAL).await;
        }
    })
}
