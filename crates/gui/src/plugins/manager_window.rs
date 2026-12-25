//! The Plugin Manager window: scanning, the scan folders, the known effects, and the files a scan skipped.
//!
//! The scan group starts and cancels a scan and shows its progress and the summary of the last one.
//! The folder group lists the folders a scan searches.
//! Without custom folders those are the platform's default VST3 and CLAP folders,
//! and adding or removing a folder switches to a custom list that starts from the folders shown.
//! The plugin list shows the known effects by vendor, each with a button that adds it to the chain.
//! The last group lists the bundles that crashed a scan,
//! which later scans skip until they are removed from the blacklist,
//! and the bundles the last scan skipped because they took too long or had no effects.
//! The main view owns the known plugins: this view sends every change as a `ManagerEvent`,
//! and the main view applies it and shows the window a new snapshot.

use std::path::{Path, PathBuf};

use audiobatch_plugins::PluginDescription;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    Context, Div, ElementId, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    px,
};

use super::labels::VendorGroup;
use super::{ROW_SPACING, SMALL_FONT_SIZE, WINDOW_FONT_SIZE, WINDOW_PADDING, hint, panel};
use crate::menus::{ClosePluginWindow, PLUGIN_WINDOW_KEY_CONTEXT};
use crate::theme::{MONO_FONT, TEXT_FONT, color, palette, tooltip};

/// Title of the window.
pub const MANAGER_TITLE: &str = "Plugin Manager";

/// Initial width of the window.
pub const MANAGER_WIDTH: f32 = 720.0;

/// Initial height of the window.
pub const MANAGER_HEIGHT: f32 = 640.0;

/// Tooltip of the Scan button.
const SCAN_TOOLTIP: &str = "Search the folders for new and changed VST3 and CLAP plugins. \
     Each plugin is loaded in a separate process, so a plugin that crashes cannot take down AudioBatchRs.";

/// Bundle skipped during a plugin scan with its diagnostic reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedBundle {
    /// Skipped bundle path.
    pub bundle: PathBuf,
    /// User-facing explanation of why the bundle was skipped.
    pub reason: String,
}

/// Active plugin scan progress shown in the Plugin Manager.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveScan {
    /// Completed fraction from `0.0` to `1.0`.
    pub fraction: f32,
    /// Display name of the bundle currently being scanned.
    pub bundle: String,
}

/// What the window shows, collected by the main view.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ManagerSnapshot {
    /// The known effects by vendor.
    pub groups: Vec<VendorGroup>,
    /// Number of known instruments, which the chain cannot use.
    pub instrument_count: usize,
    /// The folders a scan searches.
    pub folders: Vec<PathBuf>,
    /// True when the folders are a custom list rather than the defaults.
    pub custom_folders: bool,
    /// Bundles that crashed a scan.
    pub blacklist: Vec<PathBuf>,
    /// Bundles the last scan skipped, with the reason.
    pub skipped: Vec<SkippedBundle>,
    /// Share of the bundles handled and the bundle being scanned, while a scan runs.
    pub scanning: Option<ActiveScan>,
    /// Summary of the last scan of this session.
    pub last_scan: Option<String>,
}

/// The content of the Plugin Manager window.
pub struct ManagerView {
    focus_handle: FocusHandle,
    snapshot: ManagerSnapshot,
    _motion_subscription: Subscription,
}

/// Something the user did in the plugin manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManagerEvent {
    /// Scan was clicked.
    Scan,
    /// Cancel was clicked during a scan.
    CancelScan,
    /// Add Folder was clicked.
    AddFolder,
    /// A folder was removed from the scan folders.
    RemoveFolder(PathBuf),
    /// The default folders were chosen again.
    UseDefaultFolders,
    /// A bundle was removed from the blacklist.
    RemoveFromBlacklist(PathBuf),
    /// An effect was added to the chain.
    AddToChain(PluginDescription),
}

