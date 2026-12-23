//! CLAP GUI extension reusing the native editor and a bounded UI-to-host gesture transport.
//!
//! Only the main thread owns native windows and calls host GUI/state callbacks.
//! Audio callbacks drain copyable, preallocated events without accessing a native window or binding.

#![expect(
    unsafe_code,
    reason = "native parent attachment and closed-before-drop host-handle lifetime boundary"
)]

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use clack_extensions::gui::{
    AspectRatioStrategy, GuiApiType, GuiConfiguration, GuiResizeHints, GuiSize, HostGui, PluginGuiImpl, Window,
};
use clack_extensions::params::HostParams;
use clack_extensions::state::HostState;
use clack_plugin::prelude::*;

use super::activation::Activation;
use super::edits::{Edit, EditQueue};
use super::host_menu::{self, ListedHostMenu};
use super::{MainThread, Shared};
use crate::binding::EditorBinding;
use crate::deferred::Deferred;
use crate::description::{EditorAttachment, InitialSize, NativeDimensions, NativeEditor as _, PluginDescription};
use crate::geometry::{EditorGeometry, LogicalSize};
use crate::host_menu::{HostMenuAction, HostMenuItem};
use crate::store::ParameterStore;

#[cfg(test)]
#[path = "gui_tests.rs"]
mod tests;

/// Borrowed instance/host references remain lifetime-checked except inside the explicitly closed UI binding.
pub(super) struct Gui<'a, P: PluginDescription> {
    /// Clack's host-main-thread ownership lasts until this adapter is destroyed.
    host: HostMainThreadHandle<'a>,
    /// Native state is UI-only and has no strong cycle with the embedded program.
    ui: Rc<UiState<P>>,
}

/// Main-thread host binding is invalidated before native editor teardown releases the host lifetime.
struct Binding<P: PluginDescription> {
    /// Authoritative atomics are independent of pending host event delivery.
    parameters: Arc<P::Parameters>,
    /// Queue storage outlives any retained editor state without retaining a host object.
    edits: Arc<EditQueue>,
    /// Reports the latency changes of the editor's edits.
    activation: Arc<Activation<P>>,
    /// Closed before the original CLAP main-thread host lifetime expires.
    host: HostMainThreadHandle<'static>,
    /// Native view lifetime and deferred geometry are retained only weakly by the editor.
    ui: Weak<UiState<P>>,
    /// One bit owns each open host gesture, including interrupted teardown.
    gestures: Cell<u64>,
    /// Menu of the host that the editor shows.
    host_menu: ListedHostMenu,
    /// An old retained editor program cannot become live when another editor is created.
    open: Cell<bool>,
    /// Creation identity rejects callbacks that span a reentrant destroy/recreate.
    generation: u64,
}

/// Main-thread resources and deferred operations never borrow an active editor program.
struct UiState<P: PluginDescription> {
    /// Native storage is cloned before calls which may reenter the host.
    editor: RefCell<Option<Rc<P::Editor>>>,
    /// Gesture binding is retained independently of the native window.
    binding: RefCell<Option<Rc<Binding<P>>>>,
    /// Explicit create/destroy lifetime, checked after every host callback.
    created: Cell<bool>,
    /// Lifecycle generations cancel work during reentrant close/reopen.
    generation: Cell<u64>,
    /// Authoritative host dimensions in points on macOS and physical pixels on Windows.
    size: Cell<GuiSize>,
    /// Fallback content scale, replaced by the child's actual scale for Windows geometry.
    scale: Cell<f64>,
    /// Coherent geometry shared with detached state callbacks.
    geometry: Arc<EditorGeometry>,
    /// Latest requested native size, coalesced outside the editor's active update.
    pending_size: Cell<Option<GuiSize>>,
    /// Latest requested visibility without destroying native resources.
    pending_visible: Cell<Option<bool>>,
    /// Latest fallback DPI change deferred outside active editor updates.
    pending_scale: Cell<Option<f64>>,
    /// A nested host run loop must not flush native changes before its editor callback returns.
    callback_depth: Cell<usize>,
    /// Native callbacks cannot recursively enter an active geometry flush.
    flushing: Cell<bool>,
    /// Schedules native operations outside the host callback and active editor update.
    deferred: Deferred,
}

/// Keeps nested native host event loops from flushing inside a surrounding editor update.
struct UiCall<P: PluginDescription>(Rc<UiState<P>>);

