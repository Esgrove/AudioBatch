//! Direct Iced/baseview child-window ownership, UI-only host callbacks, and bounded editor polling.
//!
//! A plugin supplies its Iced program through [`EditorProgram`], which receives a [`ProgramContext`].
//! The program's state owns its workers and registers their retirement with the context.
//! Its polling subscription uses `iced_baseview::poll_events()` and rearms the notifier after each refresh.
//! No parameter or audio callback sends messages into this bridge.

mod child;
mod native;

use baseview::dpi::NativeSize;
use baseview::host::{Host, HostCallbacks};
use baseview::{HandlerError, Window, WindowSize};
use fragile::Fragile;
use iced_baseview::shell::window::IcedMessageSender;
use iced_baseview::{IcedWindowSettings, PollSubNotifier};
use std::cell::{Cell, RefCell};
use std::error::Error;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use plugin_shared_framework::{
    EditorAttachment, EditorBinding, EditorDimensions, EditorGeometry, EditorLimits, EditorScale, EditorShutdown,
    HostMenuAction, HostMenuItem, InitialSize, LogicalSize, NativeDimensions, NativeEditor, ParameterStore,
    PluginDescription,
};

use crate::keys::{SharedShortcutState, ShortcutState};

/// Main-thread polling cadence for host atomics and completed analysis, not a second timer thread.
const DISPLAY_INTERVAL: Duration = Duration::from_millis(16);

/// The Iced program that a plugin shows in its editor window.
pub trait EditorProgram: PluginDescription {
    /// Messages of the program.
    type Message: Send + 'static;
    /// The program, which creates its interactive state when Iced boots it.
    type Program: iced_program::Program<Message = Self::Message, Renderer = iced_baseview::Renderer> + 'static;

    /// Creates the program on the UI thread while its window is being built.
    fn create_program(context: ProgramContext<Self>) -> Self::Program;

    /// Returns whether the editor handles this key press, so the window keeps it from the host.
    /// It must agree with the shortcuts that the program handles.
    fn claims_key(
        key: &iced_baseview::keyboard::Key,
        modifiers: iced_baseview::keyboard::Modifiers,
        state: ShortcutState,
    ) -> bool;

    /// Stops the audio thread from copying samples and readings for an editor that is closing,
    /// or whose attachment failed after the program booted.
    fn stop_observation(shared: &Self::Shared);
}

/// Everything a program needs from its window and its plugin instance.
pub struct ProgramContext<P: PluginDescription> {
    /// Parameters, layout preferences, and editing history of the instance.
    pub parameters: Arc<P::Parameters>,
    /// Controls and editor transport shared with the audio thread.
    pub shared: Arc<P::Shared>,
    /// Editor scale, which the program returns as its scale factor, and accepted content size.
    pub geometry: Arc<EditorGeometry>,
    /// Host gestures and resize requests in logical units.
    pub binding: Rc<dyn EditorBinding>,
    /// Host-accepted logical window size and native scale.
    pub window_size: iced_baseview::shell::SharedWindowSize,
    /// Wakes the poll subscription of the window.
    pub notifier: PollSubNotifier,
    /// Receives the state that [`EditorProgram::claims_key`] reads, after each update.
    pub shortcuts: Arc<SharedShortcutState>,
    /// Work to run when the window closes.
    pub closing: CloseActions,
}

/// Collects the work that must finish before a closed editor returns to its host.
/// The window runs it even while an active Iced update still borrows the program state.
#[derive(Clone, Default)]
pub struct CloseActions(Rc<RefCell<Vec<CloseAction>>>);

/// Owns an embedded Iced window and its message endpoint on the parent's native UI thread.
/// Drop it before releasing the host parent. This type is deliberately neither Send nor Sync.
pub struct Editor<P: EditorProgram> {
    /// Each native operation retains storage independently, so removal never invalidates its active borrow.
    window: RefCell<Option<Rc<Window>>>,
    /// Detaches the actual child without consuming native storage used by a reentrant resize.
    child: child::ChildLease,
    /// Closes open host gestures without waiting for a borrowed Iced state to drop.
    binding: Rc<dyn EditorBinding>,
    /// Joins program workers independently of a still-active Iced program update.
    closing_actions: CloseActions,
    /// Disables observation independently of any active Iced callback retaining its editor state.
    shared: Arc<P::Shared>,
    /// Retains the typed message endpoint without exposing UI messages or channels to audio callbacks.
    message_sender: RefCell<Option<IcedMessageSender<P::Message>>>,
    /// Authoritative lifecycle, independent of platform-specific `Window::is_open` behavior.
    open: Rc<Cell<bool>>,
    /// Closing resources is independent of unsolicited native destroyed notifications.
    closing: Cell<bool>,
    /// Captures the creator's identity for every host-facing operation.
    owner_thread: std::thread::ThreadId,
    /// Cancels and joins every subscription task after native runtime destruction.
    executor: RefCell<crate::executor::Shutdown>,
    /// Joins detached file operations even during reentrant removal while Iced state remains borrowed.
    shutdowns: Rc<RefCell<Vec<EditorShutdown>>>,
}

