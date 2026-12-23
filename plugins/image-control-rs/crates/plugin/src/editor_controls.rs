//! Retained parameter widgets, settings callout, and value presentation for the Iced editor.

use std::sync::Arc;
use std::time::Duration;

use iced::widget::{Column, Space, container, scrollable, text, tooltip};
use iced::{Element, Length};
use iced_baseview as iced;
use image_control_dsp::{AnalysisStatus, DisplayPreferences, SharedState};
use plugin_shared_ui::controls::{
    FocusSafeSlider, SETTINGS_CONTENT_WIDTH, SettingSlider, build_info_row, control, drop_down_row, hint,
    parameter_slider, radio_rows, setting_slider, settings_check, settings_heading,
};
use plugin_shared_ui::interface::interface_section;
use plugin_shared_ui::meters::{CorrelationMeter, CorrelationPublication, CorrelationSource};
use plugin_shared_ui::sound_editor::ControlMessage;
use plugin_shared_ui::theme::ColorRole;

use super::choices::{crossover_choices, display_choices, display_toggles, editor_choices};
use super::{EditorState, Message, layout, theme};
use crate::params::{
    FULL_BAND_MID_PARAMETER, FULL_BAND_SIDE_PARAMETER, FULL_BAND_WIDTH_PARAMETER, GAIN_PARAMETER, band_parameter_id,
    parameter_spec,
};
use crate::stereo_history::FULL_BAND_METER;

/// Explains a correlation meter, in the band strips and the full-band panel alike.
pub(super) const CORRELATION_HINT: &str = "Processed band correlation: -1 is anti-phase, 0 is uncorrelated, \
    +1 is in-phase. The coloured line is live, the yellow highlight shows the trend, and the soft trail fades \
    with age. Numbers show the trend by default. Turn off Smooth correlation numbers in Settings for live numbers. \
    Persistence controls trend smoothing and range duration. Silence is unavailable";

/// Explains a correlation and width history lane, in the band row and the full-band panel alike.
pub(super) const HISTORY_HINT: &str = "Recent correlation in yellow, from -1 at the bottom to +1 at the top, \
    and measured Side to Mid width in blue, from mono at the bottom to 2 at the top. \
    The newest reading is on the right, wider readings are marked on the top edge, and silence leaves gaps. \
    Choose the span and the readings in Settings";

/// Reads one band's correlation, or the full band's at [`FULL_BAND_METER`], from the audio thread's publications.
#[derive(Clone)]
pub(super) struct BandCorrelation {
    /// Publications and display preferences of the processor.
    pub shared: Arc<SharedState>,
    /// Index of the meter.
    pub band: usize,
}

impl PartialEq for BandCorrelation {
    /// Compares the processor by identity, because its readings change all the time.
    fn eq(&self, other: &Self) -> bool {
        self.band == other.band && Arc::ptr_eq(&self.shared, &other.shared)
    }
}

impl CorrelationSource for BandCorrelation {
    fn publication(&self) -> CorrelationPublication {
        let snapshot = self.shared.correlation_snapshot();
        let correlation = if self.band == FULL_BAND_METER {
            snapshot.full_band.correlation
        } else {
            snapshot.readings.get(self.band).copied().unwrap_or(f32::NAN)
        };
        CorrelationPublication {
            correlation,
            generation: snapshot.generation,
            revision: snapshot.revision,
        }
    }

    fn expiry(&self) -> Duration {
        Duration::from_secs_f32(self.shared.correlation_expiry_seconds())
    }

    fn persistence_seconds(&self) -> f32 {
        self.shared.display_preferences().persistence_seconds
    }

    fn shows_smoothed_number(&self) -> bool {
        self.shared.display_preferences().smooth_correlation
    }
}

/// Explains analysis-only limitations while all ordinary processing controls remain available.
pub(super) const fn analysis_status_text(status: AnalysisStatus) -> Option<&'static str> {
    match status {
        AnalysisStatus::Waiting => Some("Waiting for audio"),
        AnalysisStatus::UnsupportedRate => Some("Spatial analysis unavailable at this sample rate"),
        AnalysisStatus::Failed => Some("Spatial analysis failed"),
        AnalysisStatus::Disabled => Some("Spatial analysis disabled"),
        AnalysisStatus::Running => None,
    }
}

