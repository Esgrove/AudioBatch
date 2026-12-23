//! Allocation-free linear ramps that glide every plugin control to its target.

use crate::crossover::PARTITION_SIZE;

/// Linear smoothing time shared by all controls, in seconds.
const RAMP_SECONDS: f64 = 0.02;

/// Allocation-free retargetable ramp, advancing exactly once per computed output sample.
/// A retarget can wait a number of samples, so a host event's ramp starts at its own sample.
#[derive(Clone, Copy, Debug)]
pub struct ControlRamp {
    /// Value of the most recent sample.
    current: f32,
    /// Value the active ramp lands on exactly.
    target: f32,
    /// Change per sample of the active ramp.
    step: f32,
    /// Samples left in the active ramp.
    remaining: u32,
    /// Target that replaces `target` once `pending_delay` more samples have advanced.
    pending: Option<PendingTarget>,
}

/// A retarget waiting for its start sample.
#[derive(Clone, Copy, Debug)]
struct PendingTarget {
    /// New target value.
    value: f32,
    /// Ramp length in samples once it starts.
    samples: u32,
    /// Samples to advance before the ramp starts.
    delay: u32,
}

impl ControlRamp {
    /// Constructs a settled finite control value.
    #[must_use]
    #[inline]
    pub const fn new(value: f32) -> Self {
        Self {
            current: value,
            target: value,
            step: 0.0,
            remaining: 0,
            pending: None,
        }
    }

    /// Returns the value the ramp ends at, including a retarget that has not started yet.
    #[must_use]
    #[inline]
    pub const fn final_target(&self) -> f32 {
        match self.pending {
            Some(pending) => pending.value,
            None => self.target,
        }
    }

    /// Retargets from the current value only when a finite block target actually changes.
    #[inline]
    pub fn set_target(&mut self, value: f32, samples: u32) {
        self.set_target_after(value, samples, 0);
    }

    /// Retargets once `delay` more samples have advanced, replacing any retarget that has not started.
    /// A value equal to the final target changes nothing, so an unchanged control never restarts its ramp.
    #[inline]
    pub fn set_target_after(&mut self, value: f32, samples: u32, delay: u32) {
        if value.to_bits() == self.final_target().to_bits() {
            return;
        }
        if delay == 0 {
            self.pending = None;
            self.start(value, samples);
        } else {
            self.pending = Some(PendingTarget { value, samples, delay });
        }
    }

    /// Returns the highest value among the current value, the active target, and a waiting retarget.
    #[must_use]
    pub const fn highest(&self) -> f32 {
        self.current.max(self.target).max(self.final_target())
    }

    /// Returns the lowest value among the current value, the active target, and a waiting retarget.
    #[must_use]
    pub const fn lowest(&self) -> f32 {
        self.current.min(self.target).min(self.final_target())
    }

    /// Reports whether the ramp has landed on its active target. A retarget may still wait for its start.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.remaining == 0
    }

    /// Reports whether advancing keeps the value unchanged, with neither an active ramp nor a waiting retarget.
    #[must_use]
    #[inline]
    pub const fn is_steady(&self) -> bool {
        self.remaining == 0 && self.pending.is_none()
    }

    /// Ends the ramp and any waiting retarget at the final target.
    pub const fn settle(&mut self) {
        *self = Self::new(self.final_target());
    }

    /// Advances once and lands exactly at the target to permit exact-neutral copy after settling.
    /// A pending retarget starts on the sample its delay counts down to.
    #[inline]
    pub fn advance(&mut self) -> f32 {
        if let Some(pending) = &mut self.pending {
            if pending.delay == 0 {
                let PendingTarget { value, samples, .. } = *pending;
                self.pending = None;
                self.start(value, samples);
            } else {
                pending.delay -= 1;
            }
        }
        if self.remaining != 0 {
            self.remaining -= 1;
            self.current = if self.remaining == 0 {
                self.target
            } else {
                self.current + self.step
            };
        }
        self.current
    }

    /// Tests exact settled identity through the next partition,
    /// which is safe because output copies original samples rather than cancelling bands.
    /// A retarget that starts within the next partition keeps the ramp unsettled. A later one does not,
    /// so a block's offset event does not change how the partitions before it are processed.
    #[must_use]
    #[inline]
    pub const fn settled_at(&self, value: f32) -> bool {
        let pending_starts_later = match self.pending {
            Some(pending) => pending.delay >= PARTITION_SIZE as u32,
            None => true,
        };
        self.remaining == 0 && pending_starts_later && self.current.to_bits() == value.to_bits()
    }

    /// Starts a ramp from the current value.
    fn start(&mut self, value: f32, samples: u32) {
        if samples == 0 {
            *self = Self::new(value);
            return;
        }
        self.target = value;
        self.remaining = samples;
        self.step = (value - self.current) / self.remaining as f32;
    }
}

/// Matches the reference smoother's double-precision floor, including rates with fractional ramp lengths.
#[must_use]
pub fn ramp_samples(sample_rate: f32) -> u32 {
    (f64::from(sample_rate) * RAMP_SECONDS).floor() as u32
}