/// Work that a program registers to run once when its window closes, on the UI thread.
type CloseAction = Box<dyn FnOnce()>;

/// Gives Iced controls logical resize coordinates while preserving native coordinates at the VST3 boundary.
/// The shared size is read without borrowing either the active Iced state or the baseview window.
struct LogicalBinding {
    /// Host binding takes platform-native dimensions and owns balanced parameter gestures.
    native: Rc<dyn EditorBinding>,
    /// Native DPI follows the live child, rather than an unrelated host fallback or backing-pixel guess.
    window_size: iced_baseview::shell::SharedWindowSize,
    /// Limits of a resize that the program asks for, in its present layout.
    geometry: Arc<EditorGeometry>,
    /// Independent file-worker joins are retired without waiting for program-state destruction.
    shutdowns: Rc<RefCell<Vec<EditorShutdown>>>,
    /// Native close rejects registration even before or during reentrant host gesture cleanup.
    open: Rc<Cell<bool>>,
}

/// Main-thread host callbacks use the same Rc as parameter gestures, never an Arc/Send COM proxy.
struct EditorHost {
    /// The host wrapper owns the actual UI-thread interface implementation.
    binding: Rc<dyn EditorBinding>,
    /// Suppresses late requests when the native window is being destroyed.
    open: Rc<Cell<bool>>,
    /// Holds the chosen editor scale, which returns to the accepted one when the host declines its size.
    geometry: Arc<EditorGeometry>,
    /// Editor scale of the size that the host last accepted.
    accepted_scale: EditorScale,
}

/// Stops the audio thread's observation when an attachment fails after its program may have booted.
/// The program switches its metering on while baseview builds the window,
/// and a failed attachment has no [`Editor`] whose close could switch it off again.
struct ObservationGuard<S> {
    /// Controls shared with the audio thread.
    shared: Arc<S>,
    /// Stops the observation of the plugin, as [`EditorProgram::stop_observation`] does.
    stop: fn(&S),
    /// Whether the attachment has not produced its editor yet.
    pending: bool,
}

/// Failures at the native embedding boundary. None creates a replacement standalone window.
#[derive(Debug)]
pub enum EditorError {
    /// The native parent is null or is not owned by the calling window thread.
    InvalidParent,
    /// The host supplied a zero or unrepresentable native size.
    InvalidSize,
    /// The call is not on the native parent's UI thread.
    WrongThread,
    /// The host supplied a non-positive or non-finite content scale.
    InvalidScaleFactor,
    /// The window was destroyed and cannot accept further operations.
    Closed,
    /// The host declined an editor-originated resize.
    ResizeDenied,
    /// The editor's owned task worker could not be started.
    Executor(std::io::Error),
    /// Native window creation, GPU initialization, or a window operation failed.
    Native(baseview::Error),
}

impl CloseActions {
    /// Registers work to run on the UI thread after the window left the host and its gestures ended.
    pub fn register(&self, action: impl FnOnce() + 'static) {
        self.0.borrow_mut().push(Box::new(action));
    }

    /// Runs the registered work once, without borrowing the list while an action may register more.
    fn run(&self) {
        let actions = std::mem::take(&mut *self.0.borrow_mut());
        for action in actions {
            action();
        }
    }
}

