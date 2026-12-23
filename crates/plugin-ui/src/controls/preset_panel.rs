//! Toolbar of the A/B comparison and presets, and the callout of the preset library.

use iced::widget::{Column, Row, Space, container, scrollable, text};
use iced::{Alignment, Element, Length};
use iced_baseview as iced;

use super::{control, settings_heading};
use crate::sound_editor::{ControlMessage, PresetAction, PresetEditor};
use crate::theme::{self, ColorRole};

/// Height of the processing toolbar.
pub const TOOLBAR_HEIGHT: f32 = 32.0;
/// Widest preset name field of the processing toolbar.
pub const PRESET_FIELD_MAX_WIDTH: f32 = 320.0;

/// Routes comparison commands independently from audition controls and display preferences.
#[must_use]
pub fn processing_toolbar<'a>(active: usize, preset_name: String) -> Element<'a, ControlMessage> {
    container(
        Row::new()
            .push(control(
                "A",
                32.0,
                Some(ControlMessage::Compare(0)),
                active == 0,
                ColorRole::Accent,
            ))
            .push(control(
                "B",
                32.0,
                Some(ControlMessage::Compare(1)),
                active == 1,
                ColorRole::Accent,
            ))
            .push(Space::new().width(4.0))
            .push(control(
                if active == 0 { "A → B" } else { "B → A" },
                72.0,
                Some(ControlMessage::CopyComparison),
                false,
                ColorRole::Accent,
            ))
            .push(Space::new().width(12.0))
            .push(
                container(
                    text(preset_name)
                        .size(theme::LABEL_SIZE)
                        .line_height(theme::LINE_HEIGHT)
                        .wrapping(iced::advanced::text::Wrapping::None)
                        .style(theme::colored(ColorRole::Muted)),
                )
                .padding([0.0, 8.0])
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .max_width(PRESET_FIELD_MAX_WIDTH)
                .height(24.0)
                .clip(true)
                .style(theme::value),
            )
            .push(Space::new().width(8.0))
            .push(control(
                "Presets",
                72.0,
                Some(ControlMessage::Presets),
                false,
                ColorRole::Accent,
            ))
            .height(24.0)
            .align_y(Alignment::Center),
    )
    .padding([4.0, 0.0])
    .height(TOOLBAR_HEIGHT)
    .into()
}

/// Exposes the independent preset library, explicit destructive confirmation, and portable file paths.
#[must_use]
pub fn preset_panel(presets: &PresetEditor) -> Element<'_, ControlMessage> {
    let available = !presets.busy();
    let mut content = Column::new()
        .spacing(8.0)
        .push(settings_heading("User presets"))
        .push(preset_field("Preset name", &presets.name, ControlMessage::PresetName))
        .push(text("Portable JSON file path for import/export").size(theme::LABEL_SIZE))
        .push(preset_field(
            "Absolute file path",
            &presets.path,
            ControlMessage::PresetPath,
        ));
    for actions in [
        [
            (PresetAction::Save, "Save"),
            (PresetAction::SaveAs, "Save As"),
            (PresetAction::Rename, "Rename"),
        ],
        [
            (PresetAction::Delete, "Delete"),
            (PresetAction::Import, "Import"),
            (PresetAction::Export, "Export"),
        ],
    ] {
        let mut row = Row::new().spacing(8.0);
        for (action, label) in actions {
            row = row.push(control(
                label,
                122.0,
                available.then_some(ControlMessage::PresetAction(action)),
                false,
                ColorRole::Accent,
            ));
        }
        content = content.push(row);
    }
    content = content.push(
        Row::new()
            .spacing(8.0)
            .push(control(
                "Reconnect",
                122.0,
                available.then_some(ControlMessage::PresetAction(PresetAction::Reconnect)),
                false,
                ColorRole::Accent,
            ))
            .push(control(
                "Refresh",
                122.0,
                available.then_some(ControlMessage::PresetAction(PresetAction::Refresh)),
                false,
                ColorRole::Accent,
            )),
    );
    if presets.confirmation.is_some() {
        content = content
            .push(text("Confirm changing or deleting the selected library revision?").size(theme::LABEL_SIZE))
            .push(control(
                "Confirm",
                122.0,
                Some(ControlMessage::ConfirmPreset),
                false,
                ColorRole::Alert,
            ));
    }
    if let Some(error) = &presets.error {
        content = content.push(
            text(error)
                .size(theme::LABEL_SIZE)
                .style(theme::colored(ColorRole::Alert)),
        );
    }
    if presets.busy() {
        content = content.push(text("Working…").size(theme::LABEL_SIZE));
    }
    for (index, preset) in presets.entries.iter().enumerate() {
        content = content.push(control(
            &preset.name,
            398.0,
            available.then_some(ControlMessage::PresetLoad(index)),
            false,
            ColorRole::Accent,
        ));
    }
    content = content.push(control(
        "Close",
        122.0,
        Some(ControlMessage::CancelPreset),
        false,
        ColorRole::Accent,
    ));
    container(scrollable(content))
        .padding(12.0)
        .width(430.0)
        .height(Length::Fill)
        .style(theme::callout)
        .into()
}

/// Builds a name or path field that looks like the numeric entries.
fn preset_field<'a>(
    placeholder: &str,
    value: &str,
    message: fn(String) -> ControlMessage,
) -> Element<'a, ControlMessage> {
    iced::widget::text_input(placeholder, value)
        .on_input(message)
        .size(theme::LABEL_SIZE)
        .style(|theme, status| theme::numeric_input(theme, status, false))
        .into()
}
