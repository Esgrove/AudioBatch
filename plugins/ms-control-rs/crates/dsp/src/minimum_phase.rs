//! Minimum-phase processing of one sample, with zero latency.

use crate::controls::{StripValues, is_unity};
use crate::stages::{MidSide, input_stage, mono_output_stage, output_stage};

/// Processes one stereo sample.
///
/// Converting to Mid and Side and back is not exact, so neutral gains and Width skip it.
pub fn process_stereo(values: &StripValues, dry: [f32; 2]) -> [f32; 2] {
    let input = input_stage(values, dry);
    let unchanged = is_unity(values.mid_gain) && is_unity(values.side_gain) && is_unity(values.width);
    let processed = if unchanged {
        input
    } else {
        let source = MidSide::from_channels(input);
        MidSide {
            mid: source.mid * values.mid_gain,
            side: source.side * (values.side_gain * values.width),
        }
        .channels()
    };
    output_stage(values, processed, dry)
}

/// Processes one sample of a mono signal, which is its own Mid and has no Side.
pub fn process_mono(values: &StripValues, dry: f32) -> f32 {
    let mut processed = dry;
    if !is_unity(values.left_polarity) {
        processed *= values.left_polarity;
    }
    if !is_unity(values.mid_gain) {
        processed *= values.mid_gain;
    }
    mono_output_stage(values, processed, dry)
}
