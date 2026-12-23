//! Settings of the editor, described once for the controls, for Settings, and for the context menus.

use plugin_shared_ui::interface::{InterfaceChoices, InterfaceValues, interface_choices};
use plugin_shared_ui::setting::{SettingChoice, parameter_choice};

use super::{EditorState, LISTEN_DELTA, LISTEN_STEREO, Message};
use crate::params::{BAND_COUNT_PARAMETER, LISTEN_PARAMETER, SOUND_SCHEMA};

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
