//! Flush-to-zero floating-point mode for processing callbacks and kernel design.
//!
//! Decaying FIR histories and ramps reach the subnormal range after their input stops.
//! Flushing subnormal results and inputs to zero keeps that arithmetic at normal speed.
//! The plugin targets only Apple Silicon on macOS and x86-64 with AVX2 on Windows.

#![expect(
    unsafe_code,
    reason = "reads and writes the floating-point control register of the current thread"
)]

#[cfg(not(any(miri, target_arch = "aarch64", target_arch = "x86_64")))]
compile_error!("ImageControl RS supports only aarch64 and x86_64 targets");

/// FPCR flush-to-zero bit on aarch64.
#[cfg(all(target_arch = "aarch64", not(miri)))]
const FLUSH_TO_ZERO: u64 = 1 << 24;
/// MXCSR flush-to-zero and denormals-are-zero bits on x86-64.
#[cfg(all(target_arch = "x86_64", not(miri)))]
const FLUSH_TO_ZERO: u32 = (1 << 15) | (1 << 6);

/// Enables flush-to-zero on the current thread and restores the previous mode on drop.
///
/// Hold it for the whole callback on the thread that processes, and drop it on the same thread.
/// Creating and dropping it neither allocates nor locks.
#[must_use = "the previous floating-point mode is restored when the guard drops"]
pub struct DenormalGuard {
    /// Control register value to restore.
    #[cfg(all(target_arch = "aarch64", not(miri)))]
    saved: u64,
    /// Control register value to restore.
    #[cfg(all(target_arch = "x86_64", not(miri)))]
    saved: u32,
    /// Keeps the guard on its creating thread, because the register is per thread.
    _thread: std::marker::PhantomData<*const ()>,
}

impl DenormalGuard {
    /// Saves the current mode and enables flush-to-zero.
    #[inline]
    pub fn new() -> Self {
        #[cfg(all(target_arch = "aarch64", not(miri)))]
        {
            let saved: u64;
            // SAFETY: reading FPCR has no side effects.
            unsafe { std::arch::asm!("mrs {}, fpcr", out(reg) saved, options(nostack, preserves_flags)) };
            // SAFETY: setting FZ changes only how this thread rounds subnormal values.
            unsafe {
                std::arch::asm!("msr fpcr, {}", in(reg) saved | FLUSH_TO_ZERO, options(nostack, preserves_flags));
            }
            Self {
                saved,
                _thread: std::marker::PhantomData,
            }
        }
        #[cfg(all(target_arch = "x86_64", not(miri)))]
        {
            let mut saved = 0_u32;
            // SAFETY: STMXCSR writes four bytes to the local variable.
            unsafe {
                std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut saved, options(nostack, preserves_flags));
            }
            let enabled = saved | FLUSH_TO_ZERO;
            // SAFETY: LDMXCSR reads four bytes from the local variable. FTZ and DAZ change only subnormal handling.
            unsafe {
                std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const enabled, options(nostack, preserves_flags, readonly));
            }
            Self {
                saved,
                _thread: std::marker::PhantomData,
            }
        }
        #[cfg(miri)]
        {
            // Miri interprets no floating-point control register, so the guard does nothing there.
            Self {
                _thread: std::marker::PhantomData,
            }
        }
    }
}

impl Default for DenormalGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DenormalGuard {
    /// Restores the mode saved at creation.
    #[inline]
    fn drop(&mut self) {
        #[cfg(all(target_arch = "aarch64", not(miri)))]
        // SAFETY: restores the FPCR value that this thread had at creation.
        unsafe {
            std::arch::asm!("msr fpcr, {}", in(reg) self.saved, options(nostack, preserves_flags));
        }
        #[cfg(all(target_arch = "x86_64", not(miri)))]
        // SAFETY: LDMXCSR reads the saved four bytes, which this thread had at creation.
        unsafe {
            std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const self.saved, options(nostack, preserves_flags, readonly));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DenormalGuard;

    /// A subnormal product flushes to zero only while the guard is alive.
    #[test]
    #[cfg_attr(miri, ignore = "Miri has no floating-point control register")]
    fn guard_flushes_subnormals_and_restores_the_mode() {
        let tiny = std::hint::black_box(f32::MIN_POSITIVE);
        let half = std::hint::black_box(0.5_f32);
        assert!((tiny * half).is_subnormal());
        {
            let _guard = DenormalGuard::new();
            assert_eq!((std::hint::black_box(tiny) * std::hint::black_box(half)).to_bits(), 0);
        }
        assert!((std::hint::black_box(tiny) * std::hint::black_box(half)).is_subnormal());
    }
}
