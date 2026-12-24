//! Explanations of the parameter controls, which their tooltips show.

use std::borrow::Cow;

use plugin_shared_ui::controls::shortcut_modifier;
use plugin_shared_ui::explanations;

use crate::params::{
    BAND_COUNT_PARAMETER, BAND_PARAMETERS, BYPASS_PARAMETER, CROSSOVER_PARAMETERS, DELTA_PARAMETER,
    INVERT_LEFT_PARAMETER, INVERT_RIGHT_PARAMETER, LISTEN_PARAMETER, MID_PARAMETER, MONO_PARAMETER,
    OUTPUT_GAIN_PARAMETER, PAN_PARAMETER, RECOVER_PARAMETER, SIDE_PARAMETER, SWAP_PARAMETER, WIDTH_PARAMETER,
};

/// Explains the measured width.
pub const WIDTH_READOUT_HINT: &str = "Level of Side relative to Mid in the output: 0 is mono, \
    and 1 is as much Side as Mid. Above 1 the Side is louder, so check the sound in mono";

/// Returns the explanation of a parameter's control. Pan names its law, which has no control beside it.
pub fn parameter_hint(id: u32, pan_law: &str) -> Cow<'static, str> {
    let modifier = shortcut_modifier();
    match id {
        MID_PARAMETER => "Level of Mid, what both channels share. Double-click to reset".into(),
        SIDE_PARAMETER => "Level of Side, what differs between the channels, before Width. \
             Off makes the output mono. Double-click to reset"
            .into(),
        WIDTH_PARAMETER => explanations::WIDTH.into(),
        RECOVER_PARAMETER => explanations::RECOVER.into(),
        PAN_PARAMETER => format!(
            "Moves the image left or right, after Width and Recover, with the {pan_law} pan law of Settings. \
             Double-click to centre"
        )
        .into(),
        OUTPUT_GAIN_PARAMETER => "Output level. Double-click to reset".into(),
        SWAP_PARAMETER => "Swaps the input channels before the other processing".into(),
        INVERT_LEFT_PARAMETER => "Inverts the polarity of the left input".into(),
        INVERT_RIGHT_PARAMETER => "Inverts the polarity of the right input".into(),
        LISTEN_PARAMETER => {
            "Stereo plays the output. Mid plays only what both channels share, and Side only what differs, \
             each on both channels. The scope shows Side in its own direction, and the meters measure what you hear"
                .into()
        }
        MONO_PARAMETER => "Folds the final output to mono, after Listen, Delta, and Bypass. \
             Sound that gets quieter or disappears was wide or out of phase. \
             The scope and the meters show the result, and renders include it, so turn it off afterwards"
            .into(),
        DELTA_PARAMETER => format!(
            "Plays only what the processing changes: the output minus the input. Silence means that nothing changes. \
             The scope and the meters show the difference too. Bypass turns it off ({modifier}+D)"
        )
        .into(),
        BYPASS_PARAMETER => format!("Passes the input through unchanged, with a short crossfade ({modifier}+B)").into(),
        BAND_COUNT_PARAMETER => {
            "Number of bands that split Mid and Side for their own trims, using the crossover Phase and Slope of \
             Settings. Bands at neutral leave the signal untouched"
                .into()
        }
        _ if CROSSOVER_PARAMETERS.contains(&id) => {
            "Frequency between this band and the one above it. Double-click to reset".into()
        }
        _ => band_hint(id).into(),
    }
}

/// Returns the explanation of a band's control, or an empty text for any other parameter.
fn band_hint(id: u32) -> &'static str {
    if let Some(action) = super::band_channel_action(id) {
        return action.band_hint();
    }
    BAND_PARAMETERS
        .iter()
        .find_map(|band| {
            [
                (
                    band.mid,
                    "Mid trim of this band, on top of the Mid level. Double-click to reset",
                ),
                (
                    band.side,
                    "Side trim of this band, on top of the Side level. Double-click to reset",
                ),
                (
                    band.width,
                    "Width of this band, multiplying the Width of the image. Double-click to reset",
                ),
                (
                    band.solo,
                    "Solo: listen to this band only. Solo several bands to hear them together. \
                     With Delta, only what the processing changes in them",
                ),
            ]
            .into_iter()
            .find_map(|(control, hint)| (control == id).then_some(hint))
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::{PAN_LAW_PARAMETER, PARAMETER_COUNT, PHASE_PARAMETER, SLOPE_PARAMETER};

    /// Every control outside Settings has an explanation, and the settings carry theirs with their choices.
    #[test]
    fn every_control_is_explained() {
        for id in 0..PARAMETER_COUNT as u32 {
            let in_settings = [PAN_LAW_PARAMETER, PHASE_PARAMETER, SLOPE_PARAMETER].contains(&id);
            assert_eq!(parameter_hint(id, "Balance").is_empty(), in_settings, "{id}");
        }
        assert!(parameter_hint(PAN_PARAMETER, "Balance").contains("the Balance pan law"));
    }
}
