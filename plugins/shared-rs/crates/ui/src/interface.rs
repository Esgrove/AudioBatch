//! Settings of the editor itself, which every plugin offers in the Interface section of its Settings.

use iced::widget::{Column, Row, pick_list, text, tooltip};
use iced::{Alignment, Element, Length};
use iced_baseview as iced;
use plugin_shared_framework::{EditorScale, MeterRange};

use crate::controls::{RadioRow, hint, labeled_choice, settings_heading};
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

/// One end of the meter range as its drop-down shows it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct MeterLevel(i16);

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

impl std::fmt::Display for MeterLevel {
    /// Writes the level with its sign and unit, such as "+6 dB", "0 dB", or "-48 dB".
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&meter_level_label(self.0))
    }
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

/// Builds the Interface section: the theme, the editor scale, and the range of the peak meters.
/// The theme options take the places of the first two scale options.
#[must_use]
pub fn interface_section<Message: Clone + 'static>(
    values: InterfaceValues,
    message: fn(InterfaceChange) -> Message,
) -> Element<'static, Message> {
    let scales = EditorScale::ALL.map(|scale| (scale_label(scale), InterfaceChange::Scale(scale)));
    let themes = EditorTheme::ALL.map(|theme| (theme.label(), InterfaceChange::Theme(theme)));
    let scale_row = RadioRow::new("Editor scale", &scales, InterfaceChange::Scale(values.scale));
    let theme_row =
        RadioRow::new("Theme", &themes, InterfaceChange::Theme(values.theme)).column(scale_row.first_column());
    Column::new()
        .push(settings_heading("Interface"))
        .push(hint(theme_row.view(message), THEME_HINT, tooltip::Position::Bottom))
        .push(hint(
            scale_row.view(message),
            EDITOR_SCALE_HINT,
            tooltip::Position::Bottom,
        ))
        .push(meter_range_choice(values.meter_range, message))
        .into()
}

/// Shows both ends of the meter range as drop-downs on one row.
fn meter_range_choice<Message: Clone + 'static>(
    range: MeterRange,
    message: fn(InterfaceChange) -> Message,
) -> Element<'static, Message> {
    let ends = Row::new()
        .push(level_choice(
            MeterRange::BOTTOM_CHOICES,
            range.bottom(),
            METER_BOTTOM_HINT,
            move |level| message(InterfaceChange::MeterBottom(level.0)),
        ))
        .push(
            text("to")
                .size(theme::LABEL_SIZE)
                .line_height(theme::LINE_HEIGHT)
                .width(RANGE_TO_WIDTH)
                .align_x(iced::alignment::Horizontal::Center),
        )
        .push(level_choice(
            MeterRange::TOP_CHOICES,
            range.top(),
            METER_TOP_HINT,
            move |level| message(InterfaceChange::MeterTop(level.0)),
        ))
        .align_y(Alignment::Center);
    labeled_choice("Meter range", ends.into())
}

/// Shows the levels of one end of the range in a drop-down.
fn level_choice<Message: Clone + 'static>(
    choices: [i16; 7],
    selected: i16,
    explanation: &'static str,
    message: impl Fn(MeterLevel) -> Message + 'static,
) -> Element<'static, Message> {
    hint(
        pick_list(choices.map(MeterLevel), Some(MeterLevel(selected)), message)
            .text_size(theme::LABEL_SIZE)
            .padding([3.0, 8.0])
            .width(Length::Fill)
            .style(theme::choice)
            .menu_style(theme::choice_menu),
        explanation,
        tooltip::Position::Bottom,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_name_every_choice() {
        assert_eq!(EditorScale::ALL.map(scale_label), ["100%", "125%", "150%", "200%"]);
        assert_eq!(
            [-48, 0, 6].map(|level| MeterLevel(level).to_string()),
            ["-48 dB", "0 dB", "+6 dB"]
        );
    }
}
