//! Rows of a Settings callout: headings, toggles, sliders, and choices on one baseline.

use std::ops::RangeInclusive;

use iced::widget::{Column, Row, Space, checkbox, container, pick_list, radio, slider, text, tooltip};
use iced::{Alignment, Element, Length, Theme};
use iced_baseview as iced;

use super::{FocusSafeSlider, hint};
use crate::setting::{PERSISTENCE_SECONDS, SettingChoice, SettingToggle};
use crate::theme::{self, ColorRole};

/// Gap between two radio options of a settings choice, as in the C++ `RadioChoice`.
const RADIO_OPTION_GAP: f32 = 16.0;
/// Gap between a radio indicator and its option text.
const RADIO_TEXT_GAP: f32 = 6.0;
/// Opacity of a choice that has no effect now, which stays editable.
const INACTIVE_ALPHA: f32 = 0.45;
/// Height of one row of settings.
const ROW_HEIGHT: f32 = 28.0;

/// Width of the caption before a settings choice.
const CHOICE_LABEL_WIDTH: f32 = 112.0;
/// Width that the options of a settings choice share after its caption.
const CHOICE_WIDTH: f32 = SETTINGS_CONTENT_WIDTH - CHOICE_LABEL_WIDTH;

/// Width of the rows inside a Settings callout.
pub const SETTINGS_CONTENT_WIDTH: f32 = 366.0;

/// Display preference that a slider with a caption above it changes.
pub struct SettingSlider<Message> {
    /// Caption above the slider.
    pub caption: &'static str,
    /// Explanation of the setting.
    pub hint: &'static str,
    /// Current value.
    pub value: f32,
    /// Lowest and highest value.
    pub range: RangeInclusive<f32>,
    /// Distance between two values.
    pub step: f32,
    /// Current value as text, with its unit.
    pub text: String,
    /// Message that stores a value.
    pub message: fn(f32) -> Message,
}

/// Option of a drop-down, which shows its text and selects by its place.
#[derive(Clone, Debug, Eq, PartialEq)]
struct ListedOption {
    /// Place of the option in its choice.
    index: usize,
    /// Text of the option.
    label: String,
}

impl std::fmt::Display for ListedOption {
    /// Writes the text of the option.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.label)
    }
}

/// Shows a choice of a few options as one row of radio buttons after its caption.
///
/// Every option takes a column of the given width, or its natural width without one.
/// The row has the size, colours, and font of the toggles beside it.
/// Clicking the selected option keeps it selected.
/// Generic over the renderer, so tests can lay it out and click it without a GPU.
#[must_use]
pub fn radio_row<Message, Renderer>(
    choice: SettingChoice<Message>,
    column: Option<f32>,
) -> iced::core::Element<'static, Message, Theme, Renderer>
where
    Message: Clone + 'static,
    Renderer: iced::advanced::text::Renderer + 'static,
{
    let active = choice.active;
    let spacing = if column.is_some() { 0.0 } else { RADIO_OPTION_GAP };
    let row = choice.options.into_iter().enumerate().fold(
        Row::new().spacing(spacing).align_y(Alignment::Center),
        |row, (index, option)| {
            let message = option.message;
            let button = radio(option.label, index, choice.selected, move |_| message)
                .size(theme::CHECKBOX_SIZE)
                .spacing(RADIO_TEXT_GAP)
                .text_size(theme::LABEL_SIZE)
                .text_line_height(theme::LINE_HEIGHT)
                .style(move |theme, status| radio_style(theme, status, active));
            match column {
                Some(width) => row.push(container(button).width(width)),
                None => row.push(button),
            }
        },
    );
    captioned_row(choice.caption, active, row.into())
}

/// Shows choices as rows of radio buttons with their explanations, and lines their options up in columns.
#[must_use]
pub fn radio_rows<Message: Clone + 'static>(
    choices: impl IntoIterator<Item = SettingChoice<Message>>,
) -> Element<'static, Message> {
    let choices: Vec<_> = choices.into_iter().collect();
    let column = choices.iter().map(preferred_column).fold(0.0, f32::max);
    choices
        .into_iter()
        .fold(Column::new(), |rows, choice| {
            rows.push(explained_row(choice, Some(column)))
        })
        .into()
}

/// Shows a choice as a row of radio buttons with its explanation in a tooltip.
pub fn explained_row<Message: Clone + 'static>(
    choice: SettingChoice<Message>,
    column: Option<f32>,
) -> Element<'static, Message> {
    explained(choice.hint, radio_row(choice, column))
}

/// Returns the distance from the first option of a choice to the second one at their natural widths.
pub fn first_column<Message>(choice: &SettingChoice<Message>) -> f32 {
    choice
        .options
        .first()
        .map_or(0.0, |option| option_width(&option.label) + RADIO_OPTION_GAP)
}

