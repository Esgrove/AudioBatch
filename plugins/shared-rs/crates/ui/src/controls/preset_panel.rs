//! Toolbar of the A/B comparison and presets, and the callout of the preset library.

use iced::widget::{Column, Row, Space, container, scrollable, text};
use iced::{Alignment, Element, Length};
use iced_baseview as iced;

use super::{control, settings_heading};
use crate::sound_editor::{ControlMessage, PresetAction, PresetEditor};
use crate::theme;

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
                theme::BLUE,
            ))
            .push(control(
                "B",
                32.0,
                Some(ControlMessage::Compare(1)),
                active == 1,
                theme::BLUE,
            ))
            .push(Space::new().width(4.0))
            .push(control(
                if active == 0 { "A → B" } else { "B → A" },
                72.0,
                Some(ControlMessage::CopyComparison),
                false,
                theme::BLUE,
            ))
            .push(Space::new().width(12.0))
            .push(
                container(
                    text(preset_name)
                        .size(theme::LABEL_SIZE)
                        .line_height(theme::LINE_HEIGHT)
                        .wrapping(iced::advanced::text::Wrapping::None)
                        .color(theme::GREY_MIDDLE),
                )
                .padding([3.0, 8.0])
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
                theme::BLUE,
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
        .push(
            iced::widget::text_input("Preset name", &presets.name)
                .on_input(ControlMessage::PresetName)
                .size(theme::LABEL_SIZE),
        )
        .push(text("Portable JSON file path for import/export").size(theme::LABEL_SIZE))
        .push(
            iced::widget::text_input("Absolute file path", &presets.path)
                .on_input(ControlMessage::PresetPath)
                .size(theme::LABEL_SIZE),
        );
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
                theme::BLUE,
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
                theme::BLUE,
            ))
            .push(control(
                "Refresh",
                122.0,
                available.then_some(ControlMessage::PresetAction(PresetAction::Refresh)),
                false,
                theme::BLUE,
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
                theme::ORANGE,
            ));
    }
    if let Some(error) = &presets.error {
        content = content.push(text(error).size(theme::LABEL_SIZE).color(theme::ORANGE));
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
            theme::BLUE,
        ));
    }
    content = content.push(control(
        "Close",
        122.0,
        Some(ControlMessage::CancelPreset),
        false,
        theme::BLUE,
    ));
    container(scrollable(content))
        .padding(12.0)
        .width(430.0)
        .height(Length::Fill)
        .style(theme::callout)
        .into()
}
