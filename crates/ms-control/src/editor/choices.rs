//! Settings of the editor, described once for the controls, for Settings, and for the context menus.

use plugin_shared_ui::interface::{InterfaceChoices, InterfaceValues, interface_choices};
use plugin_shared_ui::setting::{SettingChoice, parameter_choice};

use super::{EditorState, LISTEN_DELTA, LISTEN_STEREO, Message};
use crate::params::{
    BAND_COUNT_PARAMETER, LISTEN_PARAMETER, PAN_LAW_PARAMETER, PHASE_PARAMETER, SLOPE_PARAMETER, SOUND_SCHEMA,
};

/// Describes the number of bands.
pub fn band_count_choice(state: &EditorState) -> SettingChoice<Message> {
    sound_choice(state, "Bands", BAND_COUNT_PARAMETER).title("Band count")
}

/// Describes what the output carries, without the choice that plays what the Delta button plays.
/// That choice shows as Stereo.
pub fn listen_choice(state: &EditorState) -> SettingChoice<Message> {
    let mut choice = sound_choice(state, "Listen", LISTEN_PARAMETER);
    choice.options.truncate(LISTEN_DELTA);
    if choice.selected == Some(LISTEN_DELTA) {
        choice.selected = Some(LISTEN_STEREO);
    }
    choice
}

/// Describes how Pan moves the signal, which has an effect only on a stereo output.
pub fn pan_law_choice(state: &EditorState) -> SettingChoice<Message> {
    sound_choice(state, "Pan law", PAN_LAW_PARAMETER)
        .hint(
            "Transfer moves signal into the receiving channel. \
             Balance only attenuates the other channel",
        )
        .active(state.effects().is_effective(PAN_LAW_PARAMETER))
}

/// Describes the phase and the slope of the crossovers. Only minimum-phase crossovers have a slope to choose.
pub fn crossover_choices(state: &EditorState) -> [SettingChoice<Message>; 2] {
    [
        sound_choice(state, "Phase", PHASE_PARAMETER)
            .title("Crossover phase")
            .hint(
                "Linear-phase crossovers keep every band in phase with a latency of about 90 ms. \
                 Minimum-phase crossovers have no latency and shift the phase around each crossover",
            ),
        sound_choice(state, "Slope", SLOPE_PARAMETER)
            .title("Crossover slope")
            .hint("Slope of the minimum-phase crossovers. Linear-phase crossovers always use one octave")
            .active(state.effects().is_effective(SLOPE_PARAMETER)),
    ]
}

/// Describes the settings that every plugin's editor has.
pub fn editor_choices(state: &EditorState) -> InterfaceChoices<Message> {
    interface_choices(
        InterfaceValues {
            theme: state.theme.current(),
            scale: state.geometry.scale(),
            meter_range: state.preferences().meter_range,
        },
        Message::Interface,
    )
}

/// Describes the choice of a sound parameter.
fn sound_choice(state: &EditorState, caption: &'static str, id: u32) -> SettingChoice<Message> {
    let spec = SOUND_SCHEMA.parameter(id).expect("choice parameter");
    parameter_choice(caption, spec, state.sound.normalized(id)).map(Message::Control)
}
