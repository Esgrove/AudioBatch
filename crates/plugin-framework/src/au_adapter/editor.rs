//! Main-thread ownership of AU editors and the binding that reports editor edits to the component.
//!
//! The component's Cocoa view opens, resizes, and closes editors by instance token.
//! An editor that outlives its instance stops reporting edits, because the token no longer resolves.

#![expect(
    unsafe_code,
    reason = "calls the component's C host callbacks and attaches to its native view"
)]

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use super::{AuHost, AuInstance, STATUS_INVALID_ARGUMENT, STATUS_INVALID_STATE, STATUS_OK, lookup};
use crate::binding::EditorBinding;
use crate::deferred::Deferred;
use crate::description::{EditorAttachment, InitialSize, NativeDimensions, NativeEditor, PluginDescription};
use crate::geometry::EditorGeometry;

thread_local! {
    /// Editors opened on this thread, which is the main thread for Cocoa views.
    static EDITORS: RefCell<Vec<Rc<dyn OpenEditor>>> = const { RefCell::new(Vec::new()) };
}

/// Reports editor gestures and values to the component while its instance is alive.
struct Binding<P: PluginDescription> {
    /// Instance identity, checked before every host callback.
    token: u64,
    /// Component callbacks, valid while the token resolves.
    host: AuHost,
    /// Authoritative parameter atomics.
    parameters: Arc<P::Parameters>,
    /// Accepted editor geometry, shared with state saving.
    geometry: Arc<EditorGeometry>,
    /// One bit per parameter with an open gesture.
    gestures: Cell<u64>,
    /// Cleared when the editor closes, so a retained editor program cannot report edits.
    open: Cell<bool>,
}

/// An open editor of any plugin type.
trait OpenEditor {
    /// Identity of the instance that the editor belongs to.
    fn token(&self) -> u64;
    /// Applies a container resize outside the current native callback.
    fn resize(&self, width: u32, height: u32) -> i32;
    /// Balances open gestures and closes the native editor.
    fn close(&self);
}

/// One editor attached to a component view on this thread.
struct AttachedEditor<P: PluginDescription> {
    /// Instance identity.
    token: u64,
    /// Attached native editor.
    editor: Rc<P::Editor>,
    /// Binding closed together with the editor.
    binding: Rc<Binding<P>>,
    /// Latest container size, applied outside the current native callback.
    pending_size: Rc<Cell<Option<NativeDimensions>>>,
    /// Applies `pending_size` after the current callback and editor update return.
    deferred: Deferred,
}

impl<P: PluginDescription> Binding<P> {
    /// Whether the instance still exists, so its component callbacks are valid.
    fn instance_alive(&self) -> bool {
        lookup::<P>(self.token).is_some()
    }

    /// Reports a gesture boundary to the component.
    fn gesture(&self, id: u32, begin: bool) {
        if let Some(gesture) = self.host.gesture
            && self.instance_alive()
        {
            // SAFETY: the component keeps `context` valid while the instance token resolves.
            unsafe { gesture(self.host.context, id, begin) };
        }
    }
}

impl<P: PluginDescription> EditorBinding for Binding<P> {
    fn is_open(&self) -> bool {
        self.open.get() && self.instance_alive()
    }

    fn begin_edit(&self, id: u32) {
        if !self.is_open() || P::SCHEMA.parameter(id).is_none() || self.gestures.get() & (1_u64 << id) != 0 {
            return;
        }
        self.gestures.set(self.gestures.get() | (1_u64 << id));
        self.gesture(id, true);
    }

    fn set_value(&self, id: u32, normalized: f64) {
        let Some(spec) = P::SCHEMA.parameter(id).filter(|_| normalized.is_finite()) else {
            return;
        };
        if !self.is_open() {
            return;
        }
        let normalized = spec.snap_normalized(normalized);
        if !self.parameters.set(id, normalized) {
            return;
        }
        if let Some(changed) = self.host.changed {
            // SAFETY: `is_open` confirmed the instance, so the component's context is valid.
            unsafe { changed(self.host.context, id, spec.normalized_to_plain(normalized)) };
        }
    }

    fn end_edit(&self, id: u32) {
        if id as usize >= P::SCHEMA.parameters.len() || self.gestures.get() & (1_u64 << id) == 0 {
            return;
        }
        self.gestures.set(self.gestures.get() & !(1_u64 << id));
        self.gesture(id, false);
    }

    fn close(&self) {
        for id in 0..P::SCHEMA.parameters.len() as u32 {
            self.end_edit(id);
        }
        self.open.set(false);
    }