/// Shows the options of a choice in a drop-down that fills its width, with its explanation in a tooltip.
#[must_use]
pub fn drop_down<Message: Clone + 'static>(choice: SettingChoice<Message>) -> Element<'static, Message> {
    let SettingChoice {
        hint,
        options,
        selected,
        ..
    } = choice;
    let listed: Vec<ListedOption> = options
        .iter()
        .enumerate()
        .map(|(index, option)| ListedOption {
            index,
            label: option.label.clone().into_owned(),
        })
        .collect();
    let selected = selected.and_then(|index| listed.get(index).cloned());
    let messages: Vec<Message> = options.into_iter().map(|option| option.message).collect();
    // The list only offers options that it was given, so every index has a message.
    let list = pick_list(listed, selected, move |option| {
        #[expect(clippy::indexing_slicing, reason = "the index comes from the same options")]
        messages[option.index].clone()
    })
    .text_size(theme::LABEL_SIZE)
    .padding([3.0, 8.0])
    .width(Length::Fill)
    .style(theme::choice)
    .menu_style(theme::choice_menu);
    explained(hint, list.into())
}

/// Shows a choice as a drop-down after its caption.
#[must_use]
pub fn drop_down_row<Message: Clone + 'static>(choice: SettingChoice<Message>) -> Element<'static, Message> {
    labeled_choice(choice.caption, drop_down(choice))
}

/// Shows a slider under its caption, with its value as text beside it.
#[must_use]
pub fn setting_slider<Message: Clone + 'static>(setting: SettingSlider<Message>) -> Element<'static, Message> {
    let caption = text(setting.caption)
        .size(theme::LABEL_SIZE)
        .line_height(theme::LINE_HEIGHT)
        .height(18.0);
    let row = Row::new()
        .push(
            container(FocusSafeSlider::new(
                slider(setting.range, setting.value, setting.message)
                    .step(setting.step)
                    .style(theme::parameter_slider),
            ))
            .padding([0.0, 6.0])
            .width(Length::Fill),
        )
        .push(
            container(
                text(setting.text)
                    .font(theme::MONO)
                    .size(theme::VALUE_SIZE)
                    .line_height(theme::LINE_HEIGHT)
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Center),
            )
            .width(76.0)
            .center_y(22.0)
            .style(theme::value),
        )
        .height(ROW_HEIGHT)
        .align_y(Alignment::Center);
    Column::new()
        .push(caption)
        .push(explained(setting.hint, row.into()))
        .into()
}

/// Shows the slider of a display's persistence in hundredths of a second.
#[must_use]
pub fn persistence_slider<Message: Clone + 'static>(
    hint: &'static str,
    seconds: f32,
    message: fn(f32) -> Message,
) -> Element<'static, Message> {
    setting_slider(SettingSlider {
        caption: "Persistence",
        hint,
        value: seconds,
        range: PERSISTENCE_SECONDS,
        step: 0.01,
        text: format!("{seconds:.2} s"),
        message,
    })
}

/// Shows a toggle as a checkbox with its explanation in a tooltip.
#[must_use]
pub fn settings_check<Message: Clone + 'static>(setting: SettingToggle<Message>) -> Element<'static, Message> {
    let message = setting.message;
    let check = container(
        checkbox(setting.enabled)
            .label(setting.label)
            .text_size(theme::LABEL_SIZE)
            .size(theme::CHECKBOX_SIZE)
            .style(theme::check)
            .on_toggle(move |_| message.clone()),
    )
    .center_y(ROW_HEIGHT);
    explained(setting.hint, check.into())
}

/// Separates settings groups with a shared heading baseline and following gap.
#[must_use]
pub fn settings_heading<'a, Message: 'a>(label: &'a str) -> Element<'a, Message> {
    Column::new()
        .push(
            container(
                text(label)
                    .font(theme::SEMIBOLD)
                    .size(theme::SECTION_TITLE_SIZE)
                    .line_height(theme::LINE_HEIGHT)
                    .style(theme::colored(ColorRole::Text)),
            )
            .height(24.0),
        )
        .push(Space::new().height(8.0))
        .into()
}

/// Places a settings choice after its fixed-width label on one row.
#[must_use]
pub fn labeled_choice<'a, Message: 'a, Renderer: iced::advanced::text::Renderer + 'a>(
    label: &'a str,
    choice: iced::core::Element<'a, Message, Theme, Renderer>,
) -> iced::core::Element<'a, Message, Theme, Renderer> {
    captioned_row(label, true, choice)
}

