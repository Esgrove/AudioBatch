//! Framework-independent Mid/Side processing of one track for MS Control RS.
//!
//! The strip swaps and inverts the channels, scales Mid and Side, narrows or widens, pans, and sets the output level.
//! Recover returns the Side that narrowing removes to Mid with its phase shifted by 90 degrees,
//! and two to four bands trim Mid, Side, and Width on top of the global controls.
//! They split with zero latency and minimum phase, or with linear phase behind a constant latency.
//! Listen, Delta, Mono, and the band solos audition parts of the result.
//! Every control glides from the first sample that it changes on, so no result depends on the host's block sizes,
//! and neutral settings return the input bit for bit.
//! [`scope`] turns the final output into the particles and the history of the stereo scope.
//! Mutable processing state belongs to the host's processing thread, and [`SharedState`] carries the controls to it.

mod controls;
mod linear_phase;
mod minimum_phase;
mod monitoring;
mod parameters;
mod processor;
pub mod scope;
mod shared;
mod stages;

pub use monitoring::{OutputMeters, ScopeStream};
pub use parameters::{
    BandOffsets, BandParameters, CROSSOVER_COUNT, CROSSOVER_MAX_HERTZ, CROSSOVER_MIN_HERTZ, DEFAULT_CROSSOVERS,
    GAIN_MAX_DECIBELS, GAIN_OFF_DECIBELS, Listen, MAX_BANDS, MIN_BANDS, OUTPUT_MAX_DECIBELS, OUTPUT_MIN_DECIBELS,
    PAN_MAX_PERCENT, PanLaw, RECOVER_MAX_PERCENT, StripOffsets, StripParameters, WIDTH_MAX,
};
pub use plugin_shared_dsp::{CrossoverError, CrossoverSlope, PhaseMode};
pub use processor::{PreparedProcessing, StripLayout, StripProcessor};
pub use shared::SharedState;