impl<P: EditorProgram> Editor<P> {
    /// Attaches a GPU-only Iced child to an existing host parent, without owning its application or run loop.
    /// The builder is synchronous on the native UI thread on both supported platforms.
    /// `Fragile` checks that ownership while satisfying baseview's platform-independent Send builder bound.
    /// It does not make the binding or its COM interfaces transferable between threads.
    ///
    /// # Errors
    /// Reports an invalid parent, dimensions, UI thread, native window, or GPU initialization failure.
    ///
    /// # Safety
    /// `parent` must be a live `AppKit` `NSView` on macOS or `HWND` on Windows.
    /// It must remain valid until the returned editor is dropped on the same native UI thread.
    /// The caller must not destroy that parent reentrantly during a host binding callback.
    #[expect(
        unsafe_code,
        reason = "The native host pointer is validated and encapsulated at this API boundary"
    )]
    pub unsafe fn attach(attachment: EditorAttachment<P>) -> Result<Self, EditorError> {
        let EditorAttachment {
            parent,
            size,
            fallback_scale,
            parameters,
            shared,
            geometry,
            binding,
        } = attachment;
        let editor_scale = geometry.scale();
        let size = initial_window_size(size, editor_scale, cfg!(target_os = "windows"));
        let logical = size.to_logical::<f64>(fallback_scale);
        if !logical.width.is_finite() || !logical.height.is_finite() || logical.width <= 0.0 || logical.height <= 0.0 {
            return Err(EditorError::InvalidSize);
        }
        // SAFETY: The caller guarantees the parent's native type and lifetime for this editor.
        let native_parent = unsafe { native::NativeParent::new(parent)? };
        #[cfg(target_os = "windows")]
        let size = native_parent.initial_size(size, fallback_scale);
        // SAFETY: NativeParent validated the same host pointer and UI thread above.
        let children = unsafe { child::ChildrenBefore::capture(parent)? };
        let closing_actions = CloseActions::default();
        let shutdowns = Rc::new(RefCell::new(Vec::new()));
        let editor_shutdowns = Rc::clone(&shutdowns);
        let open = Rc::new(Cell::new(true));
        let notifier = PollSubNotifier::new();
        // Keys the editor handles stay in the editor, and baseview passes every other key to the host.
        let shortcuts = Arc::new(SharedShortcutState::default());
        let claim_shortcuts = Arc::clone(&shortcuts);
        let settings = IcedWindowSettings::new()
            .with_title(P::IDENTITY.name)
            .with_size(size)
            .with_scale_factor(editor_scale.factor() as f32)
            .with_parent(&native_parent)
            .with_resizable(true)
            .with_fallback_scale_factor(fallback_scale)
            .with_min_size(Some(window_limit(P::EDITOR_SIZES.minimum, 1.0)))
            .with_max_size(Some(window_limit(P::EDITOR_SIZES.maximum, EditorScale::MAXIMUM_FACTOR)))
            .with_poll_interval(DISPLAY_INTERVAL)
            .with_key_claim(move |key, modifiers| P::claims_key(key, modifiers, claim_shortcuts.load()))
            // Baseview paces native draws with the NSView display link on macOS
            // and with one WM_PAINT per desktop composition on Windows.
            .with_native_frame_scheduling(true);
        let host = Host::new().with_callbacks(EditorHost {
            binding: Rc::clone(&binding),
            open: Rc::clone(&open),
            geometry: Arc::clone(&geometry),
            accepted_scale: editor_scale,
        });

        // Baseview constructs the handler on this same thread on macOS and Windows.
        // Fragile supplies a checked boundary instead of an unsafe Send implementation for Rc.
        // Both successful extraction and early-error destruction occur on the owner thread.
        let ui_binding = Fragile::new((
            Rc::clone(&binding),
            closing_actions.clone(),
            shutdowns,
            Rc::clone(&open),
        ));
        let build_notifier = notifier.clone();
        let executor = crate::executor::Shutdown::new().map_err(EditorError::Executor)?;
        // Iced boots the program inside the window builder, and the GPU setup and the child lookup after it can fail.
        // Until the editor exists, only this guard can stop the observation that the boot started.
        let observation = ObservationGuard::new(Arc::clone(&shared), P::stop_observation);
        let (window, message_sender) = crate::executor::with_executor(&executor, || {
            iced_baseview::create_window(
                settings,
                notifier,
                move |shared_window_size| {
                    let (binding, closing, shutdowns, open) = ui_binding.into_inner();
                    let binding = Rc::new(LogicalBinding {
                        native: binding,
                        window_size: shared_window_size.clone(),
                        geometry: Arc::clone(&geometry),
                        shutdowns,
                        open,
                    });
                    Ok(P::create_program(ProgramContext {
                        parameters,
                        shared,
                        geometry,
                        binding,
                        window_size: shared_window_size,
                        notifier: build_notifier,
                        shortcuts,
                        closing,
                    }))
                },
                Some(host),
            )
        })?;
        let child = children.finish()?;
        let editor = Self {
            window: RefCell::new(Some(Rc::new(window))),
            child,
            binding,
            closing_actions,
            shared: observation.into_editor(),
            message_sender: RefCell::new(Some(message_sender)),
            open,
            closing: Cell::new(false),
            owner_thread: std::thread::current().id(),
            executor: RefCell::new(executor),
            shutdowns: editor_shutdowns,
        };
        editor.window()?.show()?;
        Ok(editor)
    }

    /// Applies a host-originated native resize without asking the host to resize itself again.
    /// macOS coordinates are logical points. Windows coordinates are physical pixels.
    ///
    /// # Errors
    /// Rejects invalid dimensions, the wrong thread, a closed editor, or a native resize failure.
    pub fn resize(&self, size: NativeDimensions) -> Result<(), EditorError> {
        validate_size(size.width, size.height)?;
        self.window()?.resize(NativeSize::new(size.width, size.height))?;
        Ok(())
    }

    /// Reads committed platform geometry without borrowing Iced or emitting another host request.
    ///
    /// # Errors
    /// Rejects the wrong thread or a closed editor.
    pub fn native_size(&self) -> Result<NativeSize<u32>, EditorError> {
        Ok(self.window()?.size().into())
    }

    /// Reads native DPI without entering Iced or dispatching a native geometry callback.
    ///
    /// # Errors
    /// Rejects the wrong thread or a closed editor.
    pub fn scale_factor(&self) -> Result<f64, EditorError> {
        Ok(self.window()?.size().scale_factor)
    }

    /// Suggests the host's DPI scale, on which the user's editor scale applies.
    /// Native platform DPI is authoritative where available, including `AppKit` backing scale.
    ///
    /// # Errors
    /// Rejects invalid factors, the wrong thread, a closed window, or a native operation failure.
    pub fn set_scale_factor(&self, scale_factor: f64) -> Result<(), EditorError> {
        if !scale_factor.is_finite() || scale_factor <= 0.0 {
            return Err(EditorError::InvalidScaleFactor);
        }
        self.window()?.suggest_fallback_scale_factor(scale_factor)?;
        Ok(())
    }

    /// Changes native visibility outside active Iced callbacks, retaining the child and its owned resources.
    /// Hidden baseview windows pause rendering and do not require editor reconstruction on show.
    ///
    /// # Errors
    /// Rejects the wrong UI thread, a closed child, or a failed native visibility operation.
    pub fn set_visible(&self, visible: bool) -> Result<(), EditorError> {
        // Keep baseview storage alive through visibility callbacks. Its macOS embedded hide is a no-op.
        let _window = self.window()?;
        self.child.set_visible(visible)
    }

    /// Checks owner-thread and lifecycle preconditions before touching the native window.
    fn window(&self) -> Result<Rc<Window>, EditorError> {
        if self.owner_thread != std::thread::current().id() {
            return Err(EditorError::WrongThread);
        }
        if !self.open.get() {
            return Err(EditorError::Closed);
        }
        self.window.borrow().clone().ok_or(EditorError::Closed)
    }
}

