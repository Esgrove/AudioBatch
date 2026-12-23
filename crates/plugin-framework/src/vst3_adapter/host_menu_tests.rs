//! Listing and invoking the context menu of a VST3 host through the binding of a live unattached view.

#![expect(unsafe_code, reason = "implements the host's COM menu and passes live interfaces")]

use vst3::Steinberg::Vst::{
    IComponentHandler3, IComponentHandler3Trait, IComponentHandlerTrait, IContextMenu, IContextMenuItem,
    IContextMenuTarget, IContextMenuTargetTrait, IContextMenuTrait, ParamID,
};

use super::view_tests::unattached_view;
use super::*;
use crate::test_plugin::TestPlugin;
use crate::test_schema::{GAIN, SCHEMA};

/// Separator flag of `IContextMenuItem`.
const SEPARATOR: i32 = 1;
/// Disabled flag of `IContextMenuItem`.
const DISABLED: i32 = 2;
/// Check mark flag of `IContextMenuItem`.
const CHECKED: i32 = 4;
/// Flags that start a submenu, which contain the disabled flag.
const GROUP_START: i32 = 10;
/// Flags that end a submenu, which contain the separator flag.
const GROUP_END: i32 = 17;

/// One item that the host offers, with its position as the tag.
#[derive(Clone, Copy)]
struct Row {
    /// Name of the item.
    name: &'static str,
    /// Flags of the item.
    flags: i32,
    /// Whether the item has a receiver.
    has_target: bool,
}

/// What the host saw and offers next.
#[derive(Default)]
struct HostEvidence {
    /// Items of the next menu, or `None` for a host that refuses to create one.
    rows: RefCell<Option<Vec<Row>>>,
    /// Parameters that a menu was created for.
    parameters: RefCell<Vec<ParamID>>,
    /// Views that a menu was created for.
    views: RefCell<Vec<*mut IPlugView>>,
    /// Tags of the executed items.
    executed: RefCell<Vec<i32>>,
    /// Menus that are alive.
    live_menus: Cell<usize>,
    /// View that the next executed item removes, as a host does that closes the editor.
    removes: RefCell<Option<ComPtr<IPlugView>>>,
}

/// Host with the extended component handler.
struct MenuHandler(Rc<HostEvidence>);

/// Host without the extended component handler.
struct PlainHandler;

/// Menu of the host.
struct Menu {
    /// Items in order.
    rows: Vec<Row>,
    /// Receiver of the items that have one.
    target: ComPtr<IContextMenuTarget>,
    /// Counts this menu while it is alive.
    evidence: Rc<HostEvidence>,
}

/// Receiver of the executed items.
struct Target(Rc<HostEvidence>);

/// Live view with a binding and the evidence of its host.
struct Fixture {
    /// Production view without a native window.
    wrapper: ComWrapper<PlugView<TestPlugin>>,
    /// Host reference of the view.
    view: ComPtr<IPlugView>,
    /// Binding under test.
    binding: Binding<TestPlugin>,
    /// What the host saw.
    evidence: Rc<HostEvidence>,
}

impl Row {
    /// Describes an item with a receiver.
    const fn new(name: &'static str, flags: i32) -> Self {
        Self {
            name,
            flags,
            has_target: true,
        }
    }
}

impl Class for MenuHandler {
    type Interfaces = (IComponentHandler, IComponentHandler3);
}

impl Class for PlainHandler {
    type Interfaces = (IComponentHandler,);
}

impl Fixture {
    /// Connects an active view to a host that offers `rows`.
    fn new(rows: &[Row]) -> Self {
        let evidence = Rc::new(HostEvidence::default());
        *evidence.rows.borrow_mut() = Some(rows.to_vec());
        let handler = ComWrapper::new(MenuHandler(Rc::clone(&evidence)))
            .to_com_ptr::<IComponentHandler>()
            .expect("host handler");
        Self::with_handler(handler, evidence)
    }

    /// Connects an active view to a handler.
    fn with_handler(handler: ComPtr<IComponentHandler>, evidence: Rc<HostEvidence>) -> Self {
        let wrapper = ComWrapper::new(unattached_view());
        let view = wrapper.to_com_ptr::<IPlugView>().expect("view interface");
        wrapper.interface.set(view.as_ptr());
        wrapper.updates.active.set(true);
        *wrapper.handler.lock().expect("handler lock") = Some(Arc::new(handler));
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
        Self {
            wrapper,
            view,
            binding,
            evidence,
        }
    }

