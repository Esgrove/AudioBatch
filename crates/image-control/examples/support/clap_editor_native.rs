//! Main-thread `AppKit` parent and native-child assertions for the actual packaged CLAP Iced editor.

#![expect(
    unsafe_code,
    reason = "`AppKit` construction, bounded event dispatch, and the retained NSView-to-CLAP parent boundary"
)]

use std::cell::RefCell;
use std::path::Path;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use clack_extensions::gui::{GuiApiType, GuiConfiguration, GuiSize, PluginGui, Window};
use objc2::{DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSEvent, NSEventMask, NSEventModifierFlags,
    NSEventType, NSResponder, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSObject, NSPoint, NSRect, NSSize, NSString};

#[path = "display_frames.rs"]
mod display_frames;
#[path = "clap_editor_host.rs"]
mod host;

/// Covers loading, native attachment, event delivery, worker joins, and plugin/library destruction.
const PROCESS_TIMEOUT: Duration = Duration::from_secs(60);
/// Native state must become observable within this bounded event interval.
const EVENT_TIMEOUT: Duration = Duration::from_secs(5);
/// Flushes native teardown and pending timer work after each explicit lifecycle boundary.
const SETTLE_TIME: Duration = Duration::from_millis(120);
/// Ordinary direct CLAP hosts must receive an embedded Cocoa child, not a floating window.
const CONFIGURATION: GuiConfiguration<'static> = GuiConfiguration {
    api_type: GuiApiType::COCOA,
    is_floating: false,
};

/// Virtual key code of Space, which hosts use for transport.
const SPACE_KEY_CODE: u16 = 49;
/// Virtual key code of Z, the editor's Cmd+Z undo shortcut.
const Z_KEY_CODE: u16 = 6;
/// Virtual key code of Tab, which moves editor focus to the next control.
const TAB_KEY_CODE: u16 = 48;
/// Virtual key code of the digit 1, typed into the focused numeric field.
const DIGIT_ONE_KEY_CODE: u16 = 18;
/// Center of the header Output value field, from the parent's right and top edges.
/// The field is the last 70 points of the header row, inside its 8-point margin.
const OUTPUT_FIELD_POINT: (f64, f64) = (43.0, 22.0);

/// A key message that reached the host parent view through the responder chain.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ReceivedKey {
    /// Virtual key code of the native event.
    key_code: u16,
    /// Key down rather than key up.
    pressed: bool,
}

define_class!(
    // SAFETY: `NSView` has no subclassing requirements, and the view does not implement `Drop`.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ImageControlKeyRecordingParentView"]
    #[ivars = RefCell<Vec<ReceivedKey>>]
    /// Host parent view that records the keys the embedded editor passes up the responder chain.
    struct RecordingView;

    impl RecordingView {
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            self.record(event, true);
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            self.record(event, false);
        }
    }
);

/// Private application belongs to this executable and stays on `AppKit`'s real main thread.
struct Application(Retained<NSApplication>);

/// Bounded process guard remains armed until every native and plugin resource has been retired.
struct Watchdog {
    /// Normal completion, including ordinary errors, cancels the fatal timeout.
    finished: mpsc::Sender<()>,
    /// Joined only after native resources have been released.
    worker: Option<JoinHandle<()>>,
}

/// Host-owned `AppKit` parent outlives every CLAP GUI lifetime, including error teardown.
struct Parent {
    /// Retained native window never transfers ownership to the plugin.
    window: Retained<NSWindow>,
    /// Stable direct parent used for native child identity, visibility, and detachment assertions.
    view: Retained<NSView>,
    /// The same parent view, recording the keys that the editor passes on to the host.
    recorder: Retained<RecordingView>,
}

/// Guard destroys the GUI before its borrowed native parent or owning Clack instance can be released.
struct Editor<'a> {
    /// Mutable instance borrow keeps all plugin calls on this single native owner thread.
    instance: &'a mut host::Instance,
    /// Extension remains valid through the borrowed instance's owned dynamic entry.
    gui: PluginGui,
    /// Borrowed parent enforces the native handle lifetime required by CLAP `set_parent`.
    parent: &'a Parent,
    /// Successful create is paired with destroy even when an assertion fails during attachment.
    created: bool,
}