impl<P: EditorProgram> Editor<P> {
    /// Detaches the host's child and joins every worker owner even during a native geometry callback.
    /// An active native call may retain its window storage until it returns, without retaining the host parent.
    /// Eventual Iced state destruction is separate from synchronous worker retirement.
    ///
    /// # Errors
    ///
    /// Reports a call off the child's UI thread,
    /// or on Windows a native child that remains under the host parent after reparenting.
    pub fn close(&self) -> Result<(), EditorError> {
        if self.closing.replace(true) {
            return Ok(());
        }
        self.open.set(false);
        P::stop_observation(&self.shared);
        // Retire admission before native removal or host gesture cleanup can reenter the retained program.
        let shutdowns = std::mem::take(&mut *self.shutdowns.borrow_mut());
        for shutdown in shutdowns {
            shutdown.shutdown();
        }
        let detached = self.child.detach();
        self.binding.close();
        self.closing_actions.run();
        let sender = self.message_sender.borrow_mut().take();
        drop(sender);
        if let Err(payload) = self.executor.borrow_mut().shutdown() {
            std::panic::resume_unwind(payload);
        }
        let window = self.window.borrow_mut().take();
        drop(window);
        detached
    }
}

/// Every operation forwards to the inherent one, whose documentation describes it.
impl<P: EditorProgram> NativeEditor<P> for Editor<P> {
    type Error = EditorError;

