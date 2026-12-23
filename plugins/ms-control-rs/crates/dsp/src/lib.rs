//! Framework-independent Mid/Side processing of one track for MS Control RS.
//!
//! The strip swaps and inverts the channels, scales Mid and Side, narrows or widens, pans, and sets the output level.
//! Every control glides from the first sample that it changes on, so no result depends on the host's block sizes,
//! and neutral settings return the input bit for bit.
//! Mutable processing state belongs to the host's processing thread, and [`SharedState`] carries the controls to it.

mod controls;
mod minimum_phase;
mod parameters;
mod processor;
mod shared;
mod stages;

pub use parameters::{
    GAIN_MAX_DECIBELS, GAIN_OFF_DECIBELS, Listen, OUTPUT_MAX_DECIBELS, OUTPUT_MIN_DECIBELS, PAN_MAX_PERCENT, PanLaw,
    StripOffsets, StripParameters, WIDTH_MAX,
};
pub use processor::{PreparedProcessing, StripLayout, StripProcessor};
pub use shared::SharedState;
