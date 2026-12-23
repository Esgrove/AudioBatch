//! Message loop of a pretended host, which lets native timers fire on the test's own thread.

use std::time::{Duration, Instant};

use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};

/// Longest wait for a timer that fires every 50 ms, with room for a busy machine.
const PATIENCE: Duration = Duration::from_secs(10);

/// Dispatches this thread's messages until the condition holds, and returns whether it did in time.
#[expect(
    unsafe_code,
    reason = "dispatches the messages of this test thread's private timer windows"
)]
pub fn pump_until(condition: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !condition() {
        if start.elapsed() > PATIENCE {
            return false;
        }
        let mut message = MSG::default();
        // SAFETY: the message is writable, and only messages of this thread's windows arrive.
        while unsafe { PeekMessageW(&raw mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            // SAFETY: the message came from this thread's queue.
            unsafe { DispatchMessageW(&raw const message) };
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    true
}
