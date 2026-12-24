//! The plugin chain, the plugin windows, and plugin scanning of the main view.
//!
//! Every change to the chain, from the Plugin Chain window, the Plugin Manager, or the Plugins menu,
//! captures the settings of the instances, saves the chain, and refreshes the menus and the open windows.
//! Saving a preset captures the settings first while the preview keeps playing,
//! and loading one replaces every slot with the preset's slots.
//! Changes to the scan folders and the blacklist take the scan lock and reload `plugins.json` first,
//! so they do not undo what a scan in the CLI wrote in the meantime.
//! A housekeeping tick prepares instances again after a change of the output rate
//! or a plugin's restart request, keeps the live preview in step, and shows the progress of a scan.
//! It also saves the settings of closed editors without taking the chain out of the player,
//! so closing an editor does not interrupt the preview.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Context as _;
use audiobatch_core::format::format_kilohertz;
use audiobatch_playback::Player;
use audiobatch_plugins::{HostError, KnownPlugins, PluginDescription, ScanLock, ScanOptions, ScanReport, scan_plugins};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, PathPromptOptions, Subscription, Task,
    TitlebarOptions, WeakEntity, WindowBounds, WindowOptions, px, size,
};
use vst3_host::UiThread;

use super::AppView;
use crate::files::open_path;
use crate::menus::AddPluginToChain;
use crate::plugins::chain_window::{
    CHAIN_HEIGHT, CHAIN_TITLE, CHAIN_WIDTH, ChainEvent, ChainRow, ChainSnapshot, ChainView,
};
use crate::plugins::labels::{group_by_vendor, latency_text, plugin_label, slot_label};
use crate::plugins::live_chain::{LiveChain, LiveSlot, SlotId};
use crate::plugins::manager_window::{
    ActiveScan, MANAGER_HEIGHT, MANAGER_TITLE, MANAGER_WIDTH, ManagerEvent, ManagerSnapshot, ManagerView, SkippedBundle,
};
use crate::plugins::{FALLBACK_SAMPLE_RATE, RunningScan, SCANNING_STATUS, ScanStatus};

/// How often the plugin housekeeping runs.
const PLUGIN_TICK_INTERVAL: Duration = Duration::from_millis(100);

/// Ticks the settings of closed editors wait for the preview's processors to receive every edit.
/// A running stream delivers them within one audio block, far less than one tick.
const LIVE_CAPTURE_ATTEMPTS: u8 = 5;

/// Smallest size of the plugin windows.
const PLUGIN_WINDOW_MINIMUM_SIZE: (f32, f32) = (480.0, 300.0);

/// Status text when the scan folders or the blacklist are changed during a scan.
const WAIT_FOR_SCAN: &str = "Wait for the plugin scan to finish";

/// Status message when another process holds the scan lock.
/// The wording matches the C++ application's dialog, so both applications give the same advice.
/// The most likely other scan is a CLI rescan, not the plugin manager this window opens.
const SCAN_BUSY_MESSAGE: &str = "Another plugin scan is running, for example audiobatch-rs list --rescan in a terminal. Scan again once it has finished.";

/// An open plugin window and the subscription to its events.
pub(super) struct PluginWindow<V: 'static> {
    handle: AnyWindowHandle,
    view: WeakEntity<V>,
    _subscription: Subscription,
}

/// Scan preparation holding exclusive persistence access until the worker finishes saving its result.
struct PreparedScan {
    lock: ScanLock,
    known: KnownPlugins,
    options: ScanOptions,
    recovered: Option<String>,
}

/// Updated plugin library and its scan report, published together after persistence.
struct CompletedScan {
    known: KnownPlugins,
    report: ScanReport,
}

impl<V: 'static> PluginWindow<V> {
    /// Returns the production window handle for driven in-process workflows.
    #[cfg(test)]
    pub(super) const fn handle(&self) -> AnyWindowHandle {
        self.handle
    }

    /// Returns true when the window was closed.
    fn is_closed(&self) -> bool {
        self.view.upgrade().is_none()
    }
}

impl AppView {
    /// Returns the rate the live instances run at: the output rate of the player.
    pub(super) fn preview_sample_rate(&self) -> u32 {
        self.player.as_ref().map_or(FALLBACK_SAMPLE_RATE, Player::output_rate)
    }

    /// Returns the summary of the chain, for example "2 plugins".
    pub(super) fn chain_summary(&self) -> String {
        self.plugins.chain.summary()
    }

