//! Gestures, geometry requests, latency reports, and host menus of the editor binding, without a native window.

#![expect(unsafe_code, reason = "enters the live plugin wrapper of an in-process host")]

use super::*;
use clack_extensions::context_menu::{
    ContextMenuBuilder, ContextMenuTarget, HostContextMenu, HostContextMenuImpl, Item,
};
use clack_extensions::gui::HostGuiImpl;
use clack_plugin::events::event_types::{ParamGestureBeginEvent, ParamGestureEndEvent, ParamValueEvent};
use clack_plugin::events::io::EventBuffer;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::super::ClapPlugin;
use super::super::edits::EDIT_CAPACITY;
use crate::description::BusLayout;
use crate::test_plugin::{DIRECT_LIMITS, EDITOR_SIZES, TestPlugin};
use crate::test_schema::{GAIN, MODE, SCHEMA};

/// Number of parameters of the test plugin.
const PARAMETER_COUNT: usize = SCHEMA.parameters.len();

/// In-process Clack host keeps transport tests independent of native windows and installed plugins.
struct QueueHost;

/// Action that the host performed for the menu of a parameter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PerformedAction {
    /// Parameter of the menu.
    parameter: u32,
    /// Performed action.
    action: u32,
}

/// Main-thread side of the host, which owns its context menu.
struct HostMainThread(HostCalls);

/// Counts host entry before resize rejection without creating a native window.
#[derive(Clone, Default)]
struct HostCalls {
    /// Every extension lookup crosses the host lifetime boundary, even without a resize callback.
    extension_queries: Arc<AtomicUsize>,
    /// Live bindings reach the advertised GUI extension, which declines geometry changes.
    resize_requests: Arc<AtomicUsize>,
    /// Restarts that a changed latency asked for.
    restarts: Arc<AtomicUsize>,
    /// Menu that the host lists next.
    menu: Arc<Mutex<MenuBehavior>>,
    /// Actions that the host performed.
    performed: Arc<Mutex<Vec<PerformedAction>>>,
}

/// Menu that the host lists for a parameter.
#[derive(Clone, Copy, Default)]
enum MenuBehavior {
    /// Every kind of item, with a submenu.
    #[default]
    Complete,
    /// The end of a submenu that never started.
    Malformed,
    /// No items.
    Empty,
    /// The host fails after its first item.
    Failing,
}

impl clack_host::host::HostHandlers for QueueHost {
    type Shared<'a> = HostCalls;
    type MainThread<'a> = HostMainThread;
    type AudioProcessor<'a> = ();

    fn declare_extensions(builder: &mut clack_host::host::HostExtensions<Self>, shared: &Self::Shared<'_>) {
        shared.extension_queries.fetch_add(1, Ordering::Relaxed);
        builder.register::<HostGui>();
        builder.register::<HostContextMenu>();
    }
}

impl clack_host::host::MainThreadHandler<'_> for HostMainThread {}

impl HostContextMenuImpl for HostMainThread {
    fn populate(
        &self,
        target: ContextMenuTarget,
        builder: &mut ContextMenuBuilder,
    ) -> Result<(), clack_host::host::HostError> {
        if target != ContextMenuTarget::Param(ClapId::new(GAIN)) {
            return Err(clack_host::host::HostError::Message("test host expects the gain"));
        }
        let entry = Item::Entry {
            label: c"Show automation",
            enabled: true,
            action_id: ClapId::new(7),
        };
        let behavior = *self.0.menu.lock().expect("host menu");
        let items = match behavior {
            MenuBehavior::Complete => vec![
                entry,
                Item::Separator,
                Item::BeginSubmenu {
                    label: c"MIDI",
                    enabled: true,
                },
                Item::Title {
                    title: c"Channel 1",
                    enabled: true,
                },
                Item::CheckEntry {
                    label: c"Learn",
                    enabled: false,
                    checked: true,
                    action_id: ClapId::new(8),
                },
                Item::EndSubmenu,
            ],
            MenuBehavior::Malformed => vec![entry, Item::EndSubmenu],
            MenuBehavior::Empty => Vec::new(),
            MenuBehavior::Failing => {
                builder.add_item(&entry)?;
                return Err(clack_host::host::HostError::Message("test host fails"));
            }
        };
        for item in &items {
            if !builder.supports(item.kind()) {
                return Err(clack_host::host::HostError::Message(
                    "test host needs every kind of item",
                ));
            }
            builder.add_item(item)?;
        }
        Ok(())
    }