impl RecordingView {
    /// Creates an empty recording view with the given frame on the main thread.
    fn create(marker: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let view = Self::alloc(marker).set_ivars(RefCell::new(Vec::new()));
        // SAFETY: `initWithFrame:` is the designated `NSView` initializer, and the ivars are set above.
        unsafe { msg_send![super(view), initWithFrame: frame] }
    }

    /// Records one key message instead of passing it further up to the window.
    fn record(&self, event: &NSEvent, pressed: bool) {
        self.ivars().borrow_mut().push(ReceivedKey {
            key_code: event.keyCode(),
            pressed,
        });
    }

    /// Returns and clears the keys received since the previous call.
    fn take(&self) -> Vec<ReceivedKey> {
        std::mem::take(&mut *self.ivars().borrow_mut())
    }
}

impl Application {
    /// Initializes the host application without giving the plugin ownership of its delegate or event loop.
    fn start(marker: MainThreadMarker) -> Self {
        let application = NSApplication::sharedApplication(marker);
        application.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        application.finishLaunching();
        application.activate();
        Self(application)
    }

    /// Dispatches one native event with a short bounded wait and a scoped autorelease pool.
    fn pump(&self) {
        objc2::rc::autoreleasepool(|_| {
            let until = NSDate::dateWithTimeIntervalSinceNow(0.005);
            // SAFETY: application, date, and run-loop mode stay live on `AppKit`'s main thread.
            if let Some(event) = unsafe {
                self.0.nextEventMatchingMask_untilDate_inMode_dequeue(
                    NSEventMask::Any,
                    Some(&until),
                    NSDefaultRunLoopMode,
                    true,
                )
            } {
                self.0.sendEvent(&event);
            }
            self.0.updateWindows();
        });
    }

    /// Runs deferred native operations and CLAP main-thread requests for a fixed bounded interval.
    fn settle(&self, instance: &mut host::Instance) -> Result<()> {
        let deadline = Instant::now() + SETTLE_TIME;
        while Instant::now() < deadline {
            self.pump();
            host::service_callbacks(instance)?;
        }
        Ok(())
    }

    /// Waits until the editor in `view` has handled the input delivered so far, however slowly it draws.
    fn settle_input(&self, instance: &mut host::Instance, view: &NSView) -> Result<()> {
        display_frames::settle_input(view, SETTLE_TIME, || {
            self.pump();
            host::service_callbacks(instance)
        })
    }

    /// Waits for actual native state, never merely trusting successful CLAP return values.
    fn until(&self, instance: &mut host::Instance, mut ready: impl FnMut() -> bool, description: &str) -> Result<()> {
        let deadline = Instant::now() + EVENT_TIMEOUT;
        while !ready() && Instant::now() < deadline {
            self.pump();
            host::service_callbacks(instance)?;
        }
        ensure!(ready(), "timed out waiting for {description}");
        Ok(())
    }
}

impl Watchdog {
    /// Starts before native loading so even a blocked ABI call fails instead of hanging indefinitely.
    fn start() -> Result<Self> {
        let (finished, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("clap-editor-watchdog".into())
            .spawn(move || {
                if receiver.recv_timeout(PROCESS_TIMEOUT) == Err(mpsc::RecvTimeoutError::Timeout) {
                    eprintln!("CASE_FAILED native-clap-editor exceeded its internal 60-second deadline");
                    std::process::abort();
                }
            })?;
        Ok(Self {
            finished,
            worker: Some(worker),
        })
    }
}

impl Drop for Watchdog {
    /// Cancels and joins after the main thread has completed native teardown or returned an ordinary error.
    fn drop(&mut self) {
        let _ = self.finished.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Parent {
    /// Creates one host-controlled native view without registering an installed plugin or using audio hardware.
    fn create(marker: MainThreadMarker) -> Self {
        let rectangle = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1000.0, 764.0));
        // SAFETY: frame, backing, and style are valid and construction is confined to the main thread.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(marker),
                rectangle,
                NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: this guard owns the window's retained reference, so close must not release it independently.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&NSString::from_str("ImageControl direct CLAP native editor smoke"));
        let recorder = RecordingView::create(marker, rectangle);
        let view = Retained::into_super(recorder.clone());
        window.setContentView(Some(&view));
        window.center();
        window.makeKeyAndOrderFront(None);
        Self { window, view, recorder }
    }

