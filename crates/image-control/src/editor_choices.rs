//! Settings of the editor, described once for the Settings callout and the context menus.

use image_control_dsp::{
    AnalysisTap, ColourMode, DisplayPreferences, HISTORY_SPAN_CHOICES, HistoryTraces, PROFILE_RANGE_CHOICES, PhaseMode,
};
use plugin_shared_ui::explanations;
use plugin_shared_ui::interface::{InterfaceChoices, InterfaceValues, interface_choices};
use plugin_shared_ui::setting::{SettingChoice, SettingToggle, hundredths_choice, parameter_choice};

use super::{EditorState, Message};
use crate::params::{PHASE_PARAMETER, SLOPE_PARAMETER, parameter_spec};

/// Choices of the spectrogram and the history lanes.
pub(super) struct DisplayChoices {
    /// Colours of the spectrogram.
    pub colour: SettingChoice<Message>,
    /// Frequency axis of the spectrogram.
    pub frequency_scale: SettingChoice<Message>,
    /// Particles or solid layers.
    pub rendering: SettingChoice<Message>,
    /// Seconds that the history lanes show.
    pub history_span: SettingChoice<Message>,
    /// Readings that the history lanes plot.
    pub history_traces: SettingChoice<Message>,
    /// Level range of the position profile.
    pub profile_range: SettingChoice<Message>,
}

/// Switches of the displays and the layout.
pub(super) struct DisplayToggles {
    /// Correlation meters of the bands.
    pub band_correlation: SettingToggle<Message>,
    /// Smoothed instead of live correlation numbers.
    pub smooth_correlation: SettingToggle<Message>,
    /// History lanes of the bands.
    pub history: SettingToggle<Message>,
    /// Full-band panel.
    pub full_band_panel: SettingToggle<Message>,
    /// History lane of the full-band panel.
    pub full_band_history: SettingToggle<Message>,
    /// Plot that reaches the edges of its panel.
    pub maximize_spectrogram: SettingToggle<Message>,
    /// Shows the position profile beside the plot.
    pub position_profile: SettingToggle<Message>,
    /// Hidden spectrogram.
    pub hide_spectrogram: SettingToggle<Message>,
    /// Stopped analysis and drawing of the spectrogram.
    pub stop_analysis: SettingToggle<Message>,
    /// Refresh rate of the spectrogram.
    pub frame_rate: SettingToggle<Message>,
}

/// Describes the Phase and Slope of the crossovers, where the slope has an effect only in minimum-phase mode.
pub(super) fn crossover_choices(state: &EditorState) -> [SettingChoice<Message>; 2] {
    let choice = |caption, id| {
        let spec = parameter_spec(id).expect("crossover choice");
        parameter_choice(caption, spec, state.sound.normalized(id)).map(Message::Control)
    };
    [
        choice("Phase", PHASE_PARAMETER)
            .title("Crossover Phase")
            .hint(explanations::CROSSOVER_PHASE),
        choice("Slope", SLOPE_PARAMETER)
            .title("Crossover Slope")
            .hint(explanations::CROSSOVER_SLOPE)
            .active(state.parameters.phase_mode() == PhaseMode::Minimum),
    ]
}

/// Describes the choices of the displays.
pub(super) fn display_choices(display: DisplayPreferences) -> DisplayChoices {
    DisplayChoices {
        colour: SettingChoice::new(
            "Colour",
            [
                ("Frequency", ColourMode::Frequency),
                ("Phase coherence", ColourMode::Phase),
            ],
            &display.color_mode,
            Message::Colour,
        )
        .hint(
            "Frequency: red is bass, green the middle, and blue to violet the highs. \
             Phase coherence: blue is in phase, purple is unrelated channels, \
             and red is out of phase and cancels in mono. Narrow a red band, or check it in mono.",
        ),
        frequency_scale: SettingChoice::new(
            "Frequency scale",
            [("Logarithmic", false), ("Mel", true)],
            &display.mel_scale,
            Message::MelScale,
        )
        .hint("Logarithmic gives equal room to octaves. Mel devotes relatively less room to bass."),
        rendering: SettingChoice::new(
            "Rendering",
            [("Particles", false), ("Solid layers", true)],
            &display.solid_rendering,
            Message::SolidRendering,
        )
        .hint("Choose individual particles or stacked translucent solid layers with outlines."),
        history_span: SettingChoice::new(
            "History span",
            HISTORY_SPAN_CHOICES.map(|seconds| (format!("{seconds:.0} s"), seconds)),
            &display.history_seconds,
            Message::HistorySeconds,
        )
        .hint("How many seconds of correlation and width the history graphs show."),
        history_traces: SettingChoice::new(
            "History shows",
            HistoryTraces::ALL.map(|traces| (traces.label(), traces)),
            &display.history_traces,
            Message::HistoryTraces,
        )
        .hint("Plot correlation, Side to Mid width, or both in the history graphs."),
        profile_range: SettingChoice::new(
            "Profile range",
            PROFILE_RANGE_CHOICES.map(|decibels| (format!("{decibels:.0} dB"), decibels)),
            &display.profile_range_db,
            Message::ProfileRange,
        )
        .hint("How far below its peak the position profile reaches. A larger range shows quieter positions."),
    }
}