impl ManagerView {
    /// Creates the window content showing a snapshot.
    pub fn new(snapshot: ManagerSnapshot, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        Self {
            focus_handle,
            snapshot,
            _motion_subscription: crate::theme::observe_system_reduce_motion(window, cx),
        }
    }

    /// Shows a new snapshot.
    pub fn sync(&mut self, snapshot: ManagerSnapshot, cx: &mut Context<Self>) {
        if snapshot != self.snapshot {
            self.snapshot = snapshot;
            cx.notify();
        }
    }

    /// Renders the scan group: the Scan or Cancel button, the progress, and the last summary.
    fn render_scan(&self, cx: &Context<Self>) -> Div {
        let button = if self.snapshot.scanning.is_some() {
            Button::new("scan-cancel")
                .label("Cancel Scan")
                .small()
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ManagerEvent::CancelScan)))
        } else {
            Button::new("scan-start")
                .label("Scan for Plugins")
                .small()
                .primary()
                .tooltip(SCAN_TOOLTIP)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ManagerEvent::Scan)))
        };
        let status = match (&self.snapshot.scanning, &self.snapshot.last_scan) {
            (Some(scan), _) => format!("Scanning {:.0}%: {}", scan.fraction * 100.0, scan.bundle),
            (None, Some(summary)) => summary.clone(),
            (None, None) => String::from("Scan to find plugins that were installed or updated."),
        };
        panel("Scan", cx).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(WINDOW_PADDING))
                .child(button)
                .child(div().flex_1().min_w_0().truncate().child(status)),
        )
    }

    /// Renders the folder group.
    fn render_folders(&self, cx: &Context<Self>) -> Div {
        let title = if self.snapshot.custom_folders {
            "Scan folders (custom)"
        } else {
            "Scan folders (defaults)"
        };
        let mut group = panel(title, cx);
        for folder in &self.snapshot.folders {
            let removed = folder.clone();
            let key = folder.to_string_lossy();
            group = group.child(path_row(
                SharedString::from(format!("folder-{key}")),
                folder,
                Button::new(SharedString::from(format!("folder-remove-{key}")))
                    .label("Remove")
                    .small()
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(ManagerEvent::RemoveFolder(removed.clone())))),
            ));
        }
        let mut buttons = div().flex().flex_row().gap(px(ROW_SPACING)).child(
            Button::new("folder-add")
                .label("Add Folder…")
                .small()
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ManagerEvent::AddFolder))),
        );
        if self.snapshot.custom_folders {
            buttons = buttons.child(
                Button::new("folder-defaults")
                    .label("Use Default Folders")
                    .small()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ManagerEvent::UseDefaultFolders))),
            );
        }
        group.child(buttons)
    }

    /// Renders the known effects by vendor.
    fn render_plugins(&self, cx: &Context<Self>) -> Div {
        let count: usize = self.snapshot.groups.iter().map(|group| group.plugins.len()).sum();
        let mut list = panel(format!("Effects ({count})"), cx);
        if count == 0 {
            list = list.child(hint("No effects are known yet. Scan for VST3 and CLAP plugins.", cx));
        }
        for group in &self.snapshot.groups {
            list = list.child(
                div()
                    .pt(px(4.0))
                    .text_size(px(SMALL_FONT_SIZE))
                    .text_color(color(palette(cx).text_secondary))
                    .child(group.vendor.clone()),
            );
            for plugin in &group.plugins {
                let added = plugin.clone();
                let identity = plugin_control_id(plugin);
                let mut detail = plugin.format.to_string();
                for part in [&plugin.version, &plugin.category] {
                    if !part.is_empty() {
                        detail.push_str(", ");
                        detail.push_str(part);
                    }
                }
                list = list.child(
                    div()
                        .id(SharedString::from(format!("plugin-{identity}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(ROW_SPACING))
                        .tooltip(tooltip(plugin.bundle.display().to_string()))
                        .child(div().flex_1().min_w_0().truncate().child(plugin.name.clone()))
                        .child(
                            div()
                                .flex_none()
                                .font_family(MONO_FONT)
                                .text_size(px(SMALL_FONT_SIZE))
                                .text_color(color(palette(cx).text_secondary))
                                .child(detail),
                        )
                        .child(Button::new(identity).label("Add to Chain").small().on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(ManagerEvent::AddToChain(added.clone()))),
                        )),
                );
            }
        }
        if self.snapshot.instrument_count > 0 {
            list = list.child(hint(
                format!(
                    "{} instruments are not listed, because the chain only processes audio.",
                    self.snapshot.instrument_count
                ),
                cx,
            ));
        }
        list
    }

    /// Renders the blacklisted bundles and the bundles the last scan skipped.
    fn render_problems(&self, cx: &Context<Self>) -> Div {
        let mut group = panel("Skipped files", cx);
        if self.snapshot.blacklist.is_empty() && self.snapshot.skipped.is_empty() {
            return group.child(hint("No plugin files were skipped.", cx));
        }
        for bundle in &self.snapshot.blacklist {
            let removed = bundle.clone();
            let key = bundle.to_string_lossy();
            group = group.child(path_row(
                SharedString::from(format!("blacklisted-{key}")),
                bundle,
                Button::new(SharedString::from(format!("blacklist-remove-{key}")))
                    .label("Scan Again")
                    .small()
                    .tooltip("Remove the file from the blacklist, so the next scan tries it again.")
                    .on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(ManagerEvent::RemoveFromBlacklist(removed.clone()))),
                    ),
            ));
        }
        if !self.snapshot.blacklist.is_empty() {
            group = group.child(hint("Blacklisted after crashing a scan. Later scans skip them.", cx));
        }
        for SkippedBundle { bundle, reason } in &self.snapshot.skipped {
            let key = bundle.to_string_lossy();
            group = group.child(
                div()
                    .id(SharedString::from(format!("skipped-{key}")))
                    .flex()
                    .flex_row()
                    .gap(px(ROW_SPACING))
                    // A load error can be long, so the row truncates it and the tooltip shows it in full.
                    .tooltip(tooltip(format!("{}\n{reason}", bundle.display())))
                    .child(div().flex_1().min_w_0().truncate().child(file_name(bundle)))
                    .child(
                        div()
                            .flex_shrink(1.0)
                            .min_w_0()
                            .truncate()
                            .text_size(px(SMALL_FONT_SIZE))
                            .text_color(color(palette(cx).text_secondary))
                            .child(reason.clone()),
                    ),
            );
        }
        group
    }
}

