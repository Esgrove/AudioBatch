//! Display refresh observation for native macOS editor drivers.
//!
//! The editor queues pointer input and evaluates it against the latest pointer position in its next display link draw.
//! A fixed delay cannot tell whether that draw has run, because one draw on a virtual GPU can outlast the delay.

use std::cell::Cell;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass as _, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::NSView;
use objc2_foundation::{NSObject, NSRunLoop, NSRunLoopCommonModes};

/// Refreshes after which the editor has handled input delivered before the wait.
/// The first can belong to a refresh that was already due, and the second draws the queued input.
/// The third drains the messages that the editor's subscriptions sent back for it, and the fourth is a margin.
const INPUT_REFRESHES: usize = 4;
/// Bounds the wait when the display link stops, such as for a window that is not on a display.
const REFRESH_TIMEOUT: Duration = Duration::from_secs(10);

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and the class does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ImageControlDisplayRefreshCounter"]
    #[ivars = Cell<usize>]
    /// Display link target that counts refreshes on the main run loop.
    struct RefreshCounter;

    impl RefreshCounter {
        #[unsafe(method(displayRefreshed:))]
        fn display_refreshed(&self, _link: &AnyObject) {
            self.ivars().set(self.ivars().get() + 1);
        }
    }
);

/// Display link on the same view hierarchy and run loop as the editor's own, stopped when dropped.
struct DisplayLink {
    /// `CADisplayLink`, which retains its target until it is invalidated.
    link: Retained<AnyObject>,
    /// Refresh count, updated only while the main run loop runs.
    counter: Retained<RefreshCounter>,
}

impl DisplayLink {
    /// Starts counting refreshes of the display that shows the view.
    fn start(view: &NSView) -> Self {
        let counter = RefreshCounter::alloc(view.mtm()).set_ivars(Cell::new(0));
        // SAFETY: `init` is the designated `NSObject` initializer, and the ivars are set above.
        let counter: Retained<RefreshCounter> = unsafe { msg_send![super(counter), init] };
        // SAFETY: the target implements the one-argument selector, and the link retains the target.
        let link: Retained<AnyObject> =
            unsafe { msg_send![view, displayLinkWithTarget: &*counter, selector: sel!(displayRefreshed:)] };
        // SAFETY: the view proves this is the main thread, whose run loop outlives the link.
        unsafe {
            let _: () = msg_send![&*link, addToRunLoop: &*NSRunLoop::currentRunLoop(), forMode: NSRunLoopCommonModes];
        }
        Self { link, counter }
    }
}

impl Drop for DisplayLink {
    fn drop(&mut self) {
        // SAFETY: the link is valid until this only invalidation, which also releases its target.
        unsafe {
            let _: () = msg_send![&*self.link, invalidate];
        }
    }
}

/// Pumps native events until the editor in `view` has drawn after the input delivered so far,
/// and for at least `minimum`.
///
/// # Errors
///
/// Returns an error when `pump` fails, or when the display does not refresh often enough before the timeout.
pub fn settle_input(view: &NSView, minimum: Duration, mut pump: impl FnMut() -> Result<()>) -> Result<()> {
    let display = DisplayLink::start(view);
    let started = Instant::now();
    while (started.elapsed() < minimum || display.counter.ivars().get() < INPUT_REFRESHES)
        && started.elapsed() < REFRESH_TIMEOUT
    {
        pump()?;
    }
    let refreshes = display.counter.ivars().get();
    ensure!(
        refreshes >= INPUT_REFRESHES,
        "the display refreshed only {refreshes} times in {REFRESH_TIMEOUT:?}, so the editor could not handle its input"
    );
    Ok(())
}