    /// Opens the Plugin Chain window, or brings it to the front when it is already open.
    /// The window opens asynchronously, and a request while it is still opening is ignored.
    pub(super) fn open_chain_window(&mut self, cx: &mut Context<Self>) {
        if self.opening_windows.chain || activate(self.chain_window.as_ref(), cx) {
            return;
        }
        // The window shows the latency of every slot, so the plugins load the first time it opens.
        if let Some(ui) = UiThread::current() {
            self.plugins.chain.load_slots(&ui, false);
        }
        let snapshot = self.chain_snapshot();
        let options = plugin_window_options(CHAIN_TITLE, CHAIN_WIDTH, CHAIN_HEIGHT, cx);
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| ChainView::new(snapshot, window, cx))
        });
        self.opening_windows.chain = true;
        cx.spawn(async move |this, cx| {
            let opened = opening.await;
            this.update(cx, |this, cx| {
                this.opening_windows.chain = false;
                match opened {
                    Ok((handle, view)) => {
                        let subscription = cx.subscribe(&view, Self::on_chain_event);
                        this.chain_window = Some(PluginWindow {
                            handle,
                            view: view.downgrade(),
                            _subscription: subscription,
                        });
                        // The chain may have changed while the window was opening.
                        this.sync_chain_window(cx);
                    }
                    Err(error) => this.report_status(format!("Could not open the plugin chain: {error:#}"), cx),
                }
            })
        })
        .detach();
    }

    /// Opens the Plugin Manager window, or brings it to the front when it is already open.
    /// The window opens asynchronously, and a request while it is still opening is ignored.
    pub(super) fn open_manager_window(&mut self, cx: &mut Context<Self>) {
        if self.opening_windows.manager || activate(self.manager_window.as_ref(), cx) {
            return;
        }
        let snapshot = self.manager_snapshot();
        let options = plugin_window_options(MANAGER_TITLE, MANAGER_WIDTH, MANAGER_HEIGHT, cx);
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| ManagerView::new(snapshot, window, cx))
        });
        self.opening_windows.manager = true;
        cx.spawn(async move |this, cx| {
            let opened = opening.await;
            this.update(cx, |this, cx| {
                this.opening_windows.manager = false;
                match opened {
                    Ok((handle, view)) => {
                        let subscription = cx.subscribe(&view, Self::on_manager_event);
                        this.manager_window = Some(PluginWindow {
                            handle,
                            view: view.downgrade(),
                            _subscription: subscription,
                        });
                        // The known plugins may have changed while the window was opening.
                        this.sync_manager_window(cx);
                    }
                    Err(error) => this.report_status(format!("Could not open the plugin manager: {error:#}"), cx),
                }
            })
        })
        .detach();
    }

    /// Adds the effect a Plugins menu item names.
    pub(super) fn add_plugin_from_menu(&mut self, action: &AddPluginToChain, cx: &mut Context<Self>) {
        let bundle = Path::new(action.bundle.as_ref());
        let plugin = self
            .plugins
            .known
            .plugins
            .iter()
            .find(|plugin| {
                plugin.bundle == bundle
                    && plugin.format == action.format
                    && plugin.class_id.to_string() == action.class_id.as_ref()
            })
            .cloned();
        match plugin {
            Some(plugin) => self.add_plugin(plugin, cx),
            None => self.report_status(
                String::from("The plugin is no longer known. Scan for plugins again."),
                cx,
            ),
        }
    }

    /// Removes every plugin from the chain.
    pub(super) fn clear_plugin_chain(&mut self, cx: &mut Context<Self>) {
        self.plugins.chain.clear();
        self.status = "Cleared the plugin chain".into();
        self.chain_changed(cx);
    }

    /// Replaces the chain with a saved preset, with the settings of each plugin,
    /// and reports the plugins of the preset that could not be loaded.
    /// The preview chain is taken out of the player first, because the old instances are destroyed.
    pub(super) fn load_chain_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        let preset = match self.plugins.presets.load(name) {
            Ok(preset) => preset,
            Err(error) => {
                let error = anyhow::Error::from(error);
                self.report_status(format!("Could not load the preset: {error:#}"), cx);
                self.sync_chain_window(cx);
                return;
            }
        };
        let Some(ui) = UiThread::current() else {
            self.sync_chain_window(cx);
            return;
        };
        self.detach_plugin_preview();
        let preset_name = preset.name.clone();
        self.plugins.chain.replace(&ui, preset.chain(), Some(preset.name));
        if let Some(plugin_window) = &self.chain_window
            && let Some(view) = plugin_window.view.upgrade()
        {
            let _ = plugin_window.handle.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| view.preset_loaded(&preset_name, window, cx));
            });
        }
        let failed: Vec<String> = self
            .plugins
            .chain
            .slots()
            .iter()
            .filter(|slot| slot.error().is_some())
            .map(|slot| plugin_label(slot.plugin()))
            .collect();
        self.status = if failed.is_empty() {
            format!("Loaded the preset {preset_name}")
        } else {
            format!(
                "Loaded the preset {preset_name}, but these plugins could not be loaded: {}",
                failed.join(", ")
            )
        }
        .into();
        self.chain_changed(cx);
    }

    /// Opens the chain presets folder in the platform file manager, creating it first,
    /// so there is always a folder to show, and reports a failure in the status bar.
    pub(super) fn show_presets_folder(&mut self, cx: &mut Context<Self>) {
        let folder = self.plugins.presets.folder().to_path_buf();
        if let Err(error) = std::fs::create_dir_all(&folder).and_then(|()| open_path(&folder)) {
            self.report_status(format!("Could not open the presets folder: {error}"), cx);
        }
    }

    /// Captures the settings of the instances and saves the chain, reporting a failure on stderr.
    /// Used when the app quits, where the status bar is no longer seen.
    /// The preview chain is taken out of the player first, so it delivers no more edits.
    pub(super) fn save_plugin_chain(&mut self) {
        self.detach_plugin_preview();
        if let Some(ui) = UiThread::current()
            && let Err(error) = self.plugins.chain.capture_states(&ui)
        {
            tracing::error!("{error:#}");
        }
        if let Err(error) = self.plugins.chain.save() {
            tracing::error!("{error:#}");
        }
    }

    /// Shows the menus and the open plugin windows with the current chain and known plugins.
    pub(super) fn refresh_plugin_views(&mut self, cx: &mut Context<Self>) {
        let summary = self.chain_summary();
        let groups = group_by_vendor(&self.plugins.known.plugins);
        let presets = self.plugins.preset_names();
        let chain = &self.plugins.chain;
        let current_preset = chain.preset_name().filter(|_| !chain.is_modified()).map(str::to_owned);
        if self.menu_state.chain_summary != summary
            || self.menu_state.plugin_groups != groups
            || self.menu_state.presets != presets
            || self.menu_state.current_preset != current_preset
            || self.menu_state.scanning_plugins != self.plugins.is_scanning()
        {
            self.menu_state.chain_summary = summary;
            self.menu_state.plugin_groups = groups;
            self.menu_state.presets = presets;
            self.menu_state.current_preset = current_preset;
            self.menu_state.scanning_plugins = self.plugins.is_scanning();
            self.refresh_menus(cx);
        }
        self.sync_action_menus(cx);
        self.sync_chain_window(cx);
        self.sync_manager_window(cx);
        cx.notify();
    }

    /// Shows a message in the status bar.
    pub(super) fn report_status(&mut self, message: String, cx: &mut Context<Self>) {
        self.status = message.into();
        self.status_sticky = true;
        cx.notify();
    }

    /// Starts a scan of the scan folders on a background thread.
    /// The scan lock is held until the result is saved, so a scan in the CLI cannot run at the same time.
    pub(super) fn start_plugin_scan(&mut self, cx: &mut Context<Self>) {
        if self.plugins.is_scanning() {
            return;
        }
        let paths = self.plugins.paths.clone();
        let prepared = ScanLock::try_acquire(&paths.scan_lock)
            .map_err(anyhow::Error::from)
            .and_then(|lock| {
                let Some(lock) = lock else {
                    return Ok(None);
                };
                let audiobatch_plugins::library::RecoveredData {
                    value: known,
                    warning: recovered,
                } = KnownPlugins::load_recovering(&paths.known_plugins)?;
                let options = ScanOptions::new(known.search_folders(), Some(paths.worker_log.clone()))?;
                Ok(Some(PreparedScan {
                    lock,
                    known,
                    options,
                    recovered,
                }))
            });
        let PreparedScan {
            lock,
            mut known,
            options,
            recovered,
        } = match prepared {
            Ok(Some(prepared)) => prepared,
            Ok(None) => return self.report_status(String::from(SCAN_BUSY_MESSAGE), cx),
            Err(error) => return self.report_status(format!("Could not start the plugin scan: {error:#}"), cx),
        };
        if let Some(message) = recovered {
            self.report_status(message, cx);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(ScanStatus::default()));
        let scan = {
            let cancel = Arc::clone(&cancel);
            let progress = Arc::clone(&progress);
            cx.background_executor().spawn(async move {
                let report = scan_plugins(
                    &lock,
                    &mut known,
                    &options,
                    &|| cancel.load(Ordering::Relaxed),
                    &mut |update| {
                        if let Ok(mut shared) = progress.lock() {
                            *shared = ScanStatus {
                                fraction: update.fraction,
                                index: update.index,
                                total: update.total,
                                bundle: update.bundle.to_path_buf(),
                            };
                        }
                    },
                )?;
                known
                    .save_to(&paths.known_plugins)
                    .context("Could not save the plugin list")?;
                drop(lock);
                anyhow::Ok(CompletedScan { known, report })
            })
        };
        let task = cx.spawn(async move |this, cx| {
            let result = scan.await;
            let _ = this.update(cx, |view, cx| view.finish_plugin_scan(result, cx));
        });
        self.plugins.scan = Some(RunningScan { cancel, progress, task });
        self.status = SCANNING_STATUS.into();
        self.status_sticky = false;
        self.refresh_plugin_views(cx);
    }

    /// Runs the plugin housekeeping every `PLUGIN_TICK_INTERVAL` for the life of the view.
    pub(super) fn spawn_plugin_tick(cx: &Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PLUGIN_TICK_INTERVAL).await;
                if this.update(cx, Self::plugin_tick).is_err() {
                    break;
                }
            }
        })
    }

    /// Prepares the live instances again after a change of the output rate or a restart request,
    /// keeps the preview in step, forgets closed windows, saves the settings of closed editors,
    /// marks the preset modified once a plugin reports a change to its settings,
    /// and shows the progress of a scan in the Plugin Manager and the status bar.
    fn plugin_tick(&mut self, cx: &mut Context<Self>) {
        if self.chain_window.as_ref().is_some_and(PluginWindow::is_closed) {
            self.chain_window = None;
        }
        if self.manager_window.as_ref().is_some_and(PluginWindow::is_closed) {
            self.manager_window = None;
        }
        let Some(ui) = UiThread::current() else {
            return;
        };
        LiveChain::service_callbacks(&ui);
        let prepared = self.sync_plugin_preview(&ui, cx);
        let was_modified = self.plugins.chain.is_modified();
        let newly_modified = self.plugins.chain.take_settings_changes() && !was_modified;
        if self.plugins.chain.reap_closed_editors(&ui) {
            self.plugins.pending_editor_capture = Some(LIVE_CAPTURE_ATTEMPTS);
        }
        if self.plugins.pending_editor_capture.is_some() {
            self.save_closed_editor_settings(&ui, cx);
        } else if newly_modified {
            self.refresh_plugin_views(cx);
        } else if prepared {
            self.sync_chain_window(cx);
        }
        if self.plugins.is_scanning() {
            self.sync_manager_window(cx);
            if let Some(text) = self.plugins.scan_status_text()
                && self.status.as_ref() != text.as_str()
            {
                self.status = text.into();
                cx.notify();
            }
        }
    }

    /// Applies what the user did in the Plugin Chain window.
    fn on_chain_event(&mut self, _view: Entity<ChainView>, event: &ChainEvent, cx: &mut Context<Self>) {
        let chain = &mut self.plugins.chain;
        let changed = match event {
            ChainEvent::SetEnabled(id, enabled) => chain.set_enabled(*id, *enabled),
            ChainEvent::Edit(id) => {
                if let Err(error) = self.open_editor(*id) {
                    let label = self
                        .plugins
                        .chain
                        .slot(*id)
                        .map_or_default(|slot| plugin_label(slot.plugin()));
                    self.report_status(format!("{label}: {error:#}"), cx);
                }
                false
            }
            ChainEvent::Move(id, offset) => chain.move_slot(*id, *offset),
            ChainEvent::Remove(id) => chain.remove(*id),
            ChainEvent::Add(plugin) => {
                self.add_plugin(plugin.clone(), cx);
                false
            }
            ChainEvent::RescanPlugins => {
                self.start_plugin_scan(cx);
                false
            }
            ChainEvent::Clear => {
                self.clear_plugin_chain(cx);
                false
            }
            ChainEvent::SavePreset(name) => {
                self.save_chain_preset(name, cx);
                false
            }
            ChainEvent::LoadPreset(name) => {
                self.load_chain_preset(name, cx);
                false
            }
            ChainEvent::DeletePreset(name) => {
                self.delete_chain_preset(name, cx);
                false
            }
        };
        if changed {
            self.chain_changed(cx);
        }
    }

    /// Applies what the user did in the Plugin Manager window.
    fn on_manager_event(&mut self, _view: Entity<ManagerView>, event: &ManagerEvent, cx: &mut Context<Self>) {
        match event {
            ManagerEvent::Scan => self.start_plugin_scan(cx),
            ManagerEvent::CancelScan => {
                self.plugins.cancel_scan();
                self.report_status(String::from("Cancelling the plugin scan..."), cx);
            }
            ManagerEvent::AddFolder => Self::prompt_for_plugin_folders(cx),
            ManagerEvent::RemoveFolder(folder) => self.edit_known_plugins(cx, |known| {
                let mut folders = known.search_folders();
                folders.retain(|candidate| candidate != folder);
                known.custom_folders = folders;
            }),
            ManagerEvent::UseDefaultFolders => self.edit_known_plugins(cx, |known| known.custom_folders.clear()),
            ManagerEvent::RemoveFromBlacklist(bundle) => self.edit_known_plugins(cx, |known| {
                known.remove_from_blacklist(bundle);
            }),
            ManagerEvent::AddToChain(plugin) => self.add_plugin(plugin.clone(), cx),
        }
    }

    /// Adds a plugin at the end of the chain and opens its editor, reporting a plugin that could not be loaded.
    /// A plugin without an editor is added without a message about it,
    /// because the user only asked for the plugin.
    fn add_plugin(&mut self, plugin: PluginDescription, cx: &mut Context<Self>) {
        let Some(ui) = UiThread::current() else {
            return;
        };
        let label = plugin_label(&plugin);
        let id = self.plugins.chain.add(&ui, plugin);
        self.status = self
            .plugins
            .chain
            .slot(id)
            .and_then(LiveSlot::error)
            .map_or_else(
                || format!("Added {label} to the plugin chain"),
                |error| format!("{label}: {error}"),
            )
            .into();
        self.chain_changed(cx);
        if self.plugins.chain.slot(id).is_some_and(LiveSlot::is_ready) {
            self.open_editor(id).ok();
        }
    }

    /// Shows the editor of a slot, opening its window when it has none.
    fn open_editor(&mut self, id: SlotId) -> anyhow::Result<()> {
        let ui = UiThread::current().context("Plugin editors can only be opened on the UI thread")?;
        let owner = self.plugins.editor_owner;
        self.plugins.chain.open_editor(&ui, id, owner)
    }

    /// Saves the chain after a change to its structure, shows it in the menus and the windows,
    /// and gives the preview the new chain.
    fn chain_changed(&mut self, cx: &mut Context<Self>) {
        let Some(ui) = UiThread::current() else {
            return;
        };
        // Capture must not reattach an intermediate chain before the structural refresh below.
        self.detach_plugin_preview();
        let captured = self.plugins.chain.capture_states(&ui);
        self.save_captured_chain(captured, cx);
        self.refresh_plugin_preview(cx);
    }

    /// Saves the chain with the settings captured last, and shows it in the menus and the windows.
    /// It is saved after a failed capture too, which left a plugin its earlier settings and names it in the status bar,
    /// so one plugin cannot keep the other changes to the chain from being saved.
    fn save_captured_chain(&mut self, captured: anyhow::Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = captured {
            self.report_status(format!("Could not save plugin settings: {error:#}"), cx);
        }
        if let Err(error) = self.plugins.chain.save() {
            self.status = format!("{error:#}").into();
        }
        self.refresh_plugin_views(cx);
    }

    /// Saves the settings of closed editors without taking the chain out of the player, so the preview keeps playing.
    /// While the preview's processors have not yet received every edit, it tries again on the next tick.
    /// After `LIVE_CAPTURE_ATTEMPTS` ticks, which happens only when the stream does not run the chain,
    /// it captures with the chain taken out of the player instead.
    fn save_closed_editor_settings(&mut self, ui: &UiThread, cx: &mut Context<Self>) {
        let Some(attempts) = self.plugins.pending_editor_capture else {
            return;
        };
        let mut captured = self.plugins.chain.capture_states_live(ui);
        if captured
            .as_ref()
            .is_err_and(|error| error.downcast_ref().is_some_and(HostError::is_edits_pending))
        {
            if attempts > 1 {
                self.plugins.pending_editor_capture = Some(attempts - 1);
                return;
            }
            captured = self.capture_plugin_states(cx);
        }
        self.plugins.pending_editor_capture = None;
        self.save_captured_chain(captured, cx);
    }

    /// Saves the chain, with the current settings of each plugin, as the named preset.
    fn save_chain_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.plugins.chain.len() == 0 {
            return self.report_status(String::from("Add a plugin before saving the chain as a preset"), cx);
        }
        if let Err(error) = self.capture_plugin_states_live(cx) {
            return self.report_status(format!("Could not save the preset: {error:#}"), cx);
        }
        match self.plugins.presets.save(name, &self.plugins.chain.chain()) {
            Ok(path) => {
                let saved = path
                    .file_stem()
                    .map_or_else(|| name.to_owned(), |stem| stem.to_string_lossy().into_owned());
                self.status = format!("Saved the plugin chain as the preset {saved}").into();
                self.plugins.chain.set_preset_name(Some(saved));
            }
            Err(error) => self.status = format!("{:#}", anyhow::Error::from(error)).into(),
        }
        self.save_captured_chain(Ok(()), cx);
    }

    /// Deletes the named preset. The chain itself is not changed.
    fn delete_chain_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        match self.plugins.presets.delete(name) {
            Ok(_) => {
                if self.plugins.chain.preset_name() == Some(name) {
                    self.plugins.chain.set_preset_name(None);
                }
                self.status = format!("Deleted the preset {name}").into();
            }
            Err(error) => self.status = format!("{:#}", anyhow::Error::from(error)).into(),
        }
        self.refresh_plugin_views(cx);
    }

    /// Collects what the Plugin Chain window shows.
    fn chain_snapshot(&self) -> ChainSnapshot {
        let chain = &self.plugins.chain;
        let sample_rate = chain.sample_rate();
        let rows = chain
            .slots()
            .iter()
            .enumerate()
            .map(|(index, slot)| ChainRow {
                id: slot.id(),
                label: slot_label(index + 1, slot.plugin()),
                plugin_name: plugin_label(slot.plugin()),
                enabled: slot.is_enabled(),
                detail: slot.error().map_or_else(
                    || {
                        format!(
                            "Latency: {}",
                            latency_text(u64::from(slot.latency_samples()), sample_rate)
                        )
                    },
                    ToString::to_string,
                ),
                failed: slot.error().is_some(),
                can_edit: slot.has_instance(),
            })
            .collect();
        ChainSnapshot {
            rows,
            total_latency: latency_text(chain.total_latency_samples(), sample_rate),
            sample_rate: format!("{} kHz", format_kilohertz(sample_rate)),
            plugin_groups: group_by_vendor(&self.plugins.known.plugins),
            presets: self.plugins.preset_names(),
            current_preset: chain.preset_name().map(str::to_owned),
            modified: chain.is_modified(),
            scanning: self.plugins.is_scanning(),
        }
    }

    /// Collects what the Plugin Manager window shows.
    fn manager_snapshot(&self) -> ManagerSnapshot {
        let known = &self.plugins.known;
        let skipped = self
            .plugins
            .last_report
            .iter()
            .flat_map(|report| {
                let timed_out = report.timed_out.iter().map(|bundle| SkippedBundle {
                    bundle: bundle.clone(),
                    reason: "Timed out".to_string(),
                });
                let failed = report.failed.iter().map(|(bundle, error)| SkippedBundle {
                    bundle: bundle.clone(),
                    reason: format!("Could not be loaded: {error}"),
                });
                let no_plugins = report.no_plugins.iter().map(|bundle| SkippedBundle {
                    bundle: bundle.clone(),
                    reason: "No audio effects".to_string(),
                });
                timed_out.chain(failed).chain(no_plugins)
            })
            .collect();
        ManagerSnapshot {
            groups: group_by_vendor(&known.plugins),
            instrument_count: known.plugins.iter().filter(|plugin| plugin.is_instrument).count(),
            folders: known.search_folders(),
            custom_folders: !known.custom_folders.is_empty(),
            blacklist: known.blacklist.clone(),
            skipped,
            scanning: self.plugins.scan_progress().map(|status| ActiveScan {
                fraction: status.fraction,
                bundle: status.bundle_name(),
            }),
            last_scan: self.plugins.last_report.as_ref().map(ScanReport::summary),
        }
    }

    /// Shows the current chain in an open Plugin Chain window.
    fn sync_chain_window(&self, cx: &mut Context<Self>) {
        let Some(plugin_window) = &self.chain_window else {
            return;
        };
        let Some(view) = plugin_window.view.upgrade() else {
            return;
        };
        let snapshot = self.chain_snapshot();
        let _ = plugin_window.handle.update(cx, |_, window, cx| {
            view.update(cx, |view, cx| view.sync(snapshot, window, cx));
        });
    }

    /// Shows the current known plugins and scan state in an open Plugin Manager window.
    fn sync_manager_window(&self, cx: &mut Context<Self>) {
        let Some(plugin_window) = &self.manager_window else {
            return;
        };
        let Some(view) = plugin_window.view.upgrade() else {
            return;
        };
        let snapshot = self.manager_snapshot();
        view.update(cx, |view, cx| view.sync(snapshot, cx));
    }

    /// Applies the result of a scan to the known plugins and shows its summary.
    fn finish_plugin_scan(&mut self, result: anyhow::Result<CompletedScan>, cx: &mut Context<Self>) {
        if let Some(scan) = self.plugins.scan.take() {
            scan.task.detach();
        }
        match result {
            Ok(CompletedScan { known, report }) => {
                self.plugins.known = known;
                self.status = report.summary().into();
                self.plugins.last_report = Some(report);
            }
            Err(error) => self.status = format!("Plugin scan failed: {error:#}").into(),
        }
        self.refresh_plugin_views(cx);
    }

    /// Changes the scan folders or the blacklist under the scan lock,
    /// starting from the saved list so the change does not undo what another scan wrote.
    fn edit_known_plugins(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut KnownPlugins)) {
        if self.plugins.is_scanning() {
            return self.report_status(String::from(WAIT_FOR_SCAN), cx);
        }
        let path = self.plugins.paths.known_plugins.clone();
        let result = ScanLock::try_acquire(&self.plugins.paths.scan_lock)
            .map_err(anyhow::Error::from)
            .and_then(|lock| {
                let Some(lock) = lock else {
                    return Ok(None);
                };
                // A file that cannot be parsed is moved aside, so the edit starts a new list instead of failing every time.
                let mut known = KnownPlugins::load_recovering(&path)?.value;
                edit(&mut known);
                known.sort();
                known.save_to(&path)?;
                drop(lock);
                Ok(Some(known))
            });
        match result {
            Ok(Some(known)) => {
                self.plugins.known = known;
                self.refresh_plugin_views(cx);
            }
            Ok(None) => self.report_status(String::from(SCAN_BUSY_MESSAGE), cx),
            Err(error) => self.report_status(format!("Could not change the plugin settings: {error:#}"), cx),
        }
    }

    /// Asks for folders and adds them to the scan folders.
    fn prompt_for_plugin_folders(cx: &Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                let _ = this.update(cx, |view, cx| {
                    view.edit_known_plugins(cx, |known| {
                        let mut folders = known.search_folders();
                        for path in paths {
                            if !folders.contains(&path) {
                                folders.push(path);
                            }
                        }
                        known.custom_folders = folders;
                    });
                });
            }
        })
        .detach();
    }
}

