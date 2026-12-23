//! The Settings callout.

use iced::widget::{Column, Space, container, scrollable};
use iced::{Element, Length};
use iced_baseview as iced;
use plugin_shared_ui::controls::{build_info_row, radio_rows, settings_heading};
use plugin_shared_ui::interface::interface_section;
use plugin_shared_ui::theme;

use super::choices::{crossover_choices, editor_choices, pan_law_choice};
use super::{EditorState, Message};

/// Width of the callout.
pub const SETTINGS_WIDTH: f32 = 390.0;
/// Space between the edge of the callout and its content.
const PADDING: f32 = 12.0;
/// Space above the first heading, which has its own.
const TOP_PADDING: f32 = 4.0;
/// Gap between two sections.
const SECTION_GAP: f32 = 12.0;

/// Builds the callout with its sections.
pub fn settings(state: &EditorState) -> Element<'static, Message> {
    let processing = std::iter::once(pan_law_choice(state)).chain(crossover_choices(state));
    let content = Column::new()
        .push(settings_heading("Processing"))
        .push(radio_rows(processing))
        .push(Space::new().height(SECTION_GAP))
        .push(interface_section(editor_choices(state)))
        .push(Space::new().height(SECTION_GAP))
        .push(build_info_row(
            crate::PLUGIN_VERSION,
            env!("BUILD_TIME"),
            env!("GIT_COMMIT"),
        ));
    let padding = iced::Padding::new(PADDING).top(TOP_PADDING);
    container(scrollable(container(content).padding(padding)))
        .width(SETTINGS_WIDTH)
        .height(Length::Fill)
        .style(theme::callout)
        .into()
}