    fn perform(&self, target: ContextMenuTarget, action_id: ClapId) -> Result<(), clack_host::host::HostError> {
        let ContextMenuTarget::Param(parameter) = target else {
            return Err(clack_host::host::HostError::Message("test host needs a parameter"));
        };
        self.0.performed.lock().expect("host actions").push(PerformedAction {
            parameter: parameter.get(),
            action: action_id.get(),
        });
        Ok(())
    }

    fn can_popup(&self) -> bool {
        false
    }

    fn popup(&self, _: ContextMenuTarget, _: i32, _: i32, _: i32) -> Result<(), clack_host::host::HostError> {
        Err(clack_host::host::HostError::Message("test host has no popup"))
    }
}

impl HostCalls {
    /// Returns every performed action.
    fn performed(&self) -> Vec<PerformedAction> {
        self.performed.lock().expect("host actions").clone()
    }

    /// Selects the menu that the host lists next.
    fn set_menu(&self, behavior: MenuBehavior) {
        *self.menu.lock().expect("host menu") = behavior;
    }
}

impl clack_host::host::SharedHandler<'_> for HostCalls {
    fn request_restart(&self) {
        self.restarts.fetch_add(1, Ordering::Relaxed);
    }
    fn request_process(&self) {}
    fn request_callback(&self) {}
}

impl HostGuiImpl for HostCalls {
    fn resize_hints_changed(&self) {}

    fn request_resize(&self, _new_size: GuiSize) -> Result<(), clack_host::host::HostError> {
        self.resize_requests.fetch_add(1, Ordering::Relaxed);
        Err(clack_host::host::HostError::Message("test host declines resizing"))
    }

    fn request_show(&self) -> Result<(), clack_host::host::HostError> {
        Err(clack_host::host::HostError::Message("test host has no native window"))
    }

    fn request_hide(&self) -> Result<(), clack_host::host::HostError> {
        Err(clack_host::host::HostError::Message("test host has no native window"))
    }

    fn closed(&self, _was_destroyed: bool) {}
}

