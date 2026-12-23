//! COM lifetime, reference-count reentry, and dirty state of an unattached view and its host binding.

#![expect(
    unsafe_code,
    reason = "tests live bounded host COM interfaces and reference-count callbacks"
)]

use vst3::Steinberg::Vst::{
    IComponentHandler2Trait, IComponentHandlerTrait, IComponentHandlerVtbl, IEditControllerTrait as _,
};
use vst3::Steinberg::{FUnknown, FUnknownVtbl, TUID};

use super::*;
use crate::runtime::Instance;
use crate::test_plugin::TestPlugin;
use crate::test_schema::GAIN;

const REFERENCE_VTABLE: IComponentHandlerVtbl = IComponentHandlerVtbl {
    base: FUnknownVtbl {
        queryInterface: reference_query,
        addRef: reference_add,
        release: reference_release,
    },
    beginEdit: reference_edit,
    performEdit: reference_perform,
    endEdit: reference_edit,
    restartComponent: reference_restart,
};

/// Component of the test plugin.
type Component = super::Component<TestPlugin>;

/// A real frame synchronously reenters view removal while the binding's host callback guard is active.
struct RemovalFrame(Rc<Cell<Option<tresult>>>);

/// Host that only counts dirty notifications.
struct DirtyHandler(Rc<Cell<usize>>);

/// A live raw ABI fixture owns its storage in the test, so callbacks can observe locks without blocking or panicking.
#[repr(C)]
struct ReferenceHandler {
    interface: IComponentHandler,
    component: Rc<Component>,
    references: Cell<u32>,
    added: Cell<usize>,
    blocked: Cell<bool>,
}

impl Class for RemovalFrame {
    type Interfaces = (IPlugFrame,);
}

impl vst3::Steinberg::IPlugFrameTrait for RemovalFrame {
    unsafe fn resizeView(&self, view: *mut IPlugView, _: *mut ViewRect) -> tresult {
        // SAFETY: the binding passes the live owner-thread view retained by the test throughout this callback.
        let view = unsafe { ComRef::from_raw(view) }.expect("live reentrant view");
        // SAFETY: reentrant removal uses the same live interface and lets its platform admission rule decide.
        self.0.set(Some(unsafe { view.removed() }));
        kResultOk
    }
}

impl Class for DirtyHandler {
    type Interfaces = (IComponentHandler, IComponentHandler2);
}

impl IComponentHandlerTrait for DirtyHandler {
    unsafe fn beginEdit(&self, _: u32) -> tresult {
        kResultOk
    }

    unsafe fn performEdit(&self, _: u32, _: f64) -> tresult {
        kResultOk
    }

    unsafe fn endEdit(&self, _: u32) -> tresult {
        kResultOk
    }

    unsafe fn restartComponent(&self, _: i32) -> tresult {
        kResultOk
    }
}

impl IComponentHandler2Trait for DirtyHandler {
    unsafe fn setDirty(&self, state: TBool) -> tresult {
        assert_eq!(state, 1);
        self.0.set(self.0.get() + 1);
        kResultOk
    }

    unsafe fn requestOpenEditor(&self, _: FIDString) -> tresult {
        kResultFalse
    }

    unsafe fn startGroupEdit(&self) -> tresult {
        kResultOk
    }

    unsafe fn finishGroupEdit(&self) -> tresult {
        kResultOk
    }
}

impl ReferenceHandler {
    /// Tests reentry only after a nonblocking lock probe, making even the regressed implementation timeout-proof.
    fn reenter(&self) {
        if self.component.handler.try_lock().is_err() {
            self.blocked.set(true);
            return;
        }
        // SAFETY: this live component accepts a null handler and the lock probe above retained no guard.
        unsafe { self.component.setComponentHandler(std::ptr::null_mut()) };
    }
}

/// Builds production view ownership without a native child, GPU, or running application event loop.
pub(super) fn unattached_view() -> PlugView<TestPlugin> {
    let instance = Instance::<TestPlugin>::new();
    let logical = instance.geometry.snapshot();
    let handler = HandlerSlot::default();
    PlugView {
        updates: UiOwner::new(ViewUpdates::<TestPlugin>::new()),
        frame: UiOwner::new(Rc::new(RefCell::new(None))),
        interface: UiOwner::new(Rc::new(Cell::new(std::ptr::null_mut()))),
        owner: thread::current().id(),
        dimensions: Cell::new(logical.native(1.0)),
        logical: Cell::new(logical),
        geometry: Arc::clone(&instance.geometry),
        scale: Cell::new(1.0),
        host_sized: Cell::new(false),
        parameters: instance.parameters,
        shared: instance.shared,
        latency_notifications: LatencyNotifications::new(instance.timing, Arc::clone(&handler)),
        handler,
    }
}