/// Retains native-frame presentation locally without rebuilding ordinary controls or publishing editor messages.
pub(super) fn correlation_meter(shared: Arc<SharedState>, band: usize) -> Element<'static, Message> {
    CorrelationMeter::new(BandCorrelation { shared, band }).into()
}

/// Builds the slider of one registered parameter for production views and hardware-free event tests.
pub(super) fn parameter_input(id: u32, value: f64) -> FocusSafeSlider<'static, f64, ControlMessage> {
    let spec = parameter_spec(id).expect("visible control has registry metadata");
    parameter_slider(spec, value, layout::SLIDER_HEIGHT)
}

/// Returns the C++ tooltip of a parameter slider: the output, a band field, or a full-band control.
pub(super) fn parameter_hint(id: u32) -> Option<&'static str> {
    const BAND_HINTS: [&str; 5] = [
        "Level of the band's mid, what both channels share. Double-click to reset",
        "Level of the band's side, what differs between the channels. Off makes the band mono. Double-click to reset",
        "Independent side multiplier after Mid and Side trims: 0 is mono, 1 is unchanged, and 2 doubles Side. \
         Double-click to reset",
        "Mix phase-rotated removed Side detail into Mid. Only works with Width below 1. \
         Side off disables the recovery source. Mid off can still retain recovered Side. Double-click to turn off",
        "Moves the band toward the left or right channel after its width. Double-click to centre",
    ];
    match id {
        GAIN_PARAMETER => Some("Level of the output after the bands are joined. Double-click to reset"),
        FULL_BAND_MID_PARAMETER => {
            Some("Level of the whole output's mid, after the bands are joined. Double-click to reset")
        }
        FULL_BAND_SIDE_PARAMETER => Some(
            "Level of the whole output's side, after the bands are joined. Off makes the output mono. \
             Double-click to reset",
        ),
        FULL_BAND_WIDTH_PARAMETER => Some(
            "Side multiplier of the whole output after the bands are joined, band pans included: \
             0 is mono, 1 is unchanged, and 2 doubles Side. Double-click to reset",
        ),
        _ => (0..4)
            .flat_map(|band| (0..BAND_HINTS.len()).map(move |field| (band, field)))
            .find(|&(band, field)| band_parameter_id(band, field) == Some(id))
            .and_then(|(_, field)| BAND_HINTS.get(field).copied()),
    }
}

/// Builds the Settings callout with its sections in the order of the C++ one.
pub(super) fn settings(state: &EditorState) -> Element<'static, Message> {
    let display = state.shared.display_preferences();
    let choices = display_choices(display);
    let toggles = display_toggles(state);
    let action = |label, message| control(label, SETTINGS_CONTENT_WIDTH, Some(message), false, ColorRole::Accent);
    let preferences = Column::new()
        .push(settings_heading("Processing"))
        .push(radio_rows(crossover_choices(state)))
        .push(section_gap())
        .push(settings_heading("Appearance"))
        .push(radio_rows([choices.colour, choices.frequency_scale, choices.rendering]))
        .push(setting_slider(SettingSlider {
            caption: "Contrast",
            hint: "Make stronger sound stand out against quieter sound, especially in the highs. Display only.",
            value: display.contrast,
            range: 0.0..=1.0,
            step: 0.01,
            text: format!("{:.0}%", display.contrast * 100.0),
            message: Message::Contrast,
        }))
        .push(section_gap())
        .push(stereo_position_settings(display))
        .push(section_gap())
        .push(settings_heading("Correlation"))
        .push(settings_check(toggles.band_correlation))
        .push(settings_check(toggles.smooth_correlation))
        .push(settings_check(toggles.history))
        .push(drop_down_row(choices.history_span))
        .push(radio_rows([choices.history_traces]))
        .push(settings_check(toggles.full_band_panel))
        .push(settings_check(toggles.full_band_history))
        .push(section_gap())
        .push(settings_heading("Display behavior"))
        .push(setting_slider(SettingSlider {
            caption: "Persistence",
            hint: "Particle fade time, correlation trend smoothing, and recent correlation range duration, in seconds.",
            value: display.persistence_seconds,
            range: 0.05..=3.0,
            step: 0.01,
            text: format!("{:.2} s", display.persistence_seconds),
            message: Message::Persistence,
        }))
        .push(settings_check(toggles.maximize_spectrogram))
        .push(settings_check(toggles.position_profile))
        .push(settings_check(toggles.hide_spectrogram))
        .push(settings_check(toggles.stop_analysis))
        .push(settings_check(toggles.frame_rate))
        .push(section_gap())
        .push(interface_section(editor_choices(state)))
        .push(footer_gap())
        .push(hint(
            action("Reset display appearance", Message::ResetAppearance),
            "Reset colours, frequency scale, rendering, contrast, display position, Persistence, \
             frame-rate readout, smooth correlation numbers, and history span and readings. \
             Keep sound, Link, presets, visibility, layout, and stopped analysis.",
            tooltip::Position::Top,
        ))
        .push(footer_gap())
        .push(hint(
            action("Keyboard shortcuts", Message::Shortcuts),
            "Open the keyboard and pointer shortcuts submenu. F1.",
            tooltip::Position::Top,
        ))
        .push(footer_gap())
        .push(build_info_row(
            env!("CARGO_PKG_VERSION"),
            env!("BUILD_TIME"),
            env!("GIT_COMMIT"),
        ));
    container(scrollable(container(preferences).padding(iced::Padding {
        top: 4.0,
        right: 12.0,
        bottom: 12.0,
        left: 12.0,
    })))
    .height(Length::Fill)
    .width(390.0)
    .style(theme::callout)
    .into()
}

