//! Controls that every plugin editor builds its layout from.
//!
//! The controls of sound parameters publish [`ControlMessage`](crate::sound_editor::ControlMessage)s,
//! which an editor maps into its own message type.
//! The others are generic over the message, because each plugin gives them its own actions.

use iced::widget::{container, pin, text, tooltip};
use iced::{Element, Rectangle};
use iced_baseview as iced;
use plugin_shared_framework::ParameterSpec;

use crate::sound_editor::ControlMessage;
use crate::theme;

mod build_info;
mod button;
mod channel;
mod chrome;
mod dimmed;
mod numeric_input;
mod preset_panel;
mod settings;
mod slider;
mod values;

pub use self::build_info::build_info_row;
pub use self::button::{control, control_button, control_input, segments};
pub use self::slider::{FocusSafeSlider, modal_background};
pub use channel::ChannelAction;
pub use chrome::{Chrome, Direction, Symbol};
pub use dimmed::{DIMMED_OPACITY, Dimmed};
pub use numeric_input::{NumericField, numeric_input};
pub use preset_panel::{PRESET_FIELD_MAX_WIDTH, TOOLBAR_HEIGHT, preset_panel, processing_toolbar};
pub use settings::{
    SETTINGS_CONTENT_WIDTH, SettingSlider, drop_down, drop_down_row, labeled_choice, persistence_slider, radio_row,
    radio_rows, setting_slider, settings_check, settings_heading,
};
pub(crate) use settings::{explained_row, first_column};
pub use values::{compact_text_width, format_compact_value, format_frequency, format_value};

/// Builds the slider of one parameter in its normalized domain.
/// A double click resets it, Shift moves it finely, and Enter opens its exact value entry.
#[must_use]
pub fn parameter_slider(spec: ParameterSpec, value: f64, height: f32) -> FocusSafeSlider<'static, f64, ControlMessage> {
    let id = spec.id;
    FocusSafeSlider::new(
        iced::widget::slider(0.0..=1.0, value, move |value| ControlMessage::Change(id, value))
            .step(0.001_f64)
            .shift_step(0.0001_f64)
            .default(spec.default_normalized)
            .height(height)
            .style(theme::parameter_slider),
    )
    .id(format!("parameter-slider-{id}"))
    .on_release(ControlMessage::EndGesture)
    .on_numeric(ControlMessage::NumericFocus(id))
}

/// Pins a real retained widget into an independently testable logical target.
#[must_use]
pub fn at<'a, Message: 'a>(content: impl Into<Element<'a, Message>>, bounds: Rectangle) -> Element<'a, Message> {
    pin(container(content).width(bounds.width).height(bounds.height))
        .x(bounds.x)
        .y(bounds.y)
        .into()
}

/// Shows a control's explanation in a tooltip bubble beside it.
#[must_use]
pub fn hint<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    explanation: impl Into<String>,
    position: tooltip::Position,
) -> Element<'a, Message> {
    tooltip(
        content,
        container(
            text(explanation.into())
                .size(theme::LABEL_SIZE)
                .line_height(theme::LINE_HEIGHT),
        )
        .max_width(theme::TOOLTIP_MAX_WIDTH)
        .padding([4.0, 8.0])
        .style(theme::tooltip),
        position,
    )
    .gap(4.0)
    .into()
}

/// Returns the key that combines with letters in the editor shortcuts, as the C++ tooltips name it.
#[must_use]
pub const fn shortcut_modifier() -> &'static str {
    if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" }
}
