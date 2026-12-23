//! Atomic state that the processor shares with the host adapter and the editor.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use crate::parameters::{
    GAIN_MAX_DECIBELS, GAIN_OFF_DECIBELS, Listen, OUTPUT_MAX_DECIBELS, OUTPUT_MIN_DECIBELS, PAN_MAX_PERCENT, PanLaw,
    StripParameters, WIDTH_MAX,
};

/// Parameters that any thread may publish and the processing thread samples once per block, without locks.
///
/// Each value is atomic on its own, so a block may see only a part of a concurrent publication.
#[derive(Debug)]
pub struct SharedState {
    /// Bits of the Mid gain in decibels.
    mid_decibels: AtomicU32,
    /// Bits of the Side gain in decibels.
    side_decibels: AtomicU32,
    /// Bits of Width.
    width: AtomicU32,
    /// Bits of Pan in percent.
    pan_percent: AtomicU32,
    /// Bits of the output gain in decibels.
    output_decibels: AtomicU32,
    /// Index of the Pan law.
    pan_law: AtomicU8,
    /// Index of the Listen choice.
    listen: AtomicU8,
    /// Whether the input channels trade places.
    swap: AtomicBool,
    /// Whether the left channel is inverted.
    invert_left: AtomicBool,
    /// Whether the right channel is inverted.
    invert_right: AtomicBool,
    /// Whether the output is the unprocessed input.
    bypass: AtomicBool,
}

impl SharedState {
    /// Starts with neutral parameters.
    pub(crate) fn new() -> Self {
        let neutral = StripParameters::default();
        Self {
            mid_decibels: atomic(neutral.mid_decibels),
            side_decibels: atomic(neutral.side_decibels),
            width: atomic(neutral.width),
            pan_percent: atomic(neutral.pan_percent),
            output_decibels: atomic(neutral.output_decibels),
            pan_law: AtomicU8::new(neutral.pan_law as u8),
            listen: AtomicU8::new(neutral.listen as u8),
            swap: AtomicBool::new(neutral.swap),
            invert_left: AtomicBool::new(neutral.invert_left),
            invert_right: AtomicBool::new(neutral.invert_right),
            bypass: AtomicBool::new(neutral.bypass),
        }
    }

    /// Publishes parameters for the next block, clamped to their ranges, without allocating or locking.
    /// A non-finite number keeps the value published before it.
    pub fn set_parameters(&self, parameters: &StripParameters) {
        store(
            &self.mid_decibels,
            parameters.mid_decibels,
            GAIN_OFF_DECIBELS,
            GAIN_MAX_DECIBELS,
        );
        store(
            &self.side_decibels,
            parameters.side_decibels,
            GAIN_OFF_DECIBELS,
            GAIN_MAX_DECIBELS,
        );
        store(&self.width, parameters.width, 0.0, WIDTH_MAX);
        store(
            &self.pan_percent,
            parameters.pan_percent,
            -PAN_MAX_PERCENT,
            PAN_MAX_PERCENT,
        );
        store(
            &self.output_decibels,
            parameters.output_decibels,
            OUTPUT_MIN_DECIBELS,
            OUTPUT_MAX_DECIBELS,
        );
        self.pan_law.store(parameters.pan_law as u8, Ordering::Relaxed);
        self.listen.store(parameters.listen as u8, Ordering::Relaxed);
        self.swap.store(parameters.swap, Ordering::Relaxed);
        self.invert_left.store(parameters.invert_left, Ordering::Relaxed);
        self.invert_right.store(parameters.invert_right, Ordering::Relaxed);
        self.bypass.store(parameters.bypass, Ordering::Relaxed);
    }

    /// Returns the published parameters.
    #[must_use]
    pub fn parameters(&self) -> StripParameters {
        StripParameters {
            mid_decibels: load(&self.mid_decibels),
            side_decibels: load(&self.side_decibels),
            width: load(&self.width),
            pan_percent: load(&self.pan_percent),
            output_decibels: load(&self.output_decibels),
            pan_law: PanLaw::from_index(usize::from(self.pan_law.load(Ordering::Relaxed))),
            listen: Listen::from_index(usize::from(self.listen.load(Ordering::Relaxed))),
            swap: self.swap.load(Ordering::Relaxed),
            invert_left: self.invert_left.load(Ordering::Relaxed),
            invert_right: self.invert_right.load(Ordering::Relaxed),
            bypass: self.bypass.load(Ordering::Relaxed),
        }
    }
}

/// Stores the bits of a number in an atomic.
const fn atomic(value: f32) -> AtomicU32 {
    AtomicU32::new(value.to_bits())
}

/// Publishes a finite number within a range, and ignores any other.
fn store(slot: &AtomicU32, value: f32, minimum: f32, maximum: f32) {
    if value.is_finite() {
        // Adding zero turns a negative zero into a positive one, so both count as the same target.
        slot.store((value.clamp(minimum, maximum) + 0.0).to_bits(), Ordering::Relaxed);
    }
}

/// Reads a published number.
fn load(slot: &AtomicU32) -> f32 {
    f32::from_bits(slot.load(Ordering::Relaxed))
}