/// Keeps shortcut help inside the same modal focus barrier as ordinary display settings.
pub(super) fn shortcuts() -> Element<'static, Message> {
    let modifier = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
    let descriptions = [
        format!("{modifier}+Z: Undo     {modifier}+Shift+Z / {modifier}+Y: Redo"),
        format!("{modifier}+B: Bypass     {modifier}+D: Delta"),
        format!("{modifier}+, : Display settings     F1: Shortcuts"),
        "S: Solo the band under the pointer".into(),
        "Tab / Shift+Tab: Next / previous control".into(),
        "Arrows: Adjust focused control     Shift: Fine adjustment".into(),
        "Enter: Commit exact value     Escape: Cancel / back".into(),
        "Double-click: Reset slider or crossover".into(),
        "Right-click / Shift+F10: Context menu".into(),
        "Drag plot: Move crossover or whole band".into(),
        format!("{modifier}+vertical drag / scroll: Band Mid"),
        "Alt/Option+vertical drag or scroll: Band Side".into(),
        "Focused divider Up/Down: 8 px     Shift: 1 px".into(),
    ];
    let mut content = Column::new()
        .spacing(12.0)
        .push(settings_heading("Keyboard and pointer shortcuts"));
    for description in descriptions {
        content = content.push(text(description).size(theme::LABEL_SIZE));
    }
    container(scrollable(content.push(control(
        "Back to Display settings",
        366.0,
        Some(Message::Shortcuts),
        false,
        ColorRole::Accent,
    ))))
    .padding(12.0)
    .width(390.0)
    .height(Length::Fill)
    .style(theme::callout)
    .into()
}

/// Separates two sections of Settings.
fn section_gap() -> Space {
    Space::new().height(12.0)
}

/// Separates the buttons below the sections of Settings.
fn footer_gap() -> Space {
    Space::new().height(8.0)
}

/// Keeps the two dependent stereo position controls together within the settings callout.
fn stereo_position_settings(display: DisplayPreferences) -> Element<'static, Message> {
    Column::new()
        .push(settings_heading("Stereo position"))
        .push(setting_slider(SettingSlider {
            caption: "Midpoint (50%)",
            hint: "Left/right level difference drawn halfway from centre to edge. Display only, not audio Pan.",
            value: display.pan_midpoint_db,
            range: 3.0..=24.0,
            step: 1.0,
            text: format!("{:.0} dB", display.pan_midpoint_db),
            message: Message::PanMidpoint,
        }))
        .push(setting_slider(SettingSlider {
            caption: "Edge (99%)",
            hint: "Left/right level difference drawn 99% of the way to the edge. Display only, not audio Pan.",
            value: display.pan_edge_db,
            range: 12.0..=60.0,
            step: 1.0,
            text: format!("{:.0} dB", display.pan_edge_db),
            message: Message::PanEdge,
        }))
        .into()
}
