//! Tooltips of the controls and meters that `ImageControl` and MS Control share,
//! so both explain them in the same words.
//!
//! Each says what the control does, how to read or use it, and when to act.
//! `cpp/plugin-shared/ui/Explanations.h` holds the same texts for the C++ plugins.

/// Explains the correlation meter.
pub const CORRELATION: &str = "Correlation of the left and right channels: +1 is in phase, as in mono, \
    0 is unrelated channels, and -1 is out of phase and cancels in mono. \
    Short dips below 0 are normal. Check the sound in mono when it stays there. \
    The line is live, the yellow highlight is the trend, and the trail is the recent range";
/// Explains the Phase of the crossovers.
pub const CROSSOVER_PHASE: &str = "Linear keeps every band in phase, with a latency of about 90 ms \
    and faint ringing before transients where the bands differ. \
    Minimum has no latency and shifts the phase around each crossover. \
    Use Linear for mixing and mastering, and Minimum for recording and live use";
/// Explains the Slope of the crossovers.
pub const CROSSOVER_SLOPE: &str = "How steeply the minimum-phase crossovers separate the bands. \
    48 dB/oct separates them more and shifts the phase more, and 24 dB/oct suits most material. \
    Linear-phase crossovers always use one octave";
/// Explains the Recover control.
pub const RECOVER: &str = "Adds the Side that Width below 1 removes back to Mid, rotated in phase by 90 degrees. \
    It has no effect with Width at 1 or above, or with Side off. \
    Try it when narrowing loses reverb or detail. Double-click to turn off";
/// Explains the Width control after the Mid and Side levels.
pub const WIDTH: &str = "Multiplies Side after the Mid and Side levels: 0 is mono, 1 is unchanged, \
    and 2 doubles Side. Check the sound in mono above 1. Double-click to reset";