    /// Mirrors host-accepted logical point dimensions in the real `AppKit` client area.
    fn resize(&self, size: GuiSize) {
        self.window
            .setContentSize(NSSize::new(f64::from(size.width), f64::from(size.height)));
    }

    /// Retains the actual single direct child so destruction can be verified without dereferencing a dead pointer.
    fn child(&self) -> Result<Retained<NSView>> {
        let children = self.view.subviews();
        ensure!(
            children.count() == 1,
            "expected exactly one direct packaged-editor NSView child"
        );
        Ok(children.objectAtIndex(0))
    }

    /// Requires a completely detached child immediately after destroy, before pumping any native events.
    fn detached(&self, child: &NSView) -> bool {
        // SAFETY: the retained child and host parent stay live on their `AppKit` owner thread throughout this query.
        self.view.subviews().count() == 0 && unsafe { child.superview() }.is_none() && child.window().is_none()
    }
}

impl Drop for Parent {
    /// Closes the retained host window only after all borrowed editor lifetimes have ended.
    fn drop(&mut self) {
        self.window.orderOut(None);
        self.window.close();
    }
}

impl<'a> Editor<'a> {
    /// Creates, sizes, and embeds a packaged GUI while keeping the parent alive on all failure paths.
    fn open(instance: &'a mut host::Instance, parent: &'a Parent, size: GuiSize) -> Result<Self> {
        let handle = instance.plugin_handle();
        let gui = handle
            .get_extension::<PluginGui>()
            .context("packaged CLAP GUI extension")?;
        ensure!(
            gui.is_api_supported(&handle, CONFIGURATION),
            "embedded Cocoa API not supported"
        );
        let preferred = gui.get_preferred_api(&handle).context("preferred native GUI API")?;
        ensure!(
            preferred.api_type == CONFIGURATION.api_type && !preferred.is_floating,
            "preferred GUI API is not embedded Cocoa"
        );
        gui.create(&handle, CONFIGURATION).context("gui.create")?;
        let mut editor = Self {
            instance,
            gui,
            parent,
            created: true,
        };
        {
            let handle = editor.instance.plugin_handle();
            ensure!(editor.gui.can_resize(&handle), "packaged GUI does not support resizing");
            editor.gui.set_size(&handle, size).context("pre-parent gui.set_size")?;
        }
        editor.verify_size(size)?;
        editor.parent.resize(size);
        let handle = editor.instance.plugin_handle();
        let pointer = Retained::as_ptr(&editor.parent.view).cast_mut().cast();
        // SAFETY: Editor borrows Parent until after gui.destroy and keeps all native calls on its main thread.
        // The pointer names the retained actual host NSView, not a dummy handle or standalone plugin window.
        unsafe {
            editor
                .gui
                .set_parent(&handle, Window::from_cocoa_nsview(pointer))
                .context("gui.set_parent")?;
        }
        Ok(editor)
    }

    /// Verifies synchronous CLAP size readback independently of eventual native child dimensions.
    fn verify_size(&mut self, expected: GuiSize) -> Result<()> {
        let actual = self
            .gui
            .get_size(&self.instance.plugin_handle())
            .context("gui.get_size")?;
        ensure!(
            actual.width == expected.width && actual.height == expected.height,
            "CLAP size readback mismatch: {actual:?}, expected {expected:?}"
        );
        Ok(())
    }

    /// Destroys synchronously while retaining the instance and native parent for immediate detachment assertions.
    fn destroy(&mut self) {
        if self.created {
            self.gui.destroy(&self.instance.plugin_handle());
            self.created = false;
        }
    }
}

impl Drop for Editor<'_> {
    /// Pairs every successful create with destroy before releasing the borrowed host parent or instance.
    fn drop(&mut self) {
        self.destroy();
    }
}

