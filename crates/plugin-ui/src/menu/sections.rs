//! Rows that the menus of several elements share.

use plugin_shared_framework::ParameterSpec;

use super::MenuItem;
use crate::interface::InterfaceChoices;
use crate::sound_editor::ControlMessage;
use crate::user_guide::USER_GUIDE_LABEL;

/// Label of the row that restores a parameter's default.
const RESET_LABEL: &str = "Reset to default";

/// Returns the rows of a slider: one that resets its parameter and one that opens its value entry.
/// The reset moves a linked parameter with it, like a double click.
#[must_use]
pub fn parameter_slider_items(spec: ParameterSpec) -> Vec<MenuItem<ControlMessage>> {
    vec![
        MenuItem::action(RESET_LABEL, ControlMessage::Reset(spec.id)),
        MenuItem::action("Edit value", ControlMessage::NumericFocus(spec.id)),
    ]
}

/// Returns the row of a button that resets its switch.
#[must_use]
pub fn parameter_button_items(spec: ParameterSpec) -> Vec<MenuItem<ControlMessage>> {
    vec![MenuItem::action(RESET_LABEL, ControlMessage::Reset(spec.id))]
}

/// Returns the rows that the peak meters and their scale share:
/// one that forgets the held peaks, and both ends of the meter range.
#[must_use]
pub fn meter_items<Message>(reset: Message, choices: InterfaceChoices<Message>) -> Vec<MenuItem<Message>> {
    vec![
        MenuItem::action("Reset peak hold", reset),
        MenuItem::choice(choices.meter_top),
        MenuItem::choice(choices.meter_bottom),
    ]
}

/// Returns the rows that end every menu: the theme, the editor scale, and the ways to Settings and the user guide.
#[must_use]
pub fn general_items<Message>(
    choices: InterfaceChoices<Message>,
    settings: Message,
    user_guide: Message,
) -> Vec<MenuItem<Message>> {
    vec![
        MenuItem::Separator,
        MenuItem::choice(choices.theme),
        MenuItem::choice(choices.scale),
        MenuItem::action("Settings...", settings),
        MenuItem::action(USER_GUIDE_LABEL, user_guide),
    ]
}
