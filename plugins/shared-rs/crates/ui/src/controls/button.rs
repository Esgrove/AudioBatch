//! Text buttons of one height that show their selected and unavailable states.

use iced::widget::{button, text};
use iced::{Element, Length, Theme};
use iced_baseview as iced;

use crate::theme::{self, ColorRole};

/// Gives every button a compact, fixed target and disables unavailable features rather than simulating them.
#[must_use]
pub fn control<'a, Message: Clone + 'a>(
    label: &'a str,
    width: f32,
    message: Option<Message>,
    active: bool,
    accent: ColorRole,
) -> Element<'a, Message> {
    control_button(label, width, message, active, accent).into()
}

/// Shares the production button with event-only tests rather than simulating its messages.
#[must_use]
pub fn control_button<'a, Message: Clone + 'a>(
    label: &'a str,
    width: f32,
    message: Option<Message>,
    active: bool,
    accent: ColorRole,
) -> button::Button<'a, Message> {
    control_input(
        text(label)
            .size(theme::LABEL_SIZE)
            .line_height(theme::LINE_HEIGHT)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Center),
        width,
        message,
        active,
        accent,
    )
}

/// Retains production click and selected styling behavior independently of glyph rasterization.
#[must_use]
pub fn control_input<'a, Message: Clone + 'a, Renderer: iced::advanced::Renderer>(
    content: impl Into<iced::core::Element<'a, Message, Theme, Renderer>>,
    width: f32,
    message: Option<Message>,
    active: bool,
    accent: ColorRole,
) -> button::Button<'a, Message, Theme, Renderer> {
    button(content)
        .width(width)
        .height(24.0)
        .padding(0)
        .on_press_maybe(message)
        .style(move |theme, status| theme::control(theme, status, active, accent))
}