/// Brings an open plugin window to the front. Returns false when it is not open.
fn activate<V: 'static>(plugin_window: Option<&PluginWindow<V>>, cx: &mut App) -> bool {
    plugin_window.is_some_and(|plugin_window| {
        !plugin_window.is_closed()
            && plugin_window
                .handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
    })
}

/// Returns the options of a plugin window centered on the main display.
fn plugin_window_options(title: &'static str, width: f32, height: f32, cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(PLUGIN_WINDOW_MINIMUM_SIZE.0), px(PLUGIN_WINDOW_MINIMUM_SIZE.1))),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            ..Default::default()
        }),
        focus: true,
        ..Default::default()
    }
}

#[cfg(test)]
mod integration_tests {
    use std::fs;

    use audiobatch_plugins::PluginChain;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};

    use super::*;
    use crate::app::LaunchOptions;
    use crate::test_helpers::{open_test_window, plugin_dispatcher};

    /// Opens the isolated production application.
    fn open_app(cx: &TestAppContext) -> (AnyWindowHandle, Entity<AppView>) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::install(cx);
            crate::menus::install(cx);
        });
        open_test_window(cx, WindowOptions::default(), |window, cx| {
            cx.new(|cx| AppView::new(&LaunchOptions::default(), plugin_dispatcher(), window, cx))
        })
    }

    /// Waits for the asynchronously opening Plugin Chain window and returns it.
    fn opened_chain_window(app: &Entity<AppView>, cx: &TestAppContext) -> AnyWindowHandle {
        cx.run_until_parked();
        cx.read(|cx| app.read(cx).chain_window.as_ref().expect("open chain window").handle)
    }

    #[gpui_kit::test]
    fn failed_preset_load_reconciles_open_chain_without_saving_or_clearing_name(cx: &mut TestAppContext) {
        let (main_window, app) = open_app(cx);
        cx.update_window(main_window, |_, _, cx| {
            app.update(cx, |view, cx| {
                view.plugins
                    .presets
                    .save("Mastering", &PluginChain::default())
                    .expect("temporary canonical preset");
                fs::write(view.plugins.presets.folder().join("Streaming.json"), "not a preset")
                    .expect("temporary corrupt preset");
                view.plugins.chain.set_preset_name(Some(String::from("Mastering")));
                fs::write(&view.plugins.paths.chain, "unchanged persisted chain").expect("chain persistence sentinel");
                view.plugins.pending_editor_capture = Some(3);
                view.open_chain_window(cx);
            });
        })
        .expect("opens production chain with temporary presets");
        let chain_window = opened_chain_window(&app, cx);
        cx.update_window(chain_window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find_by_label("Chain preset").value(), Some("Mastering"));
            window.click("chain-preset-name", cx);
            window.press("secondary-a", cx);
            window.input("My independent save name", cx);
            window.click("chain-preset-select", cx);
        })
        .expect("opens the production preset picker");
        cx.run_until_parked();
        cx.update_window(chain_window, |_, window, cx| {
            window.press("down", cx);
            window.press("enter", cx);
        })
        .expect("requests the corrupt preset through the actual select");
        cx.run_until_parked();
        cx.update_window(chain_window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find_by_label("Chain preset").value(), Some("Mastering"));
            assert_eq!(
                window.find_by_label("Preset name").value(),
                Some("My independent save name")
            );
        })
        .expect("owner rejection restores canonical selection and preserves name intent");
        cx.read(|cx| {
            let view = app.read(cx);
            assert!(view.status.starts_with("Could not load the preset:"), "{}", view.status);
            assert_eq!(view.plugins.chain.preset_name(), Some("Mastering"));
            assert!(!view.plugins.chain.is_modified());
            assert_eq!(view.plugins.pending_editor_capture, Some(3));
            assert_eq!(
                fs::read_to_string(&view.plugins.paths.chain).expect("persisted chain"),
                "unchanged persisted chain"
            );
        });
    }

    /// The plugins themselves need the plugin UI thread, so the refusal of one is passed in here.
    #[gpui_kit::test]
    fn a_refused_plugin_state_is_named_and_the_chain_is_saved(cx: &mut TestAppContext) {
        let (main_window, app) = open_app(cx);
        cx.update_window(main_window, |_, _, cx| {
            app.update(cx, |view, cx| {
                assert!(!view.plugins.paths.chain.exists());
                let refused = anyhow::anyhow!("Limiter: Could not capture settings");
                view.save_captured_chain(Err(refused), cx);
                assert_eq!(
                    view.status,
                    "Could not save plugin settings: Limiter: Could not capture settings"
                );
                PluginChain::load_from(&view.plugins.paths.chain).expect("the chain was saved");
            });
        })
        .expect("saves the chain of the production view");
    }

    #[gpui_kit::test]
    fn deleting_selected_preset_clears_owner_selection_without_clearing_typed_name(cx: &mut TestAppContext) {
        let (main_window, app) = open_app(cx);
        cx.update_window(main_window, |_, _, cx| {
            app.update(cx, |view, cx| {
                view.plugins
                    .presets
                    .save("Mastering", &PluginChain::default())
                    .expect("temporary preset");
                view.plugins.chain.set_preset_name(Some(String::from("Mastering")));
                view.open_chain_window(cx);
            });
        })
        .expect("opens chain for preset deletion");
        let chain_window = opened_chain_window(&app, cx);
        cx.update_window(chain_window, |_, window, cx| {
            window.render_frame(cx);
            window.click("chain-preset-name", cx);
            window.press("secondary-a", cx);
            window.input("Keep this save name", cx);
            window.click("preset-delete", cx);
        })
        .expect("requests deletion using the production button");
        cx.run_until_parked();
        cx.simulate_prompt_answer("Delete");
        cx.run_until_parked();
        cx.update_window(chain_window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find_by_label("Chain preset").value(), Some("Choose a preset…"));
            assert_eq!(window.find_by_label("Preset name").value(), Some("Keep this save name"));
            assert_eq!(window.find("preset-delete").disabled(), Some(true));
        })
        .expect("deletion clears actual selection while retaining independent Save-as input");
        cx.read(|cx| {
            let view = app.read(cx);
            assert_eq!(view.plugins.chain.preset_name(), None);
            assert!(!view.plugins.presets.contains("Mastering"));
        });
    }
}