/// Describes a few of the contrasts that Settings offers as a slider.
pub(super) fn contrast_choice(display: DisplayPreferences) -> SettingChoice<Message> {
    hundredths_choice(
        "Contrast",
        [
            ("0%", 0),
            ("20%", 20),
            ("40%", 40),
            ("60%", 60),
            ("80%", 80),
            ("100%", 100),
        ],
        display.contrast,
        Message::Contrast,
    )
}

/// Describes the signal that the spectrogram analyzes.
pub(super) fn analysis_choice(tap: AnalysisTap) -> SettingChoice<Message> {
    SettingChoice::new(
        "Analyze",
        [("Input", AnalysisTap::Pre), ("Output", AnalysisTap::Post)],
        &tap,
        Message::Tap,
    )
}

/// Describes the switches of the displays and the layout.
pub(super) fn display_toggles(state: &EditorState) -> DisplayToggles {
    let display = state.shared.display_preferences();
    DisplayToggles {
        band_correlation: SettingToggle::new(
            "Show band correlation",
            state.correlation_shown,
            Message::Correlation,
            "Show each processed band's correlation, independently of the spectrogram.",
        ),
        smooth_correlation: SettingToggle::new(
            "Smooth correlation numbers",
            display.smooth_correlation,
            Message::SmoothCorrelation,
            "Use shared Persistence for correlation numbers. \
             Off shows live numbers, without changing markers or audio.",
        ),
        history: SettingToggle::new(
            "Show correlation and width history",
            state.history_shown,
            Message::History,
            "Show recent correlation and Side to Mid width of each processed band below the correlation row.",
        ),
        full_band_panel: SettingToggle::new(
            "Show full band controls",
            state.full_band_open,
            Message::FullBandPanel,
            "Open the right-side panel with full-band Mid, Side, and Width, their peak meters, \
             and full-band correlation.",
        ),
        full_band_history: SettingToggle::new(
            "Show full band history",
            state.full_band_history_shown,
            Message::FullBandHistory,
            "Show recent correlation and width of the whole output in the full band panel. \
             Off gives its height to the peak meters.",
        ),
        maximize_spectrogram: SettingToggle::new(
            "Maximize spectrogram",
            state.maximize_spectrogram,
            Message::MaximizeSpectrogram,
            "Expand the plot near the panel edges and place frequency and stereo-position labels inside it. \
             Turn off to restore the outside-axis layout. Window size and sound stay unchanged.",
        ),
        position_profile: SettingToggle::new(
            "Show position profile",
            state.position_profile_shown,
            Message::PositionProfile,
            "Show how much sound each position from left to right has, \
             in a strip at the left edge of the spectrogram. \
             Its levels are in dB below the loudest position, which reaches the furthest. \
             Persistence sets how long it averages.",
        ),
        hide_spectrogram: SettingToggle::new(
            "Hide spectrogram",
            state.spectrogram_hidden,
            Message::HideSpectrogram,
            "Hide the spectrogram and shrink its section. Sound settings remain unchanged.",
        ),
        stop_analysis: SettingToggle::new(
            "Stop spectrogram analysis",
            state.analysis_stopped,
            Message::StopAnalysis,
            "Stop spectrogram analysis and drawing to save CPU and GPU work. Audio processing continues. \
             Use the main audio Bypass control to bypass the effect.",
        ),
        frame_rate: SettingToggle::new(
            "Show frame rate",
            display.show_fps,
            Message::ShowFps,
            "Show the spectrogram refresh rate. This diagnostic does not measure audio performance.",
        ),
    }
}

/// Describes the settings that every plugin's editor has.
pub(super) fn editor_choices(state: &EditorState) -> InterfaceChoices<Message> {
    interface_choices(
        InterfaceValues {
            theme: state.theme.current(),
            scale: state.geometry.scale(),
            meter_range: state.peaks.borrow().range(),
        },
        Message::Interface,
    )
}