    /// Lists the menu of the gain and returns the action of its first item.
    fn first_action(&self) -> HostMenuAction {
        let items = self.binding.host_menu(GAIN).expect("host menu");
        match items.first() {
            Some(HostMenuItem::Action { action, .. }) => *action,
            other => panic!("unexpected item {other:?}"),
        }
    }
}

/// Accepts the gestures and restarts of a handler that this test does not look at.
macro_rules! ignore_edits {
    ($handler:ty) => {
        impl IComponentHandlerTrait for $handler {
            unsafe fn beginEdit(&self, _: ParamID) -> tresult {
                kResultOk
            }
            unsafe fn performEdit(&self, _: ParamID, _: f64) -> tresult {
                kResultOk
            }
            unsafe fn endEdit(&self, _: ParamID) -> tresult {
                kResultOk
            }
            unsafe fn restartComponent(&self, _: i32) -> tresult {
                kResultOk
            }
        }
    };
}

ignore_edits!(MenuHandler);
ignore_edits!(PlainHandler);

impl IComponentHandler3Trait for MenuHandler {
    unsafe fn createContextMenu(&self, view: *mut IPlugView, id: *const ParamID) -> *mut IContextMenu {
        // SAFETY: the binding passes a readable parameter id.
        self.0.parameters.borrow_mut().push(unsafe { id.read() });
        self.0.views.borrow_mut().push(view);
        let Some(rows) = self.0.rows.borrow().clone() else {
            return std::ptr::null_mut();
        };
        self.0.live_menus.set(self.0.live_menus.get() + 1);
        let target = ComWrapper::new(Target(Rc::clone(&self.0)))
            .to_com_ptr::<IContextMenuTarget>()
            .expect("target interface");
        ComWrapper::new(Menu {
            rows,
            target,
            evidence: Rc::clone(&self.0),
        })
        .to_com_ptr::<IContextMenu>()
        .expect("menu interface")
        .into_raw()
    }
}

impl Class for Menu {
    type Interfaces = (IContextMenu,);
}

impl Drop for Menu {
    fn drop(&mut self) {
        self.evidence.live_menus.set(self.evidence.live_menus.get() - 1);
    }
}

impl IContextMenuTrait for Menu {
    unsafe fn getItemCount(&self) -> i32 {
        i32::try_from(self.rows.len()).expect("small menu")
    }

    unsafe fn getItem(&self, index: i32, item: *mut IContextMenuItem, target: *mut *mut IContextMenuTarget) -> tresult {
        let Some(row) = usize::try_from(index).ok().and_then(|index| self.rows.get(index)) else {
            return kInvalidArgument;
        };
        let mut name = [0; 128];
        for (unit, text) in name.iter_mut().zip(row.name.encode_utf16()) {
            *unit = text;
        }
        // SAFETY: the binding passes writable outputs, and the menu keeps its target alive.
        unsafe {
            item.write(IContextMenuItem {
                name,
                tag: 100 + index,
                flags: row.flags,
            });
            target.write(if row.has_target {
                self.target.as_ptr()
            } else {
                std::ptr::null_mut()
            });
        }
        kResultOk
    }

    unsafe fn addItem(&self, _: *const IContextMenuItem, _: *mut IContextMenuTarget) -> tresult {
        kResultFalse
    }

    unsafe fn removeItem(&self, _: *const IContextMenuItem, _: *mut IContextMenuTarget) -> tresult {
        kResultFalse
    }

    unsafe fn popup(&self, _: i32, _: i32) -> tresult {
        kResultFalse
    }
}

impl Class for Target {
    type Interfaces = (IContextMenuTarget,);
}

impl IContextMenuTargetTrait for Target {
    unsafe fn executeMenuItem(&self, tag: i32) -> tresult {
        assert_eq!(self.0.live_menus.get(), 1, "the menu outlives its command");
        self.0.executed.borrow_mut().push(tag);
        if let Some(view) = self.0.removes.take() {
            // SAFETY: the test retains the view, and this is its interface thread.
            unsafe { view.removed() };
        }
        kResultOk
    }
}

