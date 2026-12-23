//! Rows of a Settings callout: headings, toggles, sliders, and choices on one baseline.

use iced::widget::{Column, Row, Space, checkbox, container, radio, slider, text};
use iced::{Alignment, Element, Length, Theme};
use iced_baseview as iced;

use super::FocusSafeSlider;
use crate::theme::{self, ColorRole};

/// Gap between two radio options of a settings choice, as in the C++ `RadioChoice`.
const RADIO_OPTION_GAP: f32 = 16.0;
/// Gap between a radio indicator and its option text.
const RADIO_TEXT_GAP: f32 = 6.0;

/// Width of the caption before a settings choice.
const CHOICE_LABEL_WIDTH: f32 = 112.0;
/// Width that the options of a settings choice share after its caption.
const CHOICE_WIDTH: f32 = SETTINGS_CONTENT_WIDTH - CHOICE_LABEL_WIDTH;

/// Width of the rows inside a Settings callout.
pub const SETTINGS_CONTENT_WIDTH: f32 = 366.0;

/// Row of radio buttons after a caption, whose options can line up with those of other rows.
pub struct RadioRow<'a, V> {
    /// Caption of the choice.
    label: &'static str,
    /// Text and value of every option.
    options: &'a [(&'static str, V)],
    /// Value of the selected option.
    selected: V,
    /// Distance between the starts of two options, or the natural width of each one.
    column: Option<f32>,
}

impl<'a, V: Copy + Eq + 'static> RadioRow<'a, V> {
    /// Describes a choice whose options follow each other at their natural widths.
    #[must_use]
    pub const fn new(label: &'static str, options: &'a [(&'static str, V)], selected: V) -> Self {
        Self {
            label,
            options,
            selected,
            column: None,
        }
    }

    /// Places the options in columns of this width.
    #[must_use]
    pub const fn column(mut self, width: f32) -> Self {
        self.column = Some(width);
        self
    }

    /// Returns the distance from the first option to the second one at their natural widths.
    #[must_use]
    pub fn first_column(&self) -> f32 {
        self.options
            .first()
            .map_or(0.0, |(option, _)| option_width(option) + RADIO_OPTION_GAP)
    }

    /// Returns the narrowest column that fits every option with its gap,
    /// or a narrower one that still ends the last option inside the row.
    #[must_use]
    pub fn preferred_column(&self) -> f32 {
        let widest = self
            .options
            .iter()
            .map(|(option, _)| option_width(option))
            .fold(0.0, f32::max);
        let last = self.options.last().map_or(0.0, |(option, _)| option_width(option));
        let columns = self.options.len().saturating_sub(1).max(1) as f32;
        (widest + RADIO_OPTION_GAP).min((CHOICE_WIDTH - last) / columns)
    }

    /// Builds the row with the message of the option that is clicked.
    #[must_use]
    pub fn view<Message, Renderer>(
        self,
        message: fn(V) -> Message,
    ) -> iced::core::Element<'static, Message, Theme, Renderer>
    where
        Message: Clone + 'static,
        Renderer: iced::advanced::text::Renderer + 'static,
    {
        let spacing = if self.column.is_some() { 0.0 } else { RADIO_OPTION_GAP };
        let row = self.options.iter().fold(
            Row::new().spacing(spacing).align_y(Alignment::Center),
            |row, &(option, value)| {
                let option = radio(option, value, Some(self.selected), message)
                    .size(theme::CHECKBOX_SIZE)
                    .spacing(RADIO_TEXT_GAP)
                    .text_size(theme::LABEL_SIZE)
                    .text_line_height(theme::LINE_HEIGHT)
                    .style(theme::radio_option);
                match self.column {
                    Some(width) => row.push(container(option).width(width)),
                    None => row.push(option),
                }
            },
        );
        labeled_choice(self.label, row.into())
    }
}

/// Pairs a display preference slider with its formatted value without host sound automation.
#[must_use]
pub fn setting_slider<Message: Clone + 'static>(
    value: f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    change: fn(f32) -> Message,
    label: String,
) -> Element<'static, Message> {
    Row::new()
        .push(
            container(FocusSafeSlider::new(
                slider(range, value, change).step(step).style(theme::parameter_slider),
            ))
            .padding([0.0, 6.0])
            .width(Length::Fill),
        )
        .push(
            container(
                text(label)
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
        .height(28.0)
        .align_y(Alignment::Center)
        .into()
}

/// Builds a display preference toggle without creating a sound-parameter gesture.
#[must_use]
pub fn settings_check<'a, Message: Clone + 'a>(
    label: &'a str,
    checked: bool,
    message: Option<Message>,
) -> Element<'a, Message> {
    container(
        checkbox(checked)
            .label(label)
            .text_size(theme::LABEL_SIZE)
            .size(theme::CHECKBOX_SIZE)
            .style(theme::check)
            .on_toggle_maybe(message.map(|message| move |_| message.clone())),
    )
    .center_y(28.0)
    .into()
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

/// Shows a choice of a few options as one row of radio buttons after its caption.
///
/// The row has the size, colours, and font of the toggles beside it.
/// Clicking the selected option keeps it selected.
/// Generic over the renderer, so tests can lay it out and click it without a GPU.
#[must_use]
pub fn radio_choice<V, Message, Renderer>(
    label: &'static str,
    options: &[(&'static str, V)],
    selected: V,
    message: fn(V) -> Message,
) -> iced::core::Element<'static, Message, Theme, Renderer>
where
    V: Copy + Eq + 'static,
    Message: Clone + 'static,
    Renderer: iced::advanced::text::Renderer + 'static,
{
    RadioRow::new(label, options, selected).view(message)
}

/// Places a settings choice after its fixed-width label on one row.
#[must_use]
pub fn labeled_choice<'a, Message: 'a, Renderer: iced::advanced::text::Renderer + 'a>(
    label: &'a str,
    choice: iced::core::Element<'a, Message, Theme, Renderer>,
) -> iced::core::Element<'a, Message, Theme, Renderer> {
    Row::new()
        .push(
            text(label)
                .size(theme::LABEL_SIZE)
                .line_height(theme::LINE_HEIGHT)
                .width(CHOICE_LABEL_WIDTH),
        )
        .push(choice)
        .height(28.0)
        .align_y(Alignment::Center)
        .into()
}

/// Returns the width of one option with its indicator.
fn option_width(option: &str) -> f32 {
    theme::CHECKBOX_SIZE + RADIO_TEXT_GAP + theme::text_width(option, theme::TEXT, theme::LABEL_SIZE)
}
