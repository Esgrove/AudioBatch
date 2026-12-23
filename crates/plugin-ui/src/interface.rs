//! Settings of the editor itself, which every plugin offers in the Interface section of its Settings.

use iced::widget::{Column, Row, text};
use iced::{Alignment, Element};
use iced_baseview as iced;
use plugin_shared_framework::{EditorScale, MeterRange};

use crate::controls::{drop_down, explained_row, first_column, labeled_choice, settings_heading};
use crate::setting::SettingChoice;
use crate::theme;
use crate::theme_preference::EditorTheme;

/// Width of the word between the two ends of the meter range.
const RANGE_TO_WIDTH: f32 = 24.0;

/// Explains the theme choice.
pub const THEME_HINT: &str = "Colours of the editor. Every ImageControl and MS Control editor uses the same theme, \
    and the spectrogram plot stays dark.";
/// Explains the editor scale choice.
pub const EDITOR_SCALE_HINT: &str =
    "Scale every control of the editor. The window grows with it, and sound stays unchanged.";
/// Explains the bottom end of the meter range.
const METER_BOTTOM_HINT: &str = "Level at the bottom of the Mid and Side peak meters. \
    The top moves up when it would be closer than 12 dB.";
/// Explains the top end of the meter range.
const METER_TOP_HINT: &str = "Level at the top of the Mid and Side peak meters. \
    The bottom moves down when it would be closer than 12 dB.";

/// Current values of the settings of an editor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InterfaceValues {
    /// Theme that every editor shares.
    pub theme: EditorTheme,
    /// Scale of this instance's editor.
    pub scale: EditorScale,
    /// Range of this instance's peak meters.
    pub meter_range: MeterRange,
}

/// Settings that every plugin offers, for the Interface section and the menus.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InterfaceChoices<Message> {
    /// Dark or light theme of every editor.
    pub theme: SettingChoice<Message>,
    /// Scale of this instance's editor.
    pub scale: SettingChoice<Message>,
    /// Level at the bottom of this instance's peak meters.
    pub meter_bottom: SettingChoice<Message>,
    /// Level at the top of this instance's peak meters.
    pub meter_top: SettingChoice<Message>,
}

/// One edit of the settings of an editor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InterfaceChange {
    /// Selects the theme of every editor.
    Theme(EditorTheme),
    /// Selects the scale of this editor.
    Scale(EditorScale),
    /// Selects the level at the bottom of the peak meters, in dBFS.
    MeterBottom(i16),
    /// Selects the level at the top of the peak meters, in dBFS.
    MeterTop(i16),
}

/// Returns the text of a selectable meter level, such as "+6 dB", "0 dB", or "-48 dB".
#[must_use]
pub fn meter_level_label(decibels: i16) -> String {
    format!("{}{decibels} dB", if decibels > 0 { "+" } else { "" })
}

/// Returns the option text of an editor scale.
#[must_use]
pub const fn scale_label(scale: EditorScale) -> &'static str {
    match scale {
        EditorScale::Percent100 => "100%",
        EditorScale::Percent125 => "125%",
        EditorScale::Percent150 => "150%",
        EditorScale::Percent200 => "200%",
    }
}

/// Describes the settings of an editor with its current values.
#[must_use]
pub fn interface_choices<Message>(
    values: InterfaceValues,
    message: impl Fn(InterfaceChange) -> Message,
) -> InterfaceChoices<Message> {
    let levels = |choices: [i16; 7]| choices.map(|level| (meter_level_label(level), level));
    InterfaceChoices {
        theme: SettingChoice::new(
            "Theme",
            EditorTheme::ALL.map(|theme| (theme.label(), theme)),
            &values.theme,
            |theme| message(InterfaceChange::Theme(theme)),
        )
        .hint(THEME_HINT),
        scale: SettingChoice::new(
            "Editor scale",
            EditorScale::ALL.map(|scale| (scale_label(scale), scale)),
            &values.scale,
            |scale| message(InterfaceChange::Scale(scale)),
        )
        .hint(EDITOR_SCALE_HINT),
        meter_bottom: SettingChoice::new(
            "Meter range",
            levels(MeterRange::BOTTOM_CHOICES),
            &values.meter_range.bottom(),
            |level| message(InterfaceChange::MeterBottom(level)),
        )
        .title("Meter range minimum")
        .hint(METER_BOTTOM_HINT),
        meter_top: SettingChoice::new(
            "Meter range",
            levels(MeterRange::TOP_CHOICES),
            &values.meter_range.top(),
            |level| message(InterfaceChange::MeterTop(level)),
        )
        .title("Meter range maximum")
        .hint(METER_TOP_HINT),
    }
}

/// Builds the Interface section: the theme, the editor scale, and the range of the peak meters.
/// The theme options take the places of the first two scale options.
#[must_use]
pub fn interface_section<Message: Clone + 'static>(choices: InterfaceChoices<Message>) -> Element<'static, Message> {
    let column = first_column(&choices.scale);
    let caption = choices.meter_bottom.caption;
    let range = Row::new()
        .push(drop_down(choices.meter_bottom))
        .push(
            text("to")
                .size(theme::LABEL_SIZE)
                .line_height(theme::LINE_HEIGHT)
                .width(RANGE_TO_WIDTH)
                .align_x(iced::alignment::Horizontal::Center),
        )
        .push(drop_down(choices.meter_top))
        .align_y(Alignment::Center);
    Column::new()
        .push(settings_heading("Interface"))
        .push(explained_row(choices.theme, Some(column)))
        .push(explained_row(choices.scale, None))
        .push(labeled_choice(caption, range.into()))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every choice offers its values in order, selects the current one, and sends the change of an option.
    #[test]
    fn choices_name_and_select_their_values() {
        let values = InterfaceValues {
            theme: EditorTheme::Light,
            scale: EditorScale::Percent150,
            meter_range: MeterRange::default(),
        };
        let choices = interface_choices(values, |change| change);
        let labels = |choice: &SettingChoice<InterfaceChange>| {
            choice
                .options
                .iter()
                .map(|option| option.label.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(&choices.scale), ["100%", "125%", "150%", "200%"]);
        assert_eq!(
            labels(&choices.meter_top),
            ["-24 dB", "-18 dB", "-12 dB", "-6 dB", "0 dB", "+6 dB", "+12 dB"]
        );
        for (choice, change) in [
            (&choices.theme, InterfaceChange::Theme(EditorTheme::Light)),
            (&choices.scale, InterfaceChange::Scale(EditorScale::Percent150)),
            (&choices.meter_bottom, InterfaceChange::MeterBottom(-48)),
            (&choices.meter_top, InterfaceChange::MeterTop(6)),
        ] {
            let selected = choice
                .selected
                .and_then(|index| choice.options.get(index))
                .map(|option| option.message);
            assert_eq!(selected, Some(change), "{}", choice.title);
        }
    }
}