/// Shows the version, the build date, and the commit of a plugin as the footer of its Settings.
#[must_use]
pub fn build_info_row<Message: 'static>(version: &str, build_time: &str, commit: &str) -> Element<'static, Message> {
    text(build_info_text(version, build_time, commit))
        .size(theme::LABEL_SIZE)
        .line_height(theme::LINE_HEIGHT)
        .style(theme::colored(ColorRole::TextSecondary))
        .height(16.0)
        .into()
}

/// Returns the narrowest column that fits every option of a choice with its gap,
/// or a narrower one that still ends the last option inside the row.
fn preferred_column<Message>(choice: &SettingChoice<Message>) -> f32 {
    let widths = choice.options.iter().map(|option| option_width(&option.label));
    let widest = widths.clone().fold(0.0, f32::max);
    let last = widths.last().unwrap_or_default();
    let columns = choice.options.len().saturating_sub(1).max(1) as f32;
    (widest + RADIO_OPTION_GAP).min((CHOICE_WIDTH - last) / columns)
}

/// Joins the version, build date, and commit into one line, such as "Version 1.0.0 · 2026-12-19 · 1a2b3c4d".
/// The build script records the UTC time as "YYYY-MM-DD_HH:MM:SS", and the footer shows only its date.
fn build_info_text(version: &str, build_time: &str, commit: &str) -> String {
    let build_date = build_time.split_once('_').map_or(build_time, |(date, _)| date);
    format!("Version {version} · {build_date} · {commit}")
}

/// Places a control after its caption, which is dimmed while the setting has no effect.
fn captioned_row<'a, Message: 'a, Renderer: iced::advanced::text::Renderer + 'a>(
    caption: &'a str,
    active: bool,
    control: iced::core::Element<'a, Message, Theme, Renderer>,
) -> iced::core::Element<'a, Message, Theme, Renderer> {
    Row::new()
        .push(
            text(caption)
                .size(theme::LABEL_SIZE)
                .line_height(theme::LINE_HEIGHT)
                .style(move |theme: &Theme| text::Style {
                    color: Some(theme::palette(theme).text.scale_alpha(opacity(active))),
                })
                .width(CHOICE_LABEL_WIDTH),
        )
        .push(control)
        .height(ROW_HEIGHT)
        .align_y(Alignment::Center)
        .into()
}

/// Adds the explanation of a setting in a tooltip, unless it has none.
fn explained<Message: 'static>(
    explanation: &'static str,
    content: Element<'static, Message>,
) -> Element<'static, Message> {
    if explanation.is_empty() {
        content
    } else {
        hint(content, explanation, tooltip::Position::Bottom)
    }
}

/// Returns the opacity of a choice with or without an effect.
const fn opacity(active: bool) -> f32 {
    if active { 1.0 } else { INACTIVE_ALPHA }
}

/// Styles a radio option, dimmed while its choice has no effect.
fn radio_style(theme: &Theme, status: radio::Status, active: bool) -> radio::Style {
    let style = theme::radio_option(theme, status);
    let alpha = opacity(active);
    radio::Style {
        dot_color: style.dot_color.scale_alpha(alpha),
        border_color: style.border_color.scale_alpha(alpha),
        text_color: style.text_color.map(|color| color.scale_alpha(alpha)),
        ..style
    }
}

/// Returns the width of one option with its indicator.
fn option_width(option: &str) -> f32 {
    theme::CHECKBOX_SIZE + RADIO_TEXT_GAP + theme::text_width(option, theme::TEXT, theme::LABEL_SIZE)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The footer names the version, the date without the time, and the commit.
    #[test]
    fn the_footer_shows_the_version_build_date_and_commit() {
        assert_eq!(
            build_info_text("1.2.3", "2026-12-19_10:11:12", "1a2b3c4d"),
            "Version 1.2.3 · 2026-12-19 · 1a2b3c4d"
        );
        assert_eq!(build_info_text("1.2.3", "unknown", ""), "Version 1.2.3 · unknown · ");
    }

    /// The options of a wide choice stay inside the row, and those of a narrow one keep their gap.
    #[test]
    fn columns_fit_their_options() {
        let choice =
            |labels: [&'static str; 3]| SettingChoice::new("Choice", labels.map(|label| (label, label)), &"", |_| ());
        let narrow = choice(["A", "B", "Wide"]);
        let widest = option_width("Wide");
        assert!((preferred_column(&narrow) - (widest + RADIO_OPTION_GAP)).abs() < f32::EPSILON);
        let long = choice(["A rather long option", "Another long option", "One more long option"]);
        assert!(preferred_column(&long).mul_add(2.0, option_width("One more long option")) <= CHOICE_WIDTH + 0.01);
    }
}