    #[expect(unsafe_code, reason = "forwards the host's native parent under the same contract")]
    unsafe fn attach(attachment: EditorAttachment<P>) -> Result<Self, EditorError> {
        // SAFETY: the trait gives the caller the same obligations for the parent.
        unsafe { Self::attach(attachment) }
    }

    fn resize(&self, size: NativeDimensions) -> Result<(), EditorError> {
        Self::resize(self, size)
    }

    fn native_size(&self) -> Result<NativeDimensions, EditorError> {
        let size = Self::native_size(self)?;
        Ok(NativeDimensions {
            width: size.width,
            height: size.height,
        })
    }

    fn scale_factor(&self) -> Result<f64, EditorError> {
        Self::scale_factor(self)
    }

    fn set_scale_factor(&self, scale: f64) -> Result<(), EditorError> {
        Self::set_scale_factor(self, scale)
    }

    fn set_visible(&self, visible: bool) -> Result<(), EditorError> {
        Self::set_visible(self, visible)
    }

    fn close(&self) -> Result<(), EditorError> {
        Self::close(self)
    }
}

impl<P: EditorProgram> Drop for Editor<P> {
    /// No owned worker depends on a future UI turn or on destruction of an active Iced handler.
    /// The upstream widget-cache cleanup and arbitrary module unloading remain separate limitations.
    fn drop(&mut self) {
        let _ = self.close();
    }
}

impl EditorBinding for LogicalBinding {
    fn register_shutdown(&self, shutdown: EditorShutdown) {
        if self.open.get() && self.native.is_open() {
            self.shutdowns.borrow_mut().push(shutdown);
        } else {
            shutdown.shutdown();
        }
    }

    fn is_open(&self) -> bool {
        self.open.get() && self.native.is_open()
    }

    fn begin_edit(&self, id: u32) {
        self.native.begin_edit(id);
    }

    fn set_value(&self, id: u32, normalized: f64) {
        self.native.set_value(id, normalized);
    }

    fn publish_value(&self, parameters: &ParameterStore, id: u32, normalized: f64) -> bool {
        self.native.publish_value(parameters, id, normalized)
    }

    fn end_edit(&self, id: u32) {
        self.native.end_edit(id);
    }

    fn mark_dirty(&self) {
        self.native.mark_dirty();
    }

    fn close(&self) {
        self.native.close();
    }

    fn request_resize(&self, width: u32, height: u32) -> bool {
        self.request_exact_resize(LogicalSize {
            width: f64::from(width),
            height: f64::from(height),
        })
    }

    /// Converts the logical dimensions once, before asking the host to resize its frame.
    fn request_exact_resize(&self, size: LogicalSize) -> bool {
        // The total factor covers the display and the editor scale. macOS windows are sized in points.
        let factor = if cfg!(target_os = "windows") {
            self.window_size.get().scale_factor
        } else {
            f64::from(self.window_size.user_scale_factor())
        };
        let Some((width, height)) = logical_resize_size(size, &self.geometry.limits(), factor) else {
            return false;
        };
        self.native.request_resize(width, height)
    }

    fn host_menu(&self, id: u32) -> Option<Vec<HostMenuItem>> {
        self.native.host_menu(id)
    }

    fn invoke_host_menu(&self, action: HostMenuAction) -> bool {
        self.native.invoke_host_menu(action)
    }

    fn dismiss_host_menu(&self) {
        self.native.dismiss_host_menu();
    }
}

impl HostCallbacks for EditorHost {
    /// Negotiates editor-originated dimensions in native units before baseview commits its resize.
    /// A declined size restores the scale of the last accepted one,
    /// because the window keeps that size and its content must keep matching it.
    fn request_resize(&mut self, new_size: WindowSize) -> Result<(), HandlerError> {
        if !self.open.get() {
            return Err(EditorError::Closed.into());
        }
        let size = NativeSize::<u32>::from(new_size);
        validate_size(size.width, size.height)?;
        let scale = self.geometry.scale();
        if self.binding.request_resize(size.width, size.height) {
            self.accepted_scale = scale;
            Ok(())
        } else {
            self.geometry.set_scale(self.accepted_scale);
            Err(EditorError::ResizeDenied.into())
        }
    }

    /// Marks an unexpectedly destroyed child closed without dispatching callbacks into a removed editor.
    fn destroyed(&mut self) {
        self.open.set(false);
    }
}

impl<S> ObservationGuard<S> {
    /// Starts guarding on the UI thread, before the window and its program are built.
    const fn new(shared: Arc<S>, stop: fn(&S)) -> Self {
        Self {
            shared,
            stop,
            pending: true,
        }
    }

