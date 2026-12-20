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
use crate::deferred_ui::Deferred;
use crate::editor_geometry::{EditorGeometry, MAX_EDITOR_SIZE, MIN_EDITOR_SIZE};
use crate::iced_bridge::Editor;
use crate::params::{EditorBinding, PARAMETER_COUNT, Parameters, parameter_spec};

thread_local! {
    /// Editors opened on this thread, which is the main thread for Cocoa views.
    static EDITORS: RefCell<Vec<OpenEditor>> = const { RefCell::new(Vec::new()) };
}

/// Reports editor gestures and values to the component while its instance is alive.
struct Binding {
    /// Instance identity, checked before every host callback.
    token: u64,
    /// Component callbacks, valid while the token resolves.
    host: AuHost,
    /// Authoritative parameter atomics.
    parameters: Arc<Parameters>,
    /// Accepted editor geometry, shared with state saving.
    geometry: Arc<EditorGeometry>,
    /// One bit per parameter with an open gesture.
    gestures: Cell<u64>,
    /// Cleared when the editor closes, so a retained Iced program cannot report edits.
    open: Cell<bool>,
}

/// One editor attached to a component view on this thread.
struct OpenEditor {
    /// Instance identity.
    token: u64,
    /// Attached native editor.
    editor: Rc<Editor>,
    /// Binding closed together with the editor.
    binding: Rc<Binding>,
    /// Latest container size, applied outside the current native callback.
    pending_size: Rc<Cell<Option<(u32, u32)>>>,
    /// Applies `pending_size` after the current callback and Iced update return.
    deferred: Deferred,
}

impl Binding {
    /// Whether the instance still exists, so its component callbacks are valid.
    fn instance_alive(&self) -> bool {
        lookup(self.token).is_some()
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

impl EditorBinding for Binding {
    fn is_open(&self) -> bool {
        self.open.get() && self.instance_alive()
    }

    fn begin_edit(&self, id: u32) {
        if !self.is_open() || parameter_spec(id).is_none() || self.gestures.get() & (1_u64 << id) != 0 {
            return;
        }
        self.gestures.set(self.gestures.get() | (1_u64 << id));
        self.gesture(id, true);
    }

    fn set_value(&self, id: u32, normalized: f64) {
        let Some(spec) = parameter_spec(id).filter(|_| normalized.is_finite()) else {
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
        if id as usize >= PARAMETER_COUNT || self.gestures.get() & (1_u64 << id) == 0 {
            return;
        }
        self.gestures.set(self.gestures.get() & !(1_u64 << id));
        self.gesture(id, false);
    }

    fn close(&self) {
        for id in 0..PARAMETER_COUNT as u32 {
            self.end_edit(id);
        }
        self.open.set(false);
    }

    /// Asks the component to resize its container view, which hosts follow by observing the view frame.
    fn request_resize(&self, width: u32, height: u32) -> bool {
        if !self.is_open() || !valid_size(width, height) {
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

/// Attaches a new editor to `parent`, replacing an earlier editor of the same instance.
///
/// # Safety
/// `parent` must be a live `NSView` on this thread that stays alive until `close` for this token returns.
pub(super) unsafe fn open(
    instance: &Arc<AuInstance>,
    parent: *mut c_void,
    width: u32,
    height: u32,
    host: AuHost,
) -> i32 {
    if !valid_size(width, height) {
        return STATUS_INVALID_ARGUMENT;
    }
    close(instance.token);
    let core = &instance.instance;
    let binding = Rc::new(Binding {
        token: instance.token,
        host,
        parameters: Arc::clone(&core.parameters),
        geometry: Arc::clone(&core.geometry),
        gestures: Cell::new(0),
        open: Cell::new(true),
    });
    // SAFETY: the caller guarantees the parent's type, thread, and lifetime.
    let attached = unsafe {
        Editor::attach(
            parent,
            baseview::dpi::NativeSize::new(width, height).into(),
            1.0,
            Arc::clone(&core.parameters),
            Arc::clone(&core.shared),
            Rc::clone(&binding) as Rc<dyn EditorBinding>,
        )
    };
    let Ok(editor) = attached else {
        binding.close();
        return STATUS_INVALID_STATE;
    };
    publish_geometry(&core.geometry, width, height);
    let editor = Rc::new(editor);
    let pending_size = Rc::new(Cell::new(None));
    let weak_editor: Weak<Editor> = Rc::downgrade(&editor);
    let weak_pending = Rc::downgrade(&pending_size);
    let deferred = Deferred::new(move || {
        if let (Some(editor), Some(pending)) = (weak_editor.upgrade(), weak_pending.upgrade())
            && let Some((width, height)) = pending.take()
        {
            let _ = editor.resize(width, height);
        }
    });
    EDITORS.with_borrow_mut(|editors| {
        editors.push(OpenEditor {
            token: instance.token,
            editor,
            binding,
            pending_size,
            deferred,
        });
    });
    STATUS_OK
}

/// Applies a container resize outside the current native callback.
pub(super) fn resize(token: u64, width: u32, height: u32) -> i32 {
    if !valid_size(width, height) {
        return STATUS_INVALID_ARGUMENT;
    }
    EDITORS.with_borrow(|editors| {
        let Some(open) = editors.iter().find(|open| open.token == token) else {
            return STATUS_INVALID_STATE;
        };
        open.pending_size.set(Some((width, height)));
        publish_geometry(&open.binding.geometry, width, height);
        if open.deferred.schedule().is_ok() {
            STATUS_OK
        } else {
            STATUS_INVALID_STATE
        }
    })
}

/// Closes the editor of `token` on this thread, balancing its gestures first.
/// The entry leaves the registry before any callback, so reentrant opens and closes see a consistent registry.
pub(super) fn close(token: u64) {
    let removed = EDITORS.with_borrow_mut(|editors| {
        editors
            .iter()
            .position(|open| open.token == token)
            .map(|index| editors.swap_remove(index))
    });
    if let Some(open) = removed {
        open.deferred.cancel();
        open.binding.close();
        let _ = open.editor.close();
    }
}

/// Whether a size in points lies within the editor's bounds.
fn valid_size(width: u32, height: u32) -> bool {
    (MIN_EDITOR_SIZE.0..=MAX_EDITOR_SIZE.0).contains(&width)
        && (MIN_EDITOR_SIZE.1..=MAX_EDITOR_SIZE.1).contains(&height)
}

/// Stores accepted container geometry for state saving. macOS sizes are logical points.
fn publish_geometry(geometry: &EditorGeometry, width: u32, height: u32) {
    geometry.publish(
        geometry
            .snapshot()
            .acknowledged(width.cast_signed(), height.cast_signed(), 1.0),
    );
}