impl<'a, P: PluginDescription> Gui<'a, P> {
    /// Allocates idle UI state without opening a native window or registering a timer.
    pub(super) fn new(host: HostMainThreadHandle<'a>, shared: &'a Shared<P>) -> Self {
        let logical = shared.instance.geometry.snapshot();
        let ui = Rc::new_cyclic(|weak: &Weak<UiState<P>>| {
            let weak = weak.clone();
            UiState {
                editor: RefCell::new(None),
                binding: RefCell::new(None),
                created: Cell::new(false),
                generation: Cell::new(0),
                size: Cell::new(GuiSize {
                    width: logical.width.round() as u32,
                    height: logical.height.round() as u32,
                }),
                scale: Cell::new(1.0),
                geometry: Arc::clone(&shared.instance.geometry),
                pending_size: Cell::new(None),
                pending_visible: Cell::new(None),
                pending_scale: Cell::new(None),
                callback_depth: Cell::new(0),
                flushing: Cell::new(false),
                deferred: Deferred::new(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.flush();
                    }
                }),
            }
        });
        Self { host, ui }
    }
}

impl<P: PluginDescription> Drop for Gui<'_, P> {
    /// Closes the binding before the original host lifetime can expire.
    fn drop(&mut self) {
        self.ui.destroy();
    }
}

impl<P: PluginDescription> Binding<P> {
    /// Requests event delivery only while the owning GUI lifetime is open.
    fn request_flush(&self) {
        let _callback = self.ui.upgrade().map(UiCall::new);
        if let Some(extension) = self.host.get_extension::<HostParams>() {
            extension.request_flush(self.host.as_shared());
        } else {
            self.host.request_process();
        }
    }
}

impl<P: PluginDescription> Binding<P> {
    /// Requests a restart after an edit that changed the latency, unless its host calls closed the GUI.
    fn publish_latency(&self) {
        if !self.is_open() {
            return;
        }
        let _callback = self.ui.upgrade().map(UiCall::new);
        self.activation.publish(self.host.shared());
    }
}

impl<P: PluginDescription> EditorBinding for Binding<P> {
    /// Closed native lifetimes cannot invoke the lifetime-erased host handle.
    fn is_open(&self) -> bool {
        self.open.get()
            && self
                .ui
                .upgrade()
                .is_some_and(|ui| ui.created.get() && ui.generation.get() == self.generation)
    }

    /// Reserves enough queue space to balance every accepted begin even under host backpressure.
    fn begin_edit(&self, id: u32) {
        if !self.is_open() || P::SCHEMA.parameter(id).is_none() || self.gestures.get() & (1_u64 << id) != 0 {
            return;
        }
        if self.edits.queue.len() >= self.edits.admission_limit {
            return;
        }
        if self.edits.queue.push(Edit::Begin(id)).is_ok() {
            self.gestures.set(self.gestures.get() | (1_u64 << id));
            self.request_flush();
        }
    }

    /// Queues the edit, or folds it into the parameter's slot when the queue is full,
    /// so every accepted sound change reaches the host without consuming end-event reserves.
    fn set_value(&self, id: u32, normalized: f64) {
        if !self.is_open()
            || !normalized.is_finite()
            || id as usize >= P::SCHEMA.parameters.len()
            || self.gestures.get() & (1_u64 << id) == 0
        {
            return;
        }
        let Some(spec) = P::SCHEMA.parameter(id) else {
            return;
        };
        let normalized = spec.snap_normalized(normalized);
        let plain = spec.normalized_to_plain(normalized);
        let generation = self.parameters.restore_generation();
        if self.edits.queue.len() >= self.edits.admission_limit {
            self.edits.fold(id, plain, generation);
        } else {
            // The queued value is newer than a value folded during an earlier overload, which would otherwise follow it.
            let _ = self.edits.take_folded(id);
            if self.edits.queue.push(Edit::Value(id, plain, generation)).is_err() {
                self.edits.fold(id, plain, generation);
            }
        }
        self.parameters.set(id, normalized);
        self.request_flush();
        self.publish_latency();
    }

    /// Accepts every finite edit inside an open gesture. Overload folds values rather than refusing them.
    fn publish_value(&self, _parameters: &ParameterStore, id: u32, normalized: f64) -> bool {
        if !self.is_open()
            || !normalized.is_finite()
            || id as usize >= P::SCHEMA.parameters.len()
            || self.gestures.get() & (1_u64 << id) == 0
        {
            return false;
        }
        self.set_value(id, normalized);
        true
    }

