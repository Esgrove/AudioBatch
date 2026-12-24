//! The Settings callout.

use iced::widget::{Column, Space, container, scrollable};
use iced::{Element, Length};
use iced_baseview as iced;
use plugin_shared_ui::controls::{
    build_info_row, drop_down_row, persistence_slider, radio_rows, settings_check, settings_heading,
};
use plugin_shared_ui::interface::interface_section;
use plugin_shared_ui::theme;
use plugin_shared_ui::user_guide::user_guide_row;

use super::choices::{crossover_choices, editor_choices, pan_law_choice};
use super::scope::options::{ScopeChoices, ScopeToggles, persistence_message};
use super::{EditorState, Message};
use crate::editor_preferences::ScopePreferences;

/// Width of the callout.
pub const SETTINGS_WIDTH: f32 = 390.0;
/// Space between the edge of the callout and its content.
const PADDING: f32 = 12.0;
/// Space above the first heading, which has its own.
const TOP_PADDING: f32 = 4.0;
/// Gap between two sections.
const SECTION_GAP: f32 = 12.0;
/// Gap between the button and the line of the footer.
const FOOTER_GAP: f32 = 8.0;

/// Builds the callout with its sections.
pub fn settings(state: &EditorState) -> Element<'static, Message> {
    let processing = std::iter::once(pan_law_choice(state)).chain(crossover_choices(state));
    let content = Column::new()
        .push(settings_heading("Processing"))
        .push(radio_rows(processing))
        .push(Space::new().height(SECTION_GAP))
        .push(scope_section(&state.preferences().scope))
        .push(Space::new().height(SECTION_GAP))
        .push(interface_section(editor_choices(state)))
        .push(Space::new().height(SECTION_GAP))
        .push(user_guide_row(Message::UserGuide, state.guide_error.as_deref()))
        .push(Space::new().height(FOOTER_GAP))
        .push(build_info_row(
            crate::PLUGIN_NAME,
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

/// Builds the settings of the stereo scope, apart from its displays, which the scope itself chooses.
fn scope_section(preferences: &ScopePreferences) -> Element<'static, Message> {
    let choices = ScopeChoices::new(preferences, 0);
    let toggles = ScopeToggles::new(preferences);
    Column::new()
        .push(settings_heading("Stereo scope"))
        .push(settings_check(toggles.shown))
        .push(radio_rows([
            choices.layout,
            choices.rendering,
            choices.colors,
            choices.trace,
        ]))
        .push(drop_down_row(choices.placement))
        .push(persistence_slider(
            choices.persistence.hint,
            preferences.persistence_seconds as f32,
            persistence_message,
        ))
        .push(drop_down_row(choices.gain))
        .push(drop_down_row(choices.history_span))
        .push(settings_check(toggles.paused))
        .push(settings_check(toggles.frame_rate))
        .into()
}
