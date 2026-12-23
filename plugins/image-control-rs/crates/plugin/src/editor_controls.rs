//! Retained parameter widgets, settings callout, and value presentation for the Iced editor.

use std::sync::Arc;
use std::time::Duration;

use iced::widget::{Column, Space, container, pick_list, scrollable, text};
use iced::{Element, Length};
use iced_baseview as iced;
use image_control_dsp::{
    AnalysisStatus, ColourMode, DEFAULT_HISTORY_SECONDS, DisplayPreferences, HISTORY_SPAN_CHOICES, HistoryTraces,
    SharedState,
};

use plugin_shared_ui::controls::{
    FocusSafeSlider, control, labeled_choice, parameter_slider, radio_choice, setting_slider, settings_check,
    settings_heading,
};
use plugin_shared_ui::meters::{CorrelationMeter, CorrelationPublication, CorrelationSource};
use plugin_shared_ui::sound_editor::ControlMessage;

use plugin_shared_framework::EditorScale;
use plugin_shared_ui::theme::ColorRole;
use plugin_shared_ui::theme_preference::EditorTheme;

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

/// Matches the C++ callout's preference order. Unsupported renderer settings retain disabled native controls.
pub(super) fn settings(state: &EditorState) -> Element<'static, Message> {
    let display = state.shared.display_preferences();
    let preferences = Column::new()
        .push(appearance_settings(display))
        .push(Space::new().height(12.0))
        .push(stereo_position_settings(display))
        .push(Space::new().height(12.0))
        .push(settings_heading("Correlation"))
        .push(settings_check(
            "Show band correlation",
            state.correlation_shown,
            Some(Message::Correlation),
        ))
        .push(settings_check(
            "Smooth correlation numbers",
            display.smooth_correlation,
            Some(Message::SmoothCorrelation),
        ))
        .push(settings_check(
            "Show correlation and width history",
            state.history_shown,
            Some(Message::History),
        ))
        .push(history_span_choice(display.history_seconds))
        .push(history_traces_choice(display.history_traces))
        .push(settings_check(
            "Show full band controls",
            state.full_band_open,
            Some(Message::FullBandPanel),
        ))
        .push(Space::new().height(12.0))
        .push(settings_heading("Display behavior"))
        .push(
            text("Persistence")
                .size(theme::LABEL_SIZE)
                .line_height(theme::LINE_HEIGHT)
                .height(18.0),
        )
        .push(setting_slider(
            display.persistence_seconds,
            0.05..=3.0,
            0.01,
            Message::Persistence,
            format!("{:.2} s", display.persistence_seconds),
        ))
        .push(settings_check(
            "Maximize spectrogram",
            state.maximize_spectrogram,
            Some(Message::MaximizeSpectrogram),
        ))
        .push(settings_check(
            "Hide spectrogram",
            state.spectrogram_hidden,
            Some(Message::HideSpectrogram),
        ))
        .push(settings_check(
            "Stop spectrogram analysis",
            state.analysis_stopped,
            Some(Message::StopAnalysis),
        ))
        .push(settings_check(
            "Show frame rate",
            display.show_fps,
            Some(Message::ShowFps),
        ))
        .push(Space::new().height(12.0))
        .push(interface_settings(state))
        .push(Space::new().height(8.0))
        .push(control(
            "Reset display appearance",
            366.0,
            Some(Message::ResetAppearance),
            false,
            ColorRole::Accent,
        ))
        .push(Space::new().height(8.0))
        .push(control(
            "Keyboard shortcuts",
            366.0,
            Some(Message::Shortcuts),
            false,
            ColorRole::Accent,
        ))
        .push(Space::new().height(8.0))
        .push(
            text(build_info_text())
                .size(theme::LABEL_SIZE)
                .line_height(theme::LINE_HEIGHT)
                .style(theme::colored(ColorRole::TextSecondary))
                .height(16.0),
        );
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

/// Joins the version, build date, and commit into one compact settings footer line,
/// such as "v1.0.0 · 2026-12-19 · 1a2b3c4d".
/// The build script records the UTC time as "YYYY-MM-DD_HH:MM:SS", and the footer shows only its date.
pub(super) fn build_info_text() -> String {
    let build_time = env!("BUILD_TIME");
    let build_date = build_time.split_once('_').map_or(build_time, |(date, _)| date);
    format!("v{} · {build_date} · {}", env!("CARGO_PKG_VERSION"), env!("GIT_COMMIT"))
}