#[test]
fn owner_thread_final_release_clears_interface_and_drops_ui_ownership() {
    let wrapper = ComWrapper::new(unattached_view());
    let updates = Rc::downgrade(&wrapper.updates);
    let frame = Rc::downgrade(&wrapper.frame);
    let interface = Rc::clone(&wrapper.interface);
    let view = wrapper.to_com_ptr::<IPlugView>().expect("view interface");
    wrapper.interface.set(view.as_ptr());
    drop(wrapper);
    drop(view);
    assert!(updates.upgrade().is_none());
    assert!(frame.upgrade().is_none());
    assert!(interface.get().is_null());
    assert_eq!(Rc::strong_count(&interface), 1);
}

#[test]
fn off_thread_final_release_leaks_every_ui_owner_without_touching_the_interface() {
    let wrapper = ComWrapper::new(unattached_view());
    let updates = Rc::downgrade(&wrapper.updates);
    let frame = Rc::downgrade(&wrapper.frame);
    let interface = Rc::downgrade(&wrapper.interface);
    let view = wrapper.to_com_ptr::<IPlugView>().expect("view interface");
    wrapper.interface.set(view.as_ptr());
    // Only the foreign ABI pointer crosses threads. No Send implementation exposes the UI-owned Rust resources.
    let address = view.into_raw().expose_provenance();
    drop(wrapper);
    thread::spawn(move || {
        let pointer = std::ptr::with_exposed_provenance_mut::<IPlugView>(address);
        // SAFETY: the test transfers its sole live COM reference into this deliberately invalid host release.
        // No owner-thread access occurs until this thread has joined, and the view must leak its UI resources.
        let view = unsafe { ComPtr::from_raw(pointer) }.expect("transferred view reference");
        drop(view);
    })
    .join()
    .expect("off-thread host release returns");
    assert_eq!(updates.strong_count(), 1);
    assert_eq!(frame.strong_count(), 1);
    assert_eq!(interface.strong_count(), 1);
    assert_eq!(
        interface
            .upgrade()
            .expect("leaked interface owner")
            .get()
            .expose_provenance(),
        address
    );
}

#[test]
fn final_release_during_host_callback_drops_removed_ui_ownership() {
    let wrapper = ComWrapper::new(unattached_view());
    wrapper.updates.active.set(true);
    let updates = Rc::downgrade(&wrapper.updates);
    let frame = Rc::downgrade(&wrapper.frame);
    let interface = Rc::clone(&wrapper.interface);
    let call = wrapper.updates.host_call();
    let view = wrapper.to_com_ptr::<IPlugView>().expect("view interface");
    wrapper.interface.set(view.as_ptr());
    // SAFETY: this live owner-thread view accepts synchronous removal inside its guarded host callback.
    assert_eq!(unsafe { view.removed() }, kResultOk);
    drop(wrapper);
    drop(view);
    assert!(!updates.upgrade().expect("callback retains update owner").active.get());
    assert!(frame.upgrade().is_none());
    assert!(interface.get().is_null());
    assert_eq!(Rc::strong_count(&interface), 1);
    drop(call);
    assert!(updates.upgrade().is_none());
}

#[test]
fn reentrant_removal_keeps_ui_owners_live_until_the_host_callback_returns() {
    let wrapper = ComWrapper::new(unattached_view());
    let updates = Rc::downgrade(&wrapper.updates);
    let frame = Rc::downgrade(&wrapper.frame);
    let interface = Rc::downgrade(&wrapper.interface);
    let view = wrapper.to_com_ptr::<IPlugView>().expect("view interface");
    wrapper.interface.set(view.as_ptr());
    wrapper.updates.active.set(true);
    let removal = Rc::new(Cell::new(None));
    let host = ComWrapper::new(RemovalFrame(Rc::clone(&removal)));
    *wrapper.frame.borrow_mut() = Some(Rc::new(host.to_com_ptr::<IPlugFrame>().expect("frame interface")));
    drop(host);
    let binding = Binding::<TestPlugin> {
        parameters: Arc::clone(&wrapper.parameters),
        handler: Arc::clone(&wrapper.handler),
        latency_notifications: Arc::clone(&wrapper.latency_notifications),
        frame: Rc::clone(&wrapper.frame),
        interface: Rc::clone(&wrapper.interface),
        geometry: Arc::clone(&wrapper.geometry),
        updates: Rc::downgrade(&wrapper.updates),
        gestures: Cell::new(0),
        host_menu: ListedHostMenu::default(),
    };
    assert!(!binding.request_resize(1200, 900));
    assert_eq!(removal.get(), Some(kResultOk));
    assert!(!wrapper.updates.active.get());
    assert!(updates.upgrade().is_some());
    assert_eq!(wrapper.interface.get(), view.as_ptr());
    // SAFETY: the host callback has returned, so both platforms accept removal on this live UI-owned view.
    assert_eq!(unsafe { view.removed() }, kResultOk);
    drop(binding);
    drop(wrapper);
    drop(view);
    assert!(updates.upgrade().is_none());
    assert!(frame.upgrade().is_none());
    assert!(interface.upgrade().is_none());
}