    /// Hands the controls to the built editor, whose close stops the observation from then on.
    fn into_editor(mut self) -> Arc<S> {
        self.pending = false;
        Arc::clone(&self.shared)
    }
}

impl<S> Drop for ObservationGuard<S> {
    /// Stops the observation on every early return of the attachment, on its UI thread.
    fn drop(&mut self) {
        if self.pending {
            (self.stop)(&self.shared);
        }
    }
}

impl fmt::Display for EditorError {
    /// Formats attachment errors outside the audio thread without installing a host-global logger.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidParent => formatter.write_str("the editor requires a live native host parent"),
            Self::InvalidSize => formatter.write_str("the editor dimensions must be positive native coordinates"),
            Self::WrongThread => formatter.write_str("the editor must be operated on its native UI thread"),
            Self::InvalidScaleFactor => formatter.write_str("the editor content scale must be positive and finite"),
            Self::Closed => formatter.write_str("the embedded editor has been closed"),
            Self::ResizeDenied => formatter.write_str("the host declined the editor resize"),
            Self::Executor(error) => write!(formatter, "could not start editor tasks: {error}"),
            Self::Native(error) => write!(formatter, "could not operate the embedded Iced editor: {error}"),
        }
    }
}

impl Error for EditorError {
    /// Retains the native failure as a diagnostic source, never printing from plugin code.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Native(error) => Some(error),
            Self::Executor(error) => Some(error),
            _ => None,
        }
    }
}

impl From<baseview::Error> for EditorError {
    /// Preserves native/GPU failures for the host wrapper's explicit attachment error path.
    fn from(error: baseview::Error) -> Self {
        Self::Native(error)
    }
}

/// Returns a limit of the native window that holds at every editor scale up to a factor.
fn window_limit(dimensions: EditorDimensions, factor: f64) -> baseview::dpi::LogicalSize<f64> {
    baseview::dpi::LogicalSize::new(
        f64::from(dimensions.width) * factor,
        f64::from(dimensions.height) * factor,
    )
}

/// Returns the size that the window is created with, which the Iced shell multiplies by the editor scale when logical.
///
/// Remembered content takes the scale on Windows here, before the size resolves to physical pixels.
/// A size in macOS points already includes the scale, which the shell applies again.
fn initial_window_size(size: InitialSize, scale: EditorScale, physical: bool) -> baseview::dpi::Size {
    let factor = scale.factor();
    match (size, physical) {
        (InitialSize::Native(size), true) => NativeSize::new(size.width, size.height).into(),
        (InitialSize::Native(size), false) => {
            baseview::dpi::LogicalSize::new(f64::from(size.width) / factor, f64::from(size.height) / factor).into()
        }
        (InitialSize::Logical(size), true) => {
            baseview::dpi::LogicalSize::new(size.width * factor, size.height * factor).into()
        }
        (InitialSize::Logical(size), false) => baseview::dpi::LogicalSize::new(size.width, size.height).into(),
    }
}

/// Bounds the requested content size and converts it into native units by a factor from content to window.
fn logical_resize_size(size: LogicalSize, limits: &EditorLimits, factor: f64) -> Option<(u32, u32)> {
    if ![factor, size.width, size.height]
        .into_iter()
        .all(|value| value.is_finite() && value > 0.0)
    {
        return None;
    }
    let size = size.clamped(limits);
    let convert = |dimension: f64| {
        let native = (dimension * factor).round();
        (native <= f64::from(i32::MAX)).then_some(native as u32)
    };
    Some((convert(size.width)?, convert(size.height)?))
}