    /// Consumes the reserved slots for exactly one matching end, reporting a folded value first.
    fn end_edit(&self, id: u32) {
        if id as usize >= P::SCHEMA.parameters.len() || self.gestures.get() & (1_u64 << id) == 0 {
            return;
        }
        self.gestures.set(self.gestures.get() & !(1_u64 << id));
        if let Some(folded) = self.edits.take_folded(id) {
            let _ = self.edits.queue.push(folded);
        }
        let _ = self.edits.queue.push(Edit::End(id));
        if self.is_open() {
            self.request_flush();
        }
    }

    /// Marks persistent display changes through the CLAP state extension rather than sound automation.
    fn mark_dirty(&self) {
        if !self.is_open() {
            return;
        }
        let _callback = self.ui.upgrade().map(UiCall::new);
        if let Some(extension) = self.host.get_extension::<HostState>() {
            extension.mark_dirty(&self.host);
        }
        self.publish_latency();
    }

    /// Balances outstanding gestures while the CLAP host is still alive.
    fn close(&self) {
        if !self.open.replace(false) {
            return;
        }
        self.host_menu.release();
        let had_gestures = self.gestures.get() != 0;
        for id in 0..P::SCHEMA.parameters.len() as u32 {
            self.end_edit(id);
        }
        if had_gestures {
            self.request_flush();
        }
    }

    /// Releases all plugin borrows before reentrant host resize requests and defers native geometry.
    fn request_resize(&self, width: u32, height: u32) -> bool {
        if !self.is_open() {
            return false;
        }
        let Some(ui) = self.ui.upgrade().filter(|ui| ui.created.get()) else {
            return false;
        };
        let size = GuiSize { width, height };
        if !ui.valid_size(size) {
            return false;
        }
        let Some(extension) = self.host.get_extension::<HostGui>() else {
            return false;
        };
        let generation = ui.generation.get();
        let _callback = UiCall::new(Rc::clone(&ui));
        let accepted = extension.request_resize(self.host.as_shared(), width, height).is_ok();
        if !accepted || !self.is_open() || ui.generation.get() != generation {
            return false;
        }
        ui.size.set(size);
        ui.publish_geometry();
        ui.pending_size.set(Some(size));
        let _ = ui.deferred.schedule();
        self.mark_dirty();
        true
    }

    /// Lists the host's items with no borrow held, and drops them when the host closed the GUI meanwhile.
    fn host_menu(&self, id: u32) -> Option<Vec<HostMenuItem>> {
        if !self.is_open() {
            return None;
        }
        P::SCHEMA.parameter(id)?;
        let _callback = self.ui.upgrade().map(UiCall::new);
        let items = host_menu::list(&self.host_menu, self.host, id)?;
        if !self.is_open() {
            self.host_menu.release();
            return None;
        }
        Some(items)
    }

    /// Performs a listed action while the GUI lifetime that listed it is open.
    fn invoke_host_menu(&self, action: HostMenuAction) -> bool {
        if !self.is_open() {
            return false;
        }
        let _callback = self.ui.upgrade().map(UiCall::new);
        host_menu::invoke(&self.host_menu, self.host, action)
    }

    /// Forgets the listed menu, for which a CLAP host keeps no resources.
    fn dismiss_host_menu(&self) {
        self.host_menu.release();
    }
}

impl<P: PluginDescription> UiState<P> {
    /// Uses logical points on macOS and actual native DPI on Windows exactly once.
    fn native_scale(&self) -> f64 {
        if cfg!(windows) {
            let editor = self.editor.borrow().clone();
            editor
                .and_then(|editor| editor.scale_factor().ok())
                .unwrap_or_else(|| self.scale.get())
        } else {
            1.0
        }
    }

    /// Requires complete geometry to remain within the editor's logical bounds.
    fn valid_size(&self, size: GuiSize) -> bool {
        let scale = self.native_scale();
        let dimensions = (size.width, size.height);
        let minimum = LogicalSize::from(P::EDITOR_SIZES.minimum).native(scale);
        let maximum = LogicalSize::from(P::EDITOR_SIZES.maximum).native(scale);
        (minimum.0 as u32..=maximum.0 as u32).contains(&dimensions.0)
            && (minimum.1 as u32..=maximum.1 as u32).contains(&dimensions.1)
    }

    /// Captures accepted host geometry independently of any asynchronously resized child.
    fn publish_geometry(&self) {
        let size = self.size.get();
        self.geometry.publish(self.geometry.snapshot().acknowledged(
            size.width.cast_signed(),
            size.height.cast_signed(),
            self.native_scale(),
            P::EDITOR_SIZES,
        ));
    }