/// The items arrive as data with their nesting, and a command reaches its receiver once with its own tag.
#[test]
fn a_host_menu_is_listed_as_data_and_executes_one_item() {
    let fixture = Fixture::new(&[
        Row::new("Näytä automaatio", 0),
        Row::new("", SEPARATOR),
        Row::new("MIDI", GROUP_START),
        Row::new("Learn", CHECKED),
        Row::new("Forget", DISABLED),
        Row::new("", GROUP_END),
        Row {
            has_target: false,
            ..Row::new("Unassigned", 0)
        },
    ]);
    let items = fixture.binding.host_menu(GAIN).expect("host menu");
    assert_eq!(*fixture.evidence.parameters.borrow(), [GAIN]);
    assert_eq!(*fixture.evidence.views.borrow(), [fixture.view.as_ptr()]);
    let row = |item, label: &str, enabled, checked| HostMenuItem::Action {
        label: label.into(),
        enabled,
        checked,
        action: HostMenuAction::new(1, item),
    };
    assert_eq!(
        items,
        [
            row(0, "Näytä automaatio", true, false),
            HostMenuItem::Separator,
            HostMenuItem::Submenu {
                label: "MIDI".into(),
                enabled: true,
                items: vec![row(3, "Learn", true, true), row(4, "Forget", false, false)],
            },
            row(6, "Unassigned", false, false),
        ]
    );
    let learn = HostMenuAction::new(1, 3);
    assert_eq!(fixture.evidence.live_menus.get(), 1);
    assert!(fixture.binding.invoke_host_menu(learn));
    assert_eq!(*fixture.evidence.executed.borrow(), [103]);
    assert_eq!(
        fixture.evidence.live_menus.get(),
        0,
        "the menu is released after its command"
    );
    assert!(!fixture.binding.invoke_host_menu(learn));
    assert_eq!(*fixture.evidence.executed.borrow(), [103]);
    assert!(fixture.binding.host_menu(GAIN).is_some());
    assert!(
        !fixture.binding.invoke_host_menu(HostMenuAction::new(2, 6)),
        "an item without a receiver does nothing"
    );
    assert_eq!(fixture.evidence.live_menus.get(), 0);
}

/// A refused, empty, or malformed menu, an unknown parameter, and a host without the interface offer nothing.
#[test]
fn unusable_host_menus_are_not_available_and_not_kept() {
    let fixture = Fixture::new(&[]);
    assert_eq!(fixture.binding.host_menu(GAIN), None);
    for rows in [
        vec![Row::new("Item", 0), Row::new("", GROUP_END)],
        vec![Row::new("Open", GROUP_START), Row::new("Item", 0)],
    ] {
        *fixture.evidence.rows.borrow_mut() = Some(rows);
        assert_eq!(fixture.binding.host_menu(GAIN), None);
    }
    *fixture.evidence.rows.borrow_mut() = None;
    assert_eq!(fixture.binding.host_menu(GAIN), None);
    let asked = fixture.evidence.parameters.borrow().len();
    assert_eq!(fixture.binding.host_menu(SCHEMA.parameters.len() as u32), None);
    assert_eq!(fixture.evidence.parameters.borrow().len(), asked);
    assert_eq!(fixture.evidence.live_menus.get(), 0);

    let plain = ComWrapper::new(PlainHandler)
        .to_com_ptr::<IComponentHandler>()
        .expect("plain handler");
    let fixture = Fixture::with_handler(plain, Rc::new(HostEvidence::default()));
    assert_eq!(fixture.binding.host_menu(GAIN), None);
}

/// Another listing, a dismissal, and the end of the editor each release the menu and end its actions.
#[test]
fn ended_host_menus_are_released_and_execute_nothing() {
    let fixture = Fixture::new(&[Row::new("Item", 0)]);
    let older = fixture.first_action();
    let dismissed = fixture.first_action();
    assert_eq!(fixture.evidence.live_menus.get(), 1);
    assert!(!fixture.binding.invoke_host_menu(older));
    fixture.binding.dismiss_host_menu();
    assert_eq!(fixture.evidence.live_menus.get(), 0);
    assert!(!fixture.binding.invoke_host_menu(dismissed));
    let closed = fixture.first_action();
    fixture.binding.close();
    assert_eq!(fixture.evidence.live_menus.get(), 0);
    assert!(!fixture.binding.invoke_host_menu(closed));
    fixture.wrapper.updates.active.set(false);
    assert_eq!(fixture.binding.host_menu(GAIN), None);
    assert_eq!(*fixture.evidence.executed.borrow(), [0; 0]);
}

/// A command may close the editor before it returns, after which the binding offers nothing.
#[test]
fn a_command_may_remove_the_view() {
    let fixture = Fixture::new(&[Row::new("Close", 0)]);
    let action = fixture.first_action();
    *fixture.evidence.removes.borrow_mut() = Some(fixture.view.clone());
    assert!(fixture.binding.invoke_host_menu(action));
    assert_eq!(*fixture.evidence.executed.borrow(), [100]);
    assert_eq!(fixture.binding.host_menu(GAIN), None);
    assert_eq!(fixture.evidence.live_menus.get(), 0);
}
