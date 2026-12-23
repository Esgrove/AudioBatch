//! Text buttons of one height that show their selected and unavailable states.

use iced::widget::{Row, button, text};
use iced::{Element, Length, Theme};
use iced_baseview as iced;

use crate::setting::SettingChoice;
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

/// Shows the options of a choice as joined buttons of equal width that together are as wide as given.
///
/// The row has no caption, and its explanation is left to the caller, because both depend on where it stands.
#[must_use]
pub fn segments<Message: Clone + 'static>(choice: SettingChoice<Message>, width: f32) -> Element<'static, Message> {
    let SettingChoice { options, selected, .. } = choice;
    let last = options.len().saturating_sub(1);
    let segment_width = width / options.len().max(1) as f32;
    options
        .into_iter()
        .enumerate()
        .fold(Row::new(), |row, (index, option)| {
            let is_selected = selected == Some(index);
            let label = text(option.label)
                .size(theme::LABEL_SIZE)
                .line_height(theme::LINE_HEIGHT)
                .center();
            let segment = control_input(
                label.width(Length::Fill).height(Length::Fill),
                segment_width,
                Some(option.message),
                is_selected,
                ColorRole::Accent,
            );
            row.push(segment.style(move |theme, status| {
                let mut style = theme::control(theme, status, is_selected, ColorRole::Accent);
                style.border.radius = segment_radius(index, last);
                style
            }))
        })
        .into()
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

/// Rounds the outer corners of the first and the last segment only.
fn segment_radius(index: usize, last: usize) -> iced::border::Radius {
    let outer = |is_outer| if is_outer { theme::CONTROL_RADIUS } else { 0.0 };
    let (left, right) = (outer(index == 0), outer(index == last));
    iced::border::Radius {
        top_left: left,
        top_right: right,
        bottom_right: right,
        bottom_left: left,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the ends of a row of segments are round, and a single segment is round on both sides.
    #[test]
    fn segments_are_round_at_the_ends() {
        let sides = |index, last| {
            let radius = segment_radius(index, last);
            assert_eq!(radius.top_left, radius.bottom_left);
            assert_eq!(radius.top_right, radius.bottom_right);
            [radius.top_left, radius.top_right]
        };
        let round = theme::CONTROL_RADIUS;
        assert_eq!(sides(0, 2), [round, 0.0]);
        assert_eq!(sides(1, 2), [0.0, 0.0]);
        assert_eq!(sides(2, 2), [0.0, round]);
        assert_eq!(sides(0, 0), [round, round]);
    }
}