/// Groups appearance choices without changing their order or retained widget geometry.
fn appearance_settings(display: DisplayPreferences) -> Element<'static, Message> {
    Column::new()
        .push(settings_heading("Appearance"))
        .push(radio_choice(
            "Colour",
            &[
                ("Frequency", ColourMode::Frequency),
                ("Phase coherence", ColourMode::Phase),
            ],
            display.color_mode,
            Message::Colour,
        ))
        .push(radio_choice(
            "Frequency scale",
            &[("Logarithmic", false), ("Mel", true)],
            display.mel_scale,
            Message::MelScale,
        ))
        .push(radio_choice(
            "Rendering",
            &[("Particles", false), ("Solid layers", true)],
            display.solid_rendering,
            Message::SolidRendering,
        ))
        .push(
            text("Contrast")
                .size(theme::LABEL_SIZE)
                .line_height(theme::LINE_HEIGHT)
                .height(18.0),
        )
        .push(setting_slider(
            display.contrast,
            0.0..=1.0,
            0.01,
            Message::Contrast,
            format!("{:.0}%", display.contrast * 100.0),
        ))
        .into()
}

/// Groups the settings of the editor itself, which every plugin offers.
fn interface_settings(state: &EditorState) -> Element<'static, Message> {
    Column::new()
        .push(settings_heading("Interface"))
        .push(radio_choice(
            "Theme",
            &EditorTheme::ALL.map(|theme| (theme.label(), theme)),
            state.theme.current(),
            Message::Theme,
        ))
        .push(radio_choice(
            "Editor scale",
            &EditorScale::ALL.map(|scale| (scale_label(scale), scale)),
            state.geometry.scale(),
            Message::Scale,
        ))
        .into()
}

/// Returns the option text of an editor scale.
const fn scale_label(scale: EditorScale) -> &'static str {
    match scale {
        EditorScale::Percent100 => "100%",
        EditorScale::Percent125 => "125%",
        EditorScale::Percent150 => "150%",
        EditorScale::Percent200 => "200%",
    }
}

/// Keeps the two dependent stereo position controls together within the settings callout.
fn stereo_position_settings(display: DisplayPreferences) -> Element<'static, Message> {
    Column::new()
        .push(settings_heading("Stereo position"))
        .push(
            text("Midpoint (50%)")
                .size(theme::LABEL_SIZE)
                .line_height(theme::LINE_HEIGHT)
                .height(18.0),
        )
        .push(setting_slider(
            display.pan_midpoint_db,
            3.0..=24.0,
            1.0,
            Message::PanMidpoint,
            format!("{:.0} dB", display.pan_midpoint_db),
        ))
        .push(
            text("Edge (99%)")
                .size(theme::LABEL_SIZE)
                .line_height(theme::LINE_HEIGHT)
                .height(18.0),
        )
        .push(setting_slider(
            display.pan_edge_db,
            12.0..=60.0,
            1.0,
            Message::PanEdge,
            format!("{:.0} dB", display.pan_edge_db),
        ))
        .into()
}

/// Chooses how many seconds the history lanes show, from the fixed span choices.
fn history_span_choice(seconds: f32) -> Element<'static, Message> {
    let labels = HISTORY_SPAN_CHOICES.map(history_span_label);
    let selected = HISTORY_SPAN_CHOICES
        .iter()
        .position(|choice| choice.to_bits() == seconds.to_bits())
        .and_then(|index| labels.get(index).cloned());
    labeled_choice(
        "History span",
        pick_list(labels, selected, |label: String| {
            Message::HistorySeconds(
                HISTORY_SPAN_CHOICES
                    .into_iter()
                    .find(|choice| history_span_label(*choice) == label)
                    .unwrap_or(DEFAULT_HISTORY_SECONDS),
            )
        })
        .text_size(theme::LABEL_SIZE)
        .padding([3.0, 8.0])
        .width(Length::Fill)
        .style(theme::choice)
        .menu_style(theme::choice_menu)
        .into(),
    )
}

/// Formats one history span choice, such as "10 s".
fn history_span_label(seconds: f32) -> String {
    format!("{seconds:.0} s")
}

/// Chooses which readings the history lanes plot.
fn history_traces_choice(traces: HistoryTraces) -> Element<'static, Message> {
    radio_choice(
        "History shows",
        &HistoryTraces::ALL.map(|traces| (traces.label(), traces)),
        traces,
        Message::HistoryTraces,
    )
}
