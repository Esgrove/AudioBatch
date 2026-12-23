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

/// Shows a choice of two or three options as one row of radio buttons after its caption.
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
    let row = options.iter().fold(
        Row::new().spacing(RADIO_OPTION_GAP).align_y(Alignment::Center),
        |row, &(option, value)| {
            row.push(
                radio(option, value, Some(selected), message)
                    .size(theme::CHECKBOX_SIZE)
                    .spacing(RADIO_TEXT_GAP)
                    .text_size(theme::LABEL_SIZE)
                    .text_line_height(theme::LINE_HEIGHT)
                    .style(theme::radio_option),
            )
        },
    );
    labeled_choice(label, row.into())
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
                .width(112.0),
        )
        .push(choice)
        .height(28.0)
        .align_y(Alignment::Center)
        .into()
}