    /// Applies coalesced native operations only after the binding callback and editor update return.
    fn flush(&self) {
        if !self.created.get() {
            return;
        }
        if self.callback_depth.get() != 0 || self.flushing.get() {
            let _ = self.deferred.schedule();
            return;
        }
        self.flushing.set(true);
        let editor = self.editor.borrow().clone();
        if let Some(editor) = editor {
            if let Some(scale) = self.pending_scale.take() {
                let _ = editor.set_scale_factor(scale);
            }
            if self.created.get()
                && let Some(size) = self.pending_size.take()
            {
                let _ = editor.resize(NativeDimensions {
                    width: size.width,
                    height: size.height,
                });
            }
            if self.created.get()
                && let Some(visible) = self.pending_visible.take()
            {
                let _ = editor.set_visible(visible);
            }
        }
        self.flushing.set(false);
    }

    /// Invalidates callbacks before synchronously closing all worker and native-child ownership.
    fn destroy(&self) {
        self.created.set(false);
        self.generation.set(self.generation.get().wrapping_add(1));
        self.deferred.cancel();
        self.pending_size.set(None);
        self.pending_visible.set(None);
        self.pending_scale.set(None);
        // Detach both old owners before any request_flush or native callback can recreate the GUI.
        let binding = self.binding.borrow_mut().take();
        let editor = self.editor.borrow_mut().take();
        if let Some(binding) = binding {
            binding.close();
        }
        if let Some(editor) = editor {
            let _ = editor.close();
        }
    }
}

impl<P: PluginDescription> UiCall<P> {
    /// Enters callback depth without retaining a `RefCell` or native window borrow.
    fn new(ui: Rc<UiState<P>>) -> Self {
        ui.callback_depth.set(ui.callback_depth.get() + 1);
        Self(ui)
    }
}

impl<P: PluginDescription> Drop for UiCall<P> {
    /// A pending timer runs only after the outermost synchronous callback returns.
    fn drop(&mut self) {
        self.0.callback_depth.set(self.0.callback_depth.get() - 1);
    }
}