/// Bounds native dimensions before casting into the host's signed rectangle coordinates.
const fn validate_size(width: u32, height: u32) -> Result<(), EditorError> {
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
        Err(EditorError::InvalidSize)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};

    use plugin_shared_framework::{
        EditorDimensions, EditorGeometry, EditorScale, EditorSizes, InitialSize, LogicalSize, NativeDimensions,
    };

    use super::{Arc, EditorBinding, HostCallbacks, NativeSize, Rc, WindowSize};
    use super::{EditorError, EditorHost, ObservationGuard, validate_size};

    /// Limits of a hypothetical editor.
    static SIZES: EditorSizes = EditorSizes {
        default: EditorDimensions {
            width: 1000,
            height: 764,
        },
        minimum: EditorDimensions {
            width: 760,
            height: 600,
        },
        maximum: EditorDimensions {
            width: 4096,
            height: 4096,
        },
    };

    /// Records only UI callbacks, allowing lifecycle checks without a native window or audio device.
    #[derive(Default)]
    struct RecordingBinding {
        /// Native host dimensions requested by the child.
        requests: RefCell<Vec<(u32, u32)>>,
        /// Explicit response from the host frame.
        accept_resize: bool,
    }

    impl EditorBinding for RecordingBinding {
        /// No parameter gesture is needed for a pure host-window lifecycle contract.
        fn begin_edit(&self, _id: u32) {}

        /// No parameter value is changed by native size negotiation.
        fn set_value(&self, _id: u32, _normalized: f64) {}

        /// No parameter gesture is opened by native size negotiation.
        fn end_edit(&self, _id: u32) {}

        /// Records the native dimensions before returning the scripted host response.
        fn request_resize(&self, width: u32, height: u32) -> bool {
            self.requests.borrow_mut().push((width, height));
            self.accept_resize
        }
    }

    #[test]
    fn host_resize_uses_native_coordinates_and_stops_after_close() {
        let binding = Rc::new(RecordingBinding {
            accept_resize: true,
            ..RecordingBinding::default()
        });
        let open = Rc::new(std::cell::Cell::new(true));
        let mut host = EditorHost {
            binding: binding.clone(),
            open: Rc::clone(&open),
            geometry: Arc::new(EditorGeometry::new(&SIZES)),
            accepted_scale: EditorScale::Percent100,
        };
        let size = WindowSize::from_logical(baseview::dpi::LogicalSize::new(640.0, 480.0), 2.0);
        let native = NativeSize::<u32>::from(size);
        assert!(host.request_resize(size).is_ok());
        assert_eq!(*binding.requests.borrow(), [(native.width, native.height)]);
        host.destroyed();
        assert!(!open.get());
        assert!(host.request_resize(size).is_err());
        assert_eq!(binding.requests.borrow().len(), 1);
    }

    #[test]
    fn host_resize_denial_is_not_silently_accepted() {
        let binding = Rc::new(RecordingBinding::default());
        let mut host = EditorHost {
            binding: binding.clone(),
            open: Rc::new(std::cell::Cell::new(true)),
            geometry: Arc::new(EditorGeometry::new(&SIZES)),
            accepted_scale: EditorScale::Percent100,
        };
        let size = WindowSize::from_logical(baseview::dpi::LogicalSize::new(640.0, 480.0), 1.0);
        assert!(host.request_resize(size).is_err());
        assert_eq!(*binding.requests.borrow(), [(640, 480)]);
    }

    /// A scale whose window the host declines returns to the scale that the window still shows.
    #[test]
    fn a_declined_window_restores_the_accepted_editor_scale() {
        for accept_resize in [true, false] {
            let geometry = Arc::new(EditorGeometry::new(&SIZES));
            geometry.set_scale(EditorScale::Percent125);
            let mut host = EditorHost {
                binding: Rc::new(RecordingBinding {
                    accept_resize,
                    ..RecordingBinding::default()
                }),
                open: Rc::new(std::cell::Cell::new(true)),
                geometry: Arc::clone(&geometry),
                accepted_scale: EditorScale::Percent125,
            };
            geometry.set_scale(EditorScale::Percent200);
            let size = WindowSize::from_logical(baseview::dpi::LogicalSize::new(2000.0, 1528.0), 1.0);
            assert_eq!(host.request_resize(size).is_ok(), accept_resize);
            let expected = if accept_resize {
                EditorScale::Percent200
            } else {
                EditorScale::Percent125
            };
            assert_eq!(geometry.scale(), expected);
        }
    }

    /// The created window has the scaled size of the remembered content, or the exact size that the host gave.
    #[test]
    fn the_initial_window_applies_the_editor_scale_once() {
        let content = InitialSize::Logical(LogicalSize {
            width: 1000.0,
            height: 764.0,
        });
        let native = InitialSize::Native(NativeDimensions {
            width: 1500,
            height: 1146,
        });
        let scale = EditorScale::Percent150;
        let scaled = baseview::dpi::Size::from(baseview::dpi::LogicalSize::new(1500.0, 1146.0));
        let unscaled = baseview::dpi::Size::from(baseview::dpi::LogicalSize::new(1000.0, 764.0));
        assert_eq!(super::initial_window_size(content, scale, true), scaled);
        assert_eq!(
            super::initial_window_size(native, scale, true),
            NativeSize::new(1500_u32, 1146_u32).into()
        );
        assert_eq!(super::initial_window_size(content, scale, false), unscaled);
        assert_eq!(super::initial_window_size(native, scale, false), unscaled);
    }

    #[test]
    fn native_dimensions_reject_zero_and_signed_overflow() {
        for (width, height) in [(0, 760), (1000, 0), (u32::MAX, 760), (1000, u32::MAX)] {
            assert!(matches!(validate_size(width, height), Err(EditorError::InvalidSize)));
        }
        assert!(validate_size(1000, 760).is_ok());
        assert!(validate_size(i32::MAX as u32, i32::MAX as u32).is_ok());
    }

    #[test]
    fn logical_grip_dimensions_are_constrained_before_windows_dpi_conversion() {
        let limits = SIZES.limits();
        let minimum = limits.minimum;
        let resize =
            |width: f64, height: f64, scale| super::logical_resize_size(LogicalSize { width, height }, &limits, scale);
        for scale in [1.0, 1.25, 1.5, 2.0] {
            assert_eq!(
                resize(1000.0, 764.0, scale),
                Some(((1000.0 * scale).round() as u32, (764.0 * scale).round() as u32))
            );
            assert_eq!(
                resize(1.0, 1.0, scale),
                Some((
                    (f64::from(minimum.width) * scale).round() as u32,
                    (f64::from(minimum.height) * scale).round() as u32
                ))
            );
        }
        assert_eq!(resize(f64::MAX, f64::MAX, 2.0), Some((8192, 8192)));
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MAX] {
            assert!(resize(1000.0, 764.0, scale).is_none());
        }
        for width in [0.0, f64::NAN, f64::INFINITY] {
            assert!(resize(width, 764.0, 1.0).is_none());
        }
    }

    /// A native width survives its conversion to a fractional content width and back at every scale.
    #[test]
    fn exact_content_sizes_return_the_same_window() {
        let limits = SIZES.limits();
        for scale in [1.25, 1.5, 1.75, 3.0] {
            for native in 3000..3010_u32 {
                let size = LogicalSize {
                    width: f64::from(native) / scale,
                    height: f64::from(native) / scale,
                };
                assert_eq!(super::logical_resize_size(size, &limits, scale), Some((native, native)));
            }
        }
    }

    #[test]
    fn close_actions_run_once_and_may_register_more() {
        let runs = Rc::new(std::cell::Cell::new(0));
        let actions = super::CloseActions::default();
        let nested = actions.clone();
        let counted = Rc::clone(&runs);
        actions.register(move || {
            counted.set(counted.get() + 1);
            nested.register(|| {});
        });
        actions.run();
        actions.run();
        assert_eq!(runs.get(), 1);
    }

    /// An attachment that fails after its program booted switches the observation off again,
    /// and a completed one leaves that to the close of its editor.
    #[test]
    fn a_failed_attachment_stops_the_observation_its_program_started() {
        /// Runs the part of an attachment that follows the guard, with one fallible native step after the boot.
        fn attach(
            shared: &Arc<AtomicBool>,
            native_step: Result<(), EditorError>,
        ) -> Result<Arc<AtomicBool>, EditorError> {
            let observation = ObservationGuard::new(Arc::clone(shared), |observed: &AtomicBool| {
                observed.store(false, Ordering::Relaxed);
            });
            // The program's boot switches the observation on while the window is built.
            shared.store(true, Ordering::Relaxed);
            native_step?;
            Ok(observation.into_editor())
        }

        let shared = Arc::new(AtomicBool::new(false));
        assert!(attach(&shared, Err(EditorError::Closed)).is_err());
        assert!(
            !shared.load(Ordering::Relaxed),
            "a failed attachment left the observation on"
        );
        let editor = attach(&shared, Ok(())).expect("completed attachment");
        assert!(Arc::ptr_eq(&editor, &shared));
        assert!(
            shared.load(Ordering::Relaxed),
            "a completed attachment stopped the observation"
        );
    }

    #[test]
    fn ui_binding_transport_checks_thread_without_an_unsafe_send_implementation() {
        let binding = std::rc::Rc::new(std::cell::Cell::new(42));
        let transport = fragile::Fragile::new(std::rc::Rc::clone(&binding));
        let transport = std::thread::spawn(move || {
            assert!(transport.try_get().is_err());
            transport
        })
        .join()
        .expect("bounded thread-affinity check");
        assert_eq!(transport.into_inner().get(), 42);
        assert_eq!(std::rc::Rc::strong_count(&binding), 1);
    }
}