impl EventEmitter<ManagerEvent> for ManagerView {}

impl Focusable for ManagerView {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ManagerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("plugin-manager")
            .key_context(PLUGIN_WINDOW_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|_, _: &ClosePluginWindow, window, _| window.remove_window()))
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(WINDOW_PADDING))
            .p(px(WINDOW_PADDING + 4.0))
            .bg(color(palette(cx).window))
            .text_color(color(palette(cx).text))
            .font_family(TEXT_FONT)
            .text_size(px(WINDOW_FONT_SIZE))
            .child(self.render_scan(cx))
            .child(self.render_folders(cx))
            .child(self.render_plugins(cx))
            .child(self.render_problems(cx))
    }
}

/// Returns a stable, format-qualified control identity, including the bundle for duplicate installations.
#[must_use]
pub fn plugin_control_id(plugin: &PluginDescription) -> SharedString {
    format!(
        "plugin-add-{}",
        serde_json::to_string(&(
            plugin.format.to_string(),
            plugin.class_id.to_string(),
            plugin.bundle.to_string_lossy()
        ))
        .expect("plugin identity strings serialize")
    )
    .into()
}

/// Renders a row with a path, its full text as the tooltip, and a button.
fn path_row(id: impl Into<ElementId>, path: &Path, button: Button) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(ROW_SPACING))
        .tooltip(tooltip(path.display().to_string()))
        .child(div().flex_1().min_w_0().truncate().child(path.display().to_string()))
        .child(button)
}

/// Returns the file name of a path for the lists.
fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}