/// An accepted new size marks the project dirty once, while echoed and refused sizes do not.
#[test]
fn accepted_changed_geometry_dirties_once_and_invalid_or_echoed_geometry_does_not() {
    let component = Component::new();
    let dirty = Rc::new(Cell::new(0));
    let handler = ComWrapper::new(DirtyHandler(Rc::clone(&dirty)))
        .to_com_ptr::<IComponentHandler>()
        .expect("host handler");
    // SAFETY: handler installation retains this live host interface outside every plugin mutex.
    assert_eq!(unsafe { component.setComponentHandler(handler.as_ptr()) }, kResultOk);
    // SAFETY: creation transfers an owned view reference on its UI owner thread.
    let view = unsafe { ComPtr::from_raw(component.createView(c"editor".as_ptr())) }.expect("view");
    let mut size = ViewRect {
        left: 0,
        top: 0,
        right: 1200,
        bottom: 900,
    };
    // SAFETY: the owner-thread view and writable rectangle remain live throughout these calls.
    unsafe {
        assert_eq!(view.onSize(&raw mut size), kResultOk);
        assert_eq!(dirty.get(), 1);
        assert_eq!(view.onSize(&raw mut size), kResultOk);
        size.right = 1;
        assert_eq!(view.onSize(&raw mut size), kResultFalse);
    }
    assert_eq!(dirty.get(), 1);
}

/// Borrows the fixture whose ABI interface is its first repr(C) field, valid for the entire test.
unsafe fn reference_handler<'a>(this: *mut FUnknown) -> &'a ReferenceHandler {
    // SAFETY: only the statically installed fixture vtable calls this with its first interface address.
    unsafe { &*this.cast::<ReferenceHandler>() }
}

/// Rejects unsupported interface queries without retaining or exposing another fixture interface.
unsafe extern "system" fn reference_query(_: *mut FUnknown, _: *const TUID, output: *mut *mut c_void) -> tresult {
    if !output.is_null() {
        // SAFETY: queryInterface provides a writable output slot.
        unsafe { output.write(std::ptr::null_mut()) };
    }
    kResultFalse
}
/// Counts a host retain and probes reentrant handler replacement without holding plugin locks.
unsafe extern "system" fn reference_add(this: *mut FUnknown) -> u32 {
    // SAFETY: this interface belongs to the live raw fixture.
    let host = unsafe { reference_handler(this) };
    host.references.set(host.references.get() + 1);
    host.added.set(host.added.get() + 1);
    host.reenter();
    host.references.get()
}
/// Balances a host retain and probes replacement while the test still owns the fixture storage.
unsafe extern "system" fn reference_release(this: *mut FUnknown) -> u32 {
    // SAFETY: this interface belongs to the live raw fixture.
    let host = unsafe { reference_handler(this) };
    host.references.set(host.references.get() - 1);
    host.reenter();
    host.references.get()
}
/// Accepts balanced gesture boundaries without affecting the reference-count reentry scenario.
unsafe extern "system" fn reference_edit(_: *mut IComponentHandler, _: u32) -> tresult {
    kResultOk
}
/// Accepts parameter updates while keeping the fixture focused on reference-count callbacks.
unsafe extern "system" fn reference_perform(_: *mut IComponentHandler, _: u32, _: f64) -> tresult {
    kResultOk
}
/// Accepts restart requests without introducing unrelated host behavior into the fixture.
unsafe extern "system" fn reference_restart(_: *mut IComponentHandler, _: i32) -> tresult {
    kResultOk
}

#[test]
fn handler_addref_and_release_reentry_never_execute_under_the_handler_mutex() {
    let component = Rc::new(Component::new());
    let mut host = ReferenceHandler {
        interface: IComponentHandler {
            vtbl: &REFERENCE_VTABLE,
        },
        component: Rc::clone(&component),
        references: Cell::new(1),
        added: Cell::new(0),
        blocked: Cell::new(false),
    };
    // SAFETY: storage remains live until every plugin-held reference below is explicitly released.
    let result = unsafe { component.setComponentHandler(&raw mut host.interface) };
    assert_eq!(result, kResultOk);
    let updates = ViewUpdates::<TestPlugin>::new();
    updates.active.set(true);
    let binding = Binding::<TestPlugin> {
        parameters: Arc::clone(&component.parameters),
        handler: Arc::clone(&component.handler),
        latency_notifications: Arc::clone(&component.latency_notifications),
        frame: Rc::new(RefCell::new(None)),
        interface: Rc::new(Cell::new(std::ptr::null_mut())),
        geometry: Arc::clone(&component.geometry),
        updates: Rc::downgrade(&updates),
        gestures: Cell::new(0),
        host_menu: ListedHostMenu::default(),
    };
    let added = host.added.get();
    binding.begin_edit(GAIN);
    binding.set_value(GAIN, 0.25);
    binding.end_edit(GAIN);
    binding.mark_dirty();
    let retained = binding.handler().expect("retained host");
    assert_eq!(
        host.added.get(),
        added,
        "sharing an existing COM owner calls no host AddRef"
    );
    // SAFETY: clearing the handler leaves retained as its last plugin-owned reference, released on this same UI thread.
    unsafe { component.setComponentHandler(std::ptr::null_mut()) };
    drop(retained);
    assert!(
        !host.blocked.get(),
        "host reference-count code entered while the mutex was locked"
    );
    assert_eq!(host.references.get(), 1);
}