/// Runs an initial open and two independent reopen lifetimes on the same real packaged CLAP instance.
///
/// # Errors
///
/// Returns an error when the watchdog cannot start, when called off the `AppKit` main thread,
/// when the package fails to load, or when any GUI call or native attachment, visibility, size,
/// detachment, delegate, or key ownership check fails.
pub fn run(bundle: &Path) -> Result<()> {
    let watchdog = Watchdog::start()?;
    let bundle = host::checked_bundle(bundle)?;
    let marker = MainThreadMarker::new().context("clap_editor requires `AppKit`'s real main thread")?;
    let application = Application::start(marker);
    let delegate = application.0.delegate();
    let parent = Parent::create(marker);
    let mut instance = host::load(&bundle)?;
    println!("CASE_BEGIN native-clap-editor bundle={}", bundle.display());
    for iteration in 0..3 {
        let size = GuiSize {
            width: 1000 + iteration * 64,
            height: 764 + iteration * 32,
        };
        let resized = GuiSize {
            width: size.width + 48,
            height: size.height + 24,
        };
        ensure!(
            parent.view.subviews().count() == 0,
            "previous lifetime left a native child"
        );
        let mut editor = Editor::open(&mut instance, &parent, size)?;
        let child = parent.child()?;
        application.settle(editor.instance)?;
        let initially_hidden = child.isHidden();
        println!("native-clap-editor iteration={iteration} attached_hidden={initially_hidden}");
        ensure!(matches_size(&child, size), "native attachment ignored pre-parent size");
        visibility(&application, &mut editor, &child, true)?;
        visibility(&application, &mut editor, &child, false)?;
        visibility(&application, &mut editor, &child, true)?;
        parent.resize(resized);
        editor
            .gui
            .set_size(&editor.instance.plugin_handle(), resized)
            .context("visible gui.set_size")?;
        editor.verify_size(resized)?;
        application.until(
            editor.instance,
            || matches_size(&child, resized),
            "native child resized",
        )?;
        ensure!(!child.isHidden(), "resizing hid the native child");
        editor.destroy();
        ensure!(
            parent.detached(&child),
            "gui.destroy returned before native child detachment"
        );
        application.settle(editor.instance)?;
        ensure!(
            parent.detached(&child),
            "deferred native work reattached a destroyed child"
        );
        ensure!(
            application.0.delegate() == delegate,
            "plugin replaced the host application delegate"
        );
        println!(
            "native-clap-editor iteration={iteration} show=visible hide=hidden reshow=visible size={}x{} resize={}x{} destroy=detached",
            size.width, size.height, resized.width, resized.height
        );
    }
    key_ownership(&application, &mut instance, &parent)?;
    drop(instance);
    drop(parent);
    application.pump();
    drop(application);
    drop(watchdog);
    println!("CASE_OK native-clap-editor opens=3 reopens=2");
    Ok(())
}

/// Checks real native point geometry with only the existing half-point rounding allowance, never pixels.
fn matches_size(child: &NSView, expected: GuiSize) -> bool {
    let size = child.frame().size;
    (size.width - f64::from(expected.width)).abs() < 0.5 && (size.height - f64::from(expected.height)).abs() < 0.5
}

/// Exercises show/hide without detaching or replacing the direct native child.
fn visibility(application: &Application, editor: &mut Editor<'_>, child: &NSView, visible: bool) -> Result<()> {
    let handle = editor.instance.plugin_handle();
    if visible {
        editor.gui.show(&handle).context("gui.show")?;
    } else {
        editor.gui.hide(&handle).context("gui.hide")?;
    }
    application.until(
        editor.instance,
        || child.isHidden() != visible,
        if visible {
            "native child shown"
        } else {
            "native child hidden"
        },
    )?;
    application.settle(editor.instance)?;
    ensure!(
        child.isHidden() != visible,
        "native visibility reverted after deferred work"
    );
    let current = editor.parent.child()?;
    ensure!(
        Retained::as_ptr(&current) == std::ptr::from_ref(child),
        "show/hide replaced the native child"
    );
    // SAFETY: both retained native views stay live on the main thread through this immediate hierarchy query.
    let superview = unsafe { child.superview() };
    ensure!(
        superview.as_deref() == Some(&*editor.parent.view),
        "child left its parent"
    );
    Ok(())
}