impl<P: PluginDescription> PluginGuiImpl for MainThread<'_, P> {
    /// Supports native embedded Cocoa/Win32 children only.
    fn is_api_supported(&self, configuration: GuiConfiguration) -> bool {
        !configuration.is_floating && configuration.api_type == native_api()
    }

    /// Advertises the native embedding API without a floating fallback.
    fn get_preferred_api(&self) -> Option<GuiConfiguration<'_>> {
        Some(GuiConfiguration {
            api_type: native_api(),
            is_floating: false,
        })
    }

    /// Creates an idle lifetime, with expensive native/GPU attachment deferred until the host parent is supplied.
    fn create(&self, configuration: GuiConfiguration) -> Result<(), PluginError> {
        if !self.is_api_supported(configuration) || self.gui.ui.created.replace(true) {
            return Err(PluginError::Message("Unsupported or duplicate CLAP GUI creation"));
        }
        let geometry = self.shared.instance.geometry.snapshot();
        let (width, height) = geometry.native(self.gui.ui.native_scale());
        self.gui.ui.size.set(GuiSize {
            width: width as u32,
            height: height as u32,
        });
        // SAFETY: Gui::drop invalidates and closes every binding before the original host expires.
        // Surviving editor state only retains a closed binding, whose host callbacks all check is_open.
        let host = unsafe { self.gui.host.with_arbitrary_lifetime() };
        let binding = Rc::new(Binding {
            parameters: Arc::clone(&self.shared.instance.parameters),
            edits: Arc::clone(&self.shared.edits),
            activation: Arc::clone(&self.shared.activation),
            host,
            ui: Rc::downgrade(&self.gui.ui),
            gestures: Cell::new(0),
            host_menu: ListedHostMenu::default(),
            open: Cell::new(true),
            generation: self.gui.ui.generation.get(),
        });
        *self.gui.ui.binding.borrow_mut() = Some(binding);
        Ok(())
    }

    /// Frees the native child and workers before the host may destroy its parent.
    fn destroy(&self) {
        self.gui.ui.destroy();
    }

    /// Validates the fallback DPI without applying an extra macOS backing-scale zoom.
    fn set_scale(&self, scale: f64) -> Result<(), PluginError> {
        if !scale.is_finite() || !(0.5..=8.0).contains(&scale) {
            return Err(PluginError::Message("Invalid CLAP GUI scale"));
        }
        self.gui.ui.scale.set(scale);
        if self.gui.ui.editor.borrow().is_none() && cfg!(windows) {
            let (width, height) = self.shared.instance.geometry.snapshot().native(scale);
            self.gui.ui.size.set(GuiSize {
                width: width as u32,
                height: height as u32,
            });
        }
        self.gui.ui.pending_scale.set(Some(scale));
        self.gui.ui.deferred.schedule()?;
        Ok(())
    }

    /// Reports saved geometry before attachment and accepted host geometry afterwards.
    fn get_size(&self) -> Option<GuiSize> {
        self.gui.ui.created.get().then(|| self.gui.ui.size.get())
    }

    /// Both logical dimensions can change independently.
    fn can_resize(&self) -> bool {
        true
    }

    /// No aspect-ratio restriction is needed by the shared editor layout.
    fn get_resize_hints(&self) -> Option<GuiResizeHints> {
        Some(GuiResizeHints {
            can_resize_horizontally: true,
            can_resize_vertically: true,
            strategy: AspectRatioStrategy::Disregard,
        })
    }

    /// Clamps oversized requests and rejects requests smaller than the usable minimum.
    fn adjust_size(&self, size: GuiSize) -> Option<GuiSize> {
        let scale = self.gui.ui.native_scale();
        let maximum = LogicalSize::from(P::EDITOR_SIZES.maximum).native(scale);
        let size = GuiSize {
            width: size.width.min(maximum.0 as u32),
            height: size.height.min(maximum.1 as u32),
        };
        self.gui.ui.valid_size(size).then_some(size)
    }

    /// Accepts complete bounded geometry and applies native changes outside active editor callbacks.
    fn set_size(&self, size: GuiSize) -> Result<(), PluginError> {
        if !self.gui.ui.created.get() || !self.gui.ui.valid_size(size) {
            return Err(PluginError::Message("Invalid CLAP GUI dimensions"));
        }
        self.gui.ui.size.set(size);
        self.gui.ui.publish_geometry();
        self.gui.ui.pending_size.set(Some(size));
        self.gui.ui.deferred.schedule()?;
        Ok(())
    }

    /// Attaches the shared editor to the host-owned native view on the main thread.
    fn set_parent(&self, window: Window) -> Result<(), PluginError> {
        let ui = &self.gui.ui;
        if !ui.created.get() || window.api_type() != native_api() || ui.editor.borrow().is_some() {
            return Err(PluginError::Message("Invalid CLAP GUI parent or lifecycle"));
        }
        let parent = window.as_generic_ptr();
        let binding = ui
            .binding
            .borrow()
            .clone()
            .ok_or(PluginError::Message("Missing CLAP GUI binding"))?;
        let size = ui.size.get();
        let generation = ui.generation.get();
        let _callback = UiCall::new(Rc::clone(ui));
        // SAFETY: CLAP guarantees this native parent stays alive until gui.destroy returns.
        let editor = unsafe {
            P::Editor::attach(EditorAttachment {
                parent,
                size: InitialSize::Native(NativeDimensions {
                    width: size.width,
                    height: size.height,
                }),
                fallback_scale: ui.scale.get(),
                parameters: Arc::clone(&self.shared.instance.parameters),
                shared: Arc::clone(&self.shared.instance.shared),
                binding,
            })
        }?;
        if !ui.created.get() || ui.generation.get() != generation {
            editor.close()?;
            return Err(PluginError::Message("CLAP GUI closed during native attachment"));
        }
        // CLAP keeps an attached editor hidden until the host calls gui.show.
        editor.set_visible(false)?;
        *ui.editor.borrow_mut() = Some(Rc::new(editor));
        Ok(())
    }

    /// Floating windows are deliberately not advertised.
    fn set_transient(&self, _window: Window) -> Result<(), PluginError> {
        Err(PluginError::Message("CLAP GUI is embedded only"))
    }

    /// Visibility changes retain the native window, analysis owner, and persistent editor state.
    fn show(&self) -> Result<(), PluginError> {
        if self.gui.ui.editor.borrow().is_none() {
            return Err(PluginError::Message("CLAP GUI has no parent"));
        }
        self.gui.ui.pending_visible.set(Some(true));
        self.gui.ui.deferred.schedule()?;
        Ok(())
    }

    /// Hiding never destroys the child or loses editor gesture/state ownership.
    fn hide(&self) -> Result<(), PluginError> {
        if self.gui.ui.editor.borrow().is_none() {
            return Err(PluginError::Message("CLAP GUI has no parent"));
        }
        self.gui.ui.pending_visible.set(Some(false));
        self.gui.ui.deferred.schedule()?;
        Ok(())
    }
}

/// Returns only supported native embedding APIs, never an unrelated standalone application window.
const fn native_api() -> GuiApiType<'static> {
    if cfg!(target_os = "macos") {
        GuiApiType::COCOA
    } else {
        GuiApiType::WIN32
    }
}