/// Executes the production binding with Clack-owned host lifetime and an unattached GUI.
fn with_binding(
    test: impl FnOnce(&Rc<Binding<TestPlugin>>, &MainThread<'_, TestPlugin>, &Shared<TestPlugin>, &HostCalls),
) {
    let entry = clack_host::entry::PluginEntry::load_from_clack::<SinglePluginEntry<ClapPlugin<TestPlugin>>>(
        c"plugin-queue-test",
    )
    .expect("in-process entry");
    let host = clack_host::host::HostInfo::new("Queue test", "Example", "https://example.invalid", "1")
        .expect("host metadata");
    let calls = HostCalls::default();
    let mut instance = clack_host::plugin::PluginInstance::<QueueHost>::new(
        |()| calls.clone(),
        |_| HostMainThread(calls.clone()),
        &entry,
        c"com.example.test-plugin",
        &host,
    )
    .expect("in-process plugin");
    let handle = instance.plugin_handle();
    // SAFETY: This pointer belongs to the live in-process instance on its sole host thread.
    unsafe {
        clack_plugin::extensions::wrapper::PluginWrapper::<ClapPlugin<TestPlugin>>::handle(
            handle.as_raw_ptr(),
            |plugin| {
                let main = plugin.main_thread();
                main.create(GuiConfiguration {
                    api_type: native_api(),
                    is_floating: false,
                })
                .expect("unattached GUI lifetime");
                let binding = main.gui.ui.binding.borrow().clone().expect("live binding");
                test(&binding, main, plugin.shared(), &calls);
                main.destroy();
                Ok(())
            },
        )
    }
    .expect("valid plugin wrapper");
}

/// An edit of an active plugin asks for a restart at once, and a closed binding never calls the host.
#[test]
fn edits_request_a_restart_for_another_latency() {
    with_binding(|binding, _, shared, calls| {
        let instance = &shared.instance;
        let prepared = instance
            .prepare(48_000.0, BusLayout::STEREO, true, 64)
            .expect("supported preparation");
        shared.activation.begin(prepared.latency_samples);
        let restarts = || calls.restarts.load(Ordering::Relaxed);
        binding.begin_edit(MODE);
        binding.set_value(MODE, 1.0);
        assert_eq!(restarts(), 1);
        binding.set_value(MODE, 1.0);
        assert_eq!(restarts(), 1, "the same entry needs no second restart");
        binding.end_edit(MODE);
        assert!(instance.parameters.set(MODE, 0.0));
        binding.close();
        binding.mark_dirty();
        assert_eq!(restarts(), 1);
        shared.activation.end();
    });
}

/// The host's items arrive as data, and one of them reaches the host with the parameter of its menu.
#[test]
fn a_host_menu_is_listed_as_data_and_performs_one_action() {
    with_binding(|binding, _, _, calls| {
        let items = binding.host_menu(GAIN).expect("host menu");
        let [
            HostMenuItem::Action {
                label,
                enabled: true,
                checked: false,
                action,
            },
            HostMenuItem::Separator,
            HostMenuItem::Submenu {
                label: submenu,
                enabled: true,
                items: nested,
            },
        ] = items.as_slice()
        else {
            panic!("unexpected menu {items:?}");
        };
        assert_eq!([label.as_str(), submenu.as_str()], ["Show automation", "MIDI"]);
        let [
            HostMenuItem::Title(title),
            HostMenuItem::Action {
                label: learn,
                enabled: false,
                checked: true,
                action: disabled,
            },
        ] = nested.as_slice()
        else {
            panic!("unexpected submenu {nested:?}");
        };
        assert_eq!([title.as_str(), learn.as_str()], ["Channel 1", "Learn"]);
        assert_eq!([action.item(), disabled.item()], [7, 8]);
        assert!(binding.invoke_host_menu(*action));
        let performed = [PerformedAction {
            parameter: GAIN,
            action: 7,
        }];
        assert_eq!(calls.performed(), performed);
        assert!(!binding.invoke_host_menu(*action), "a menu performs one action");
        assert_eq!(calls.performed(), performed);
    });
}

/// A failed, malformed, or empty menu and an unknown parameter are not available.
#[test]
fn unusable_host_menus_are_not_available() {
    with_binding(|binding, _, _, calls| {
        for behavior in [MenuBehavior::Malformed, MenuBehavior::Empty, MenuBehavior::Failing] {
            calls.set_menu(behavior);
            assert_eq!(binding.host_menu(GAIN), None);
        }
        calls.set_menu(MenuBehavior::Complete);
        assert_eq!(binding.host_menu(PARAMETER_COUNT as u32), None);
        assert!(binding.host_menu(GAIN).is_some());
    });
}

/// An action of an older, dismissed, or closed menu never reaches the host.
#[test]
fn ended_host_menus_perform_nothing() {
    with_binding(|binding, _, _, calls| {
        let first_action = || {
            let items = binding.host_menu(GAIN).expect("host menu");
            match items.first() {
                Some(HostMenuItem::Action { action, .. }) => *action,
                other => panic!("unexpected item {other:?}"),
            }
        };
        let older = first_action();
        let dismissed = first_action();
        assert!(!binding.invoke_host_menu(older));
        binding.dismiss_host_menu();
        assert!(!binding.invoke_host_menu(dismissed));
        let closed = first_action();
        binding.close();
        let queries = calls.extension_queries.load(Ordering::Relaxed);
        assert!(!binding.invoke_host_menu(closed));
        assert_eq!(binding.host_menu(GAIN), None);
        assert_eq!(calls.extension_queries.load(Ordering::Relaxed), queries);
        assert_eq!(calls.performed(), []);
    });
}

/// Retained bindings reject resize before extension lookup across close and destroy/recreate.
#[test]
fn retained_binding_resize_never_queries_host_after_close_or_recreate() {
    with_binding(|binding, main, _, calls| {
        // Clack keeps the host alive throughout. This checks admission, not the unsafe lifetime-erasure boundary.
        let ui = binding.ui.upgrade().expect("owning GUI state");
        let size = ui.size.get();
        let initial_queries = calls.extension_queries.load(Ordering::Relaxed);
        assert!(binding.is_open());
        assert!(!binding.request_resize(size.width, size.height));
        let live_queries = calls.extension_queries.load(Ordering::Relaxed);
        assert!(live_queries > initial_queries);
        assert_eq!(calls.resize_requests.load(Ordering::Relaxed), 1);

        binding.close();
        assert!(ui.created.get());
        assert!(!binding.is_open());
        assert!(!binding.request_resize(size.width, size.height));
        assert_eq!(calls.extension_queries.load(Ordering::Relaxed), live_queries);
        assert_eq!(calls.resize_requests.load(Ordering::Relaxed), 1);

        main.destroy();
        assert!(!binding.request_resize(size.width, size.height));
        main.create(GuiConfiguration {
            api_type: native_api(),
            is_floating: false,
        })
        .expect("recreated unattached GUI");
        let replacement = main.gui.ui.binding.borrow().clone().expect("replacement binding");
        assert!(Rc::ptr_eq(&ui, &main.gui.ui));
        assert_ne!(binding.generation, replacement.generation);
        assert!(replacement.is_open());
        assert!(!binding.is_open());
        assert!(!binding.request_resize(size.width, size.height));
        assert_eq!(calls.extension_queries.load(Ordering::Relaxed), live_queries);
        assert_eq!(calls.resize_requests.load(Ordering::Relaxed), 1);
        assert_eq!(ui.size.get(), size);
        assert_eq!(ui.pending_size.get(), None);

        assert!(!replacement.request_resize(size.width, size.height));
        assert!(calls.extension_queries.load(Ordering::Relaxed) > live_queries);
        assert_eq!(calls.resize_requests.load(Ordering::Relaxed), 2);
    });
}

/// A GUI opens with the size of the layout that its parameters select, and its hints and limits follow the layout.
#[test]
fn the_layout_decides_the_size_and_the_resize_hints() {
    with_binding(|binding, main, shared, calls| {
        let size = |width, height| GuiSize { width, height };
        let hints = || main.get_resize_hints().expect("resize hints");
        assert_eq!(main.get_size(), Some(size(1000, 764)));
        assert!(hints().can_resize_horizontally && hints().can_resize_vertically);
        main.destroy();
        assert!(shared.instance.parameters.set(MODE, 1.0));
        main.create(GuiConfiguration {
            api_type: native_api(),
            is_floating: false,
        })
        .expect("recreated unattached GUI");
        assert_eq!(main.get_size(), Some(size(1000, 640)));
        assert!(hints().can_resize_horizontally && !hints().can_resize_vertically);
        assert_eq!(main.adjust_size(size(4000, 700)), Some(size(1400, 640)));
        assert_eq!(main.adjust_size(size(1200, 600)), None);
        assert!(main.set_size(size(1200, 700)).is_err());
        assert!(main.set_size(size(1200, 640)).is_ok());
        assert_eq!(shared.instance.geometry.snapshot().native(1.0), (1200, 640));

        // The host sees a request only for a size inside the present limits.
        assert!(!binding.is_open());
        let binding = main.gui.ui.binding.borrow().clone().expect("live binding");
        assert!(!binding.request_resize(1200, 700));
        assert_eq!(calls.resize_requests.load(Ordering::Relaxed), 0);
        shared.instance.geometry.set_limits(EDITOR_SIZES.limits());
        assert!(!binding.request_resize(1200, 700));
        assert_eq!(calls.resize_requests.load(Ordering::Relaxed), 1);
        shared.instance.geometry.set_limits(DIRECT_LIMITS);
        assert_eq!(main.get_size(), Some(size(1200, 640)));
    });
}

/// Saturation folds each parameter's newest editor value, which reaches the host just before its gesture end.
/// No open gesture loses its end slot, and no accepted sound change goes unreported.
#[test]
fn saturation_folds_the_newest_value_before_every_reserved_gesture_end() {
    with_binding(|binding, _, shared, _| {
        let parameters = &shared.instance.parameters;
        let admission_limit = binding.edits.admission_limit;
        for id in 0..PARAMETER_COUNT as u32 {
            binding.begin_edit(id);
        }
        assert_eq!(binding.gestures.get().count_ones() as usize, PARAMETER_COUNT);
        for _ in PARAMETER_COUNT..admission_limit {
            assert!(binding.publish_value(parameters, 0, 0.25));
        }
        assert_eq!(binding.edits.queue.len(), admission_limit);
        for id in 0..PARAMETER_COUNT as u32 {
            assert!(binding.publish_value(parameters, id, 0.6));
            assert!(binding.publish_value(parameters, id, 0.75));
            binding.begin_edit(id);
        }
        assert_eq!(binding.edits.queue.len(), admission_limit);
        for id in 0..PARAMETER_COUNT as u32 {
            let spec = SCHEMA.parameter(id).expect("stable id");
            assert_eq!(parameters.get(id), Some(spec.snap_normalized(0.75)));
        }
        binding.close();
        assert_eq!(binding.gestures.get(), 0);
        assert_eq!(binding.edits.queue.len(), EDIT_CAPACITY);
        binding.close();
        let mut output = EventBuffer::new();
        binding
            .edits
            .flush(&mut OutputEvents::from_buffer(&mut output), parameters);
        let input = InputEvents::from_buffer(&output);
        assert_eq!(input.len() as usize, EDIT_CAPACITY);
        for id in 0..PARAMETER_COUNT as u32 {
            let begin = input
                .get(id)
                .expect("gesture begin")
                .as_event::<ParamGestureBeginEvent>()
                .expect("begin precedes values");
            assert_eq!(begin.param_id(), Some(ClapId::new(id)));
            let spec = SCHEMA.parameter(id).expect("stable id");
            let folded = input
                .get(admission_limit as u32 + 2 * id)
                .expect("folded value")
                .as_event::<ParamValueEvent>()
                .expect("the folded value precedes its gesture end");
            assert_eq!(folded.param_id(), Some(ClapId::new(id)));
            assert_eq!(folded.value(), spec.normalized_to_plain(spec.snap_normalized(0.75)));
            let end = input
                .get(admission_limit as u32 + 2 * id + 1)
                .expect("reserved gesture end")
                .as_event::<ParamGestureEndEvent>()
                .expect("end follows its folded value");
            assert_eq!(end.param_id(), Some(ClapId::new(id)));
        }
        assert!(binding.edits.queue.is_empty());
        assert!(binding.edits.retry.is_empty());
    });
}

/// A value queued after the queue frees up supersedes an older folded value, so the host ends at the newest one.
#[test]
fn a_queued_value_supersedes_an_older_folded_value() {
    with_binding(|binding, _, shared, _| {
        let parameters = &shared.instance.parameters;
        binding.begin_edit(0);
        binding.edits.fold(0, 6.0, parameters.restore_generation());
        binding.set_value(0, 0.25);
        let mut output = EventBuffer::new();
        binding
            .edits
            .flush(&mut OutputEvents::from_buffer(&mut output), parameters);
        let input = InputEvents::from_buffer(&output);
        let last = input
            .get(input.len() - 1)
            .expect("queued value")
            .as_event::<ParamValueEvent>()
            .expect("the newest value is last");
        let spec = SCHEMA.parameter(0).expect("gain");
        assert_eq!(last.value(), spec.normalized_to_plain(spec.snap_normalized(0.25)));
    });
}

/// An edit under saturation changes the sound and reaches the host once the queue drains.
#[test]
fn a_saturated_edit_changes_the_sound_and_follows_the_drained_queue() {
    with_binding(|binding, _, shared, _| {
        let parameters = &shared.instance.parameters;
        binding.begin_edit(0);
        while binding.edits.queue.len() < binding.edits.admission_limit {
            assert!(binding.publish_value(parameters, 0, 0.25));
        }
        assert!(binding.publish_value(parameters, 0, 0.75));
        assert_eq!(parameters.get(0), Some(0.75));
        assert_eq!(binding.edits.queue.len(), binding.edits.admission_limit);
        let mut output = EventBuffer::new();
        binding
            .edits
            .flush(&mut OutputEvents::from_buffer(&mut output), parameters);
        let input = InputEvents::from_buffer(&output);
        let last = input
            .get(input.len() - 1)
            .expect("folded value")
            .as_event::<ParamValueEvent>()
            .expect("the folded value follows the drained queue");
        let spec = SCHEMA.parameter(0).expect("gain");
        assert_eq!(last.value(), spec.normalized_to_plain(0.75));
        binding.end_edit(0);
        assert_eq!(binding.gestures.get(), 0);
    });
}