    /// Asks the component to resize its container view, which hosts follow by observing the view frame.
    fn request_resize(&self, width: u32, height: u32) -> bool {
        if !self.is_open() || !valid_size(&self.geometry, width, height) {
            return false;
        }
        let Some(request_resize) = self.host.request_resize else {
            return false;
        };
        // SAFETY: `is_open` confirmed the instance, so the component's context is valid.
        let accepted = unsafe { request_resize(self.host.context, width, height) };
        if accepted {
            publish_geometry(&self.geometry, width, height);
        }
        accepted
    }
}

impl<P: PluginDescription> OpenEditor for AttachedEditor<P> {
    fn token(&self) -> u64 {
        self.token
    }

    fn resize(&self, width: u32, height: u32) -> i32 {
        if !valid_size(&self.binding.geometry, width, height) {
            return STATUS_INVALID_ARGUMENT;
        }
        self.pending_size.set(Some(NativeDimensions { width, height }));
        publish_geometry(&self.binding.geometry, width, height);
        if self.deferred.schedule().is_ok() {
            STATUS_OK
        } else {
            STATUS_INVALID_STATE
        }
    }

    fn close(&self) {
        self.deferred.cancel();
        self.binding.close();
        let _ = self.editor.close();
    }
}

/// Attaches a new editor to `parent`, replacing an earlier editor of the same instance.
///
/// # Safety
/// `parent` must be a live `NSView` on this thread that stays alive until `close` for this token returns.
pub(super) unsafe fn open<P: PluginDescription>(
    instance: &Arc<AuInstance<P>>,
    parent: *mut c_void,
    width: u32,
    height: u32,
    host: AuHost,
) -> i32 {
    if !valid_size(&instance.instance.geometry, width, height) {
        return STATUS_INVALID_ARGUMENT;
    }
    close(instance.token);
    let core = &instance.instance;
    let binding = Rc::new(Binding::<P> {
        token: instance.token,
        host,
        parameters: Arc::clone(&core.parameters),
        geometry: Arc::clone(&core.geometry),
        gestures: Cell::new(0),
        open: Cell::new(true),
    });
    // SAFETY: the caller guarantees the parent's type, thread, and lifetime.
    let attached = unsafe {
        P::Editor::attach(EditorAttachment {
            parent,
            size: InitialSize::Native(NativeDimensions { width, height }),
            fallback_scale: 1.0,
            parameters: Arc::clone(&core.parameters),
            shared: Arc::clone(&core.shared),
            geometry: Arc::clone(&core.geometry),
            binding: Rc::clone(&binding) as Rc<dyn EditorBinding>,
        })
    };
    let Ok(editor) = attached else {
        binding.close();
        return STATUS_INVALID_STATE;
    };
    publish_geometry(&core.geometry, width, height);
    let editor = Rc::new(editor);
    let pending_size = Rc::new(Cell::new(None));
    let weak_editor: Weak<P::Editor> = Rc::downgrade(&editor);
    let weak_pending = Rc::downgrade(&pending_size);
    let deferred = Deferred::new(move || {
        if let (Some(editor), Some(pending)) = (weak_editor.upgrade(), weak_pending.upgrade())
            && let Some(size) = pending.take()
        {
            let _ = editor.resize(size);
        }
    });
    EDITORS.with_borrow_mut(|editors| {
        editors.push(Rc::new(AttachedEditor::<P> {
            token: instance.token,
            editor,
            binding,
            pending_size,
            deferred,
        }));
    });
    STATUS_OK
}

/// Applies a container resize outside the current native callback.
pub(super) fn resize(token: u64, width: u32, height: u32) -> i32 {
    let editor = EDITORS.with_borrow(|editors| editors.iter().find(|open| open.token() == token).cloned());
    editor.map_or(STATUS_INVALID_STATE, |editor| editor.resize(width, height))
}

/// Closes the editor of `token` on this thread, balancing its gestures first.
/// The entry leaves the registry before any callback, so reentrant opens and closes see a consistent registry.
pub(super) fn close(token: u64) {
    let removed = EDITORS.with_borrow_mut(|editors| {
        editors
            .iter()
            .position(|open| open.token() == token)
            .map(|index| editors.swap_remove(index))
    });
    if let Some(open) = removed {
        open.close();
    }
}

/// Whether a size in points lies within the editor's bounds at its chosen scale.
fn valid_size(geometry: &EditorGeometry, width: u32, height: u32) -> bool {
    let (Ok(width), Ok(height)) = (i32::try_from(width), i32::try_from(height)) else {
        return false;
    };
    geometry.native_bounds(1.0).accepts(width, height)
}

/// Stores accepted container geometry for state saving. macOS sizes are logical points.
fn publish_geometry(geometry: &EditorGeometry, width: u32, height: u32) {
    geometry.acknowledge(width.cast_signed(), height.cast_signed(), 1.0);
}