/// Sends one synthesized key event through the host window to its first responder.
///
/// `NSWindow sendEvent:` skips the application's menu key equivalents,
/// so the event reaches the editor view exactly as a host forwards an unclaimed key.
fn send_key(window: &NSWindow, key_code: u16, characters: &str, modifiers: NSEventModifierFlags) -> Result<()> {
    for event_type in [NSEventType::KeyDown, NSEventType::KeyUp] {
        let characters = NSString::from_str(characters);
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            event_type,
            NSPoint::new(0.0, 0.0),
            modifiers,
            0.0,
            window.windowNumber(),
            None,
            &characters,
            &characters,
            false,
            key_code,
        )
        .context("synthesized key event")?;
        window.sendEvent(&event);
    }
    Ok(())
}

/// Clicks the editor at a point measured from the parent's right and top edges.
fn click(parent: &Parent, point: (f64, f64)) -> Result<()> {
    let bounds = parent.view.bounds();
    let y = if parent.view.isFlipped() {
        point.1
    } else {
        bounds.size.height - point.1
    };
    let local = NSPoint::new(bounds.size.width - point.0, y);
    let target = parent.view.hitTest(local).context("click target was not hit")?;
    ensure!(
        Retained::as_ptr(&target) != Retained::as_ptr(&parent.view),
        "click hit only the host parent"
    );
    let location = parent.view.convertPoint_toView(local, None);
    let event = |event_type, pressure| {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            event_type,
            location,
            NSEventModifierFlags::empty(),
            0.0,
            parent.window.windowNumber(),
            None,
            1,
            1,
            pressure,
        )
        .context("synthesized mouse event")
    };
    let moved = event(NSEventType::MouseMoved, 0.0)?;
    let down = event(NSEventType::LeftMouseDown, 1.0)?;
    let up = event(NSEventType::LeftMouseUp, 0.0)?;
    // SAFETY: hitTest retained the live editor view, and every event references the owned host window.
    // Each handler runs synchronously on the main thread, as NSApplication dispatch does.
    unsafe {
        let _: () = msg_send![&*target, mouseMoved: &*moved];
        let _: () = msg_send![&*target, mouseDown: &*down];
        let _: () = msg_send![&*target, mouseUp: &*up];
    }
    Ok(())
}

/// Requires unclaimed keys to reach the host parent, and claimed or widget-captured keys to stay in the editor.
fn key_ownership(application: &Application, instance: &mut host::Instance, parent: &Parent) -> Result<()> {
    let size = GuiSize {
        width: 1000,
        height: 764,
    };
    let mut editor = Editor::open(instance, parent, size)?;
    let child = parent.child()?;
    visibility(application, &mut editor, &child, true)?;
    application.settle_input(editor.instance, &parent.view)?;
    ensure!(
        parent.window.makeFirstResponder(Some(&child)),
        "editor view refused first responder"
    );
    parent.recorder.take();
    let none = NSEventModifierFlags::empty();
    send_key(&parent.window, SPACE_KEY_CODE, " ", none)?;
    application.settle_input(editor.instance, &parent.view)?;
    let space = [
        ReceivedKey {
            key_code: SPACE_KEY_CODE,
            pressed: true,
        },
        ReceivedKey {
            key_code: SPACE_KEY_CODE,
            pressed: false,
        },
    ];
    ensure!(parent.recorder.take() == space, "Space did not reach the host parent");
    send_key(&parent.window, Z_KEY_CODE, "z", NSEventModifierFlags::Command)?;
    application.settle_input(editor.instance, &parent.view)?;
    let undo = parent.recorder.take();
    ensure!(undo.is_empty(), "Cmd+Z reached the host parent: {undo:?}");
    send_key(&parent.window, TAB_KEY_CODE, "\t", none)?;
    application.settle_input(editor.instance, &parent.view)?;
    let tab = parent.recorder.take();
    ensure!(tab.is_empty(), "Tab reached the host parent: {tab:?}");
    // Tab moves focus through a message, which must not arrive after the click and take the focus away again.
    click(parent, OUTPUT_FIELD_POINT)?;
    application.settle_input(editor.instance, &parent.view)?;
    send_key(&parent.window, DIGIT_ONE_KEY_CODE, "1", none)?;
    application.settle_input(editor.instance, &parent.view)?;
    let digit = parent.recorder.take();
    ensure!(
        digit.is_empty(),
        "a digit typed into the focused Output field reached the host parent: {digit:?}"
    );
    editor.destroy();
    application.settle(editor.instance)?;
    println!("native-clap-editor keys space=host cmd-z=editor tab=editor numeric-digit=editor");
    Ok(())
}
