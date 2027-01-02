//! The Audio Settings window: the output device and the preview preferences.
//!
//! It is a separate window with groups for audio output,
//! preview preferences, source overload indicators, and the cache.
//! "Audio interface and playback" chooses the output device, its sample rate, and its buffer size.
//! "Preview preferences" holds the plugin chain preview, the playback options,
//! the source visualization, the waveform colours, and the loudness graph range.
//! "Cache" limits the size of the analysis cache that both applications share.
//! "Source overload indicators" keeps both warning types beside their shared vertical-line option.
//! The main view stays the owner of the settings.
//! This view sends every change with the previously displayed settings,
//! so the main view applies only edited fields before syncing back what it actually opened.

use audiobatch_core::CacheLimits;
use audiobatch_core::format::format_kilohertz;
use audiobatch_playback::DeviceCapabilities;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{IndexPath, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, relative,
    rems,
};

use crate::info_panel::{CORNER_RADIUS, OUTLINE_ALPHA};
use crate::menus::{CloseAudioSettings, SETTINGS_KEY_CONTEXT};
use crate::settings::{GuiSettings, PreviewViewMode, ThemePreference, is_valid_loudness_range, parse_loudness_limit};
use crate::theme::{TEXT_FONT, color, palette, tooltip};

/// Title of the window.
pub const SETTINGS_TITLE: &str = "Audio Settings";

/// Initial width of the window.
pub const SETTINGS_WIDTH: f32 = 600.0;

/// Initial height of the window.
pub const SETTINGS_HEIGHT: f32 = 620.0;

/// Padding inside the groups, in rem.
const PADDING: f32 = 0.75;

/// Space between the groups, in rem.
const SECTION_SPACING: f32 = 1.0;

/// Space between the rows of a group, in rem.
const ROW_SPACING: f32 = 0.5;

/// Width of the row captions, in rem.
const CAPTION_WIDTH: f32 = 6.875;

/// Width of a loudness limit field, in rem.
const LIMIT_INPUT_WIDTH: f32 = 2.75;

/// Font size of the window text, in rem.
const FONT_SIZE: f32 = 0.8125;

/// Font size of the group headings, in rem.
const HEADING_FONT_SIZE: f32 = 0.75;

/// Label of the buffer size that leaves the choice to the device.
const DEFAULT_BUFFER_LABEL: &str = "Device default";

/// Shown when the typed loudness range is not valid.
const RANGE_ERROR: &str = "Use whole LUFS (-60 to +6), with minimum < maximum.";

/// Tooltip of the output device choice.
const DEVICE_TOOLTIP: &str = "Choose the audio interface or speakers used for preview playback.";

/// Tooltip of the sample rate choice.
const SAMPLE_RATE_TOOLTIP: &str = "Choose the audio device's playback sample rate. This does not change source files.";

/// Tooltip of the buffer size choice.
const BUFFER_SIZE_TOOLTIP: &str = "Smaller buffers reduce preview latency. Larger buffers can prevent dropouts.";

/// Tooltip of the preview visualization choice.
const PREVIEW_VIEW_TOOLTIP: &str = "Choose the source visualization and its arrangement in the preview.";

/// Tooltip of the theme choice.
const THEME_TOOLTIP: &str = "Choose the colours of the application. System follows the appearance of the computer.";

/// Tooltip of the spectrogram limit choice.
const SPECTROGRAM_LIMIT_TOOLTIP: &str = "Space for the spectrograms of opened files. \
     A full cache drops the oldest ones, which are rebuilt when a file is opened again.";

/// Tooltip of the limit of the whole cache.
const TOTAL_LIMIT_TOOLTIP: &str = "Space for the whole analysis cache, including spectrograms. \
     A full cache drops the files analyzed first, except files with a custom gain.";

/// Tooltip of the Serato waveform colours option.
const SERATO_COLOURS_TOOLTIP: &str =
    "Use Serato spectral waveform colours where available, without changing cues or playback.";

/// Tooltip of the sample-peak overload option.
const SAMPLE_OVERLOADS_TOOLTIP: &str = "Show source sample-peak overload indicators independently of true peaks.";

/// Tooltip of the true-peak overload option.
const TRUE_PEAK_OVERLOADS_TOOLTIP: &str = "Show source true-peak overload indicators independently of sample peaks.";

/// Tooltip of the overload line option.
const OVERLOAD_LINES_TOOLTIP: &str = "Extend enabled overload indicators as vertical lines across the preview.";

/// Proportion of the available control lane occupied by the preview mode selector.
const PREVIEW_SELECTOR_WIDTH_PROPORTION: f32 = 0.7;

/// Tooltip of the plugin chain preview option.
const PLUGIN_PREVIEW_TOOLTIP: &str =
    "Listen through enabled plugins and the file's custom input gain. Does not normalize or write files.";

/// Tooltip of the latency compensation option.
const COMPENSATION_TOOLTIP: &str = "Align processed audio with the file position. \
     High-latency chains need a preparation pause after starts or seeks.";

/// Tooltip of the playback continuation option.
const CONTINUE_TOOLTIP: &str =
    "Start a newly selected file only if the previous preview was playing, and play the next file when one ends.";

/// Tooltip of the first cue point option.
const FIRST_CUE_TOOLTIP: &str = "When loading a file, start at its first cue point only if it is at or before \
     halfway through the file. Otherwise, or if there is no cue point, start at zero.";

/// Tooltip of the loudness graph option.
const LOUDNESS_GRAPH_TOOLTIP: &str = "Overlay source-file short-term loudness (the trailing three seconds). \
     Uses cached analysis, not preview gain or live plugins.";

/// Tooltip of the gain-adjusted metrics option.
const GAIN_ADJUSTED_METRICS_TOOLTIP: &str = "Show predicted peaks and estimated loudness after custom gain. \
     Integrated loudness uses a fitted L2 limiter model with a -0.3 dB ceiling for 0 through +6 dB gain. \
     Other gains and short-term loudness use hard clipping at 0 dBFS. Does not measure the active plugin chain.";

/// Tooltip of the loudness limit fields.
const LOUDNESS_LIMIT_TOOLTIP: &str = "Whole-number LUFS from -60 to +6. Maximum must be at least 1 LU above minimum.";

/// What the settings window shows, collected by the main view from its player and settings.
#[non_exhaustive]
#[derive(Debug, Clone, Default)]
pub struct SettingsSnapshot {
    /// Output devices of the audio host.
    pub devices: Vec<String>,
    /// Device the player has open, if any.
    pub device: Option<String>,
    /// Sample rates and buffer sizes of that device.
    pub capabilities: Option<DeviceCapabilities>,
    /// Sample rate the player outputs at.
    pub sample_rate: Option<u32>,
    /// Buffer size the player opened with, or `None` for the device default.
    pub buffer_size: Option<u32>,
    /// The saved settings.
    pub settings: GuiSettings,
    /// Size limits of the cache, which the shared database stores instead of the settings file.
    pub cache_limits: CacheLimits,
}

/// The content of the Audio Settings window.
pub struct SettingsView {
    /// Keyboard focus of the window content.
    focus_handle: FocusHandle,
    /// Choice of the output device.
    device_select: Entity<SelectState<Vec<SharedString>>>,
    /// Choice of the output sample rate.
    rate_select: Entity<SelectState<Vec<SharedString>>>,
    /// Choice of the output buffer size.
    buffer_select: Entity<SelectState<Vec<SharedString>>>,
    /// Choice of the preview view mode.
    preview_view_select: Entity<SelectState<Vec<SharedString>>>,
    /// Choice of the interface theme.
    theme_select: Entity<SelectState<Vec<SharedString>>>,
    /// Choice of the spectrogram limit.
    spectrogram_limit_select: Entity<SelectState<Vec<SharedString>>>,
    /// Choice of the limit of the whole cache.
    total_limit_select: Entity<SelectState<Vec<SharedString>>>,
    /// Field for the bottom of the loudness graph axis in LUFS.
    minimum_input: Entity<InputState>,
    /// Field for the top of the loudness graph axis in LUFS.
    maximum_input: Entity<InputState>,
    /// Sample rates in the order of the rate choice.
    sample_rates: Vec<u32>,
    /// Buffer sizes in the order of the buffer choice, with `None` for the device default.
    buffer_sizes: Vec<Option<u32>>,
    /// Sample rate used to show the buffer sizes as durations.
    output_rate: Option<u32>,
    /// The settings the window shows, the base of each requested change.
    settings: GuiSettings,
    /// The cache limits the window shows.
    cache_limits: CacheLimits,
    /// Notice shown while the typed loudness range is not valid.
    range_error: Option<SharedString>,
    /// Keeps the subscriptions to the controls, the window size, and the reduce motion setting alive.
    _subscriptions: Vec<Subscription>,
}

/// Events the settings window sends to the main view.
#[derive(Debug, Clone)]
pub enum SettingsEvent {
    /// User-controlled window dimensions, retained by the main view for this session only.
    Resized(Size<Pixels>),
    /// The requested size limits of the shared cache.
    CacheLimitsChanged(CacheLimits),
    /// The requested settings and the snapshot they were edited from, allowing stale fields to be ignored.
    Changed {
        /// Settings the window displayed before this edit.
        previous: Box<GuiSettings>,
        /// Settings containing the user's requested change.
        settings: Box<GuiSettings>,
    },
}

impl SettingsView {
    /// Creates the window content showing a snapshot.
    pub fn new(snapshot: &SettingsSnapshot, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let device_select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let rate_select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let buffer_select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let preview_view_select = cx.new(|cx| {
            SelectState::new(
                PreviewViewMode::ALL
                    .map(|mode| SharedString::from(mode.label()))
                    .to_vec(),
                None,
                window,
                cx,
            )
        });
        let theme_select = cx.new(|cx| {
            SelectState::new(
                ThemePreference::ALL
                    .map(|preference| SharedString::from(preference.label()))
                    .to_vec(),
                None,
                window,
                cx,
            )
        });
        let spectrogram_limit_select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let total_limit_select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let minimum_input = cx.new(|cx| InputState::new(window, cx));
        let maximum_input = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = vec![
            crate::theme::observe_system_reduce_motion(window, cx),
            cx.observe_window_bounds(window, |_, window, cx| {
                cx.emit(SettingsEvent::Resized(window.bounds().size));
            }),
            cx.subscribe_in(&device_select, window, Self::on_device_selected),
            cx.subscribe_in(&rate_select, window, Self::on_rate_selected),
            cx.subscribe_in(&buffer_select, window, Self::on_buffer_selected),
            cx.subscribe_in(&preview_view_select, window, Self::on_preview_view_selected),
            cx.subscribe_in(&theme_select, window, Self::on_theme_selected),
            cx.subscribe_in(&spectrogram_limit_select, window, Self::on_spectrogram_limit_selected),
            cx.subscribe_in(&total_limit_select, window, Self::on_total_limit_selected),
            cx.subscribe_in(&minimum_input, window, Self::on_limit_input),
            cx.subscribe_in(&maximum_input, window, Self::on_limit_input),
        ];
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let mut view = Self {
            focus_handle,
            device_select,
            rate_select,
            buffer_select,
            preview_view_select,
            theme_select,
            spectrogram_limit_select,
            total_limit_select,
            minimum_input,
            maximum_input,
            sample_rates: Vec::new(),
            buffer_sizes: Vec::new(),
            output_rate: None,
            settings: snapshot.settings.clone(),
            cache_limits: snapshot.cache_limits,
            range_error: None,
            _subscriptions: subscriptions,
        };
        view.sync(snapshot, window, cx);
        view
    }

    /// Tests membership through the production selector's value lookup without emitting a device-change event.
    #[cfg(all(test, target_os = "macos"))]
    pub fn test_has_output_device(&self, name: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.device_select.update(cx, |state, cx| {
            let previous = state.selected_value().cloned();
            state.set_selected_value(&SharedString::from(name), window, cx);
            let found = state.selected_value().is_some_and(|value| value.as_ref() == name);
            if let Some(previous) = previous {
                state.set_selected_value(&previous, window, cx);
            } else {
                state.set_selected_index(None, window, cx);
            }
            found
        })
    }

    /// Shows a snapshot: the devices and the choices of the open device, and the saved preferences.
    pub fn sync(&mut self, snapshot: &SettingsSnapshot, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = snapshot.settings.clone();
        self.output_rate = snapshot.sample_rate;

        let device_labels: Vec<SharedString> = snapshot.devices.iter().map(SharedString::from).collect();
        let device_index = snapshot
            .device
            .as_ref()
            .and_then(|device| snapshot.devices.iter().position(|name| name == device));
        set_choices(&self.device_select, device_labels, device_index, window, cx);

        self.sample_rates = snapshot
            .capabilities
            .as_ref()
            .map_or_default(|capabilities| capabilities.sample_rates.clone());
        if let Some(rate) = snapshot.sample_rate
            && !self.sample_rates.contains(&rate)
        {
            self.sample_rates.push(rate);
            self.sample_rates.sort_unstable();
        }
        let rate_labels = self.sample_rates.iter().map(|&rate| rate_label(rate)).collect();
        let rate_index = snapshot
            .sample_rate
            .and_then(|rate| self.sample_rates.iter().position(|&candidate| candidate == rate));
        set_choices(&self.rate_select, rate_labels, rate_index, window, cx);

        self.buffer_sizes = std::iter::once(None)
            .chain(
                snapshot
                    .capabilities
                    .iter()
                    .flat_map(|capabilities| capabilities.buffer_sizes.iter().copied().map(Some)),
            )
            .collect();
        if snapshot.buffer_size.is_some() && !self.buffer_sizes.contains(&snapshot.buffer_size) {
            self.buffer_sizes.push(snapshot.buffer_size);
        }
        let buffer_labels = self
            .buffer_sizes
            .iter()
            .map(|&frames| buffer_label(frames, self.output_rate))
            .collect();
        let buffer_index = self
            .buffer_sizes
            .iter()
            .position(|&frames| frames == snapshot.buffer_size);
        set_choices(&self.buffer_select, buffer_labels, buffer_index, window, cx);

        let mode_index = PreviewViewMode::ALL
            .iter()
            .position(|&mode| mode == self.settings.preview_view_mode);
        self.preview_view_select.update(cx, |state, cx| {
            state.set_selected_index(mode_index.map(IndexPath::new), window, cx);
        });
        let theme_index = ThemePreference::ALL
            .iter()
            .position(|&preference| preference == self.settings.theme);
        self.theme_select.update(cx, |state, cx| {
            state.set_selected_index(theme_index.map(IndexPath::new), window, cx);
        });

        self.cache_limits = snapshot.cache_limits;
        for (select, choices, limit) in [
            (
                &self.spectrogram_limit_select,
                &CacheLimits::SPECTROGRAM_CHOICES[..],
                self.cache_limits.spectrogram_bytes,
            ),
            (
                &self.total_limit_select,
                &CacheLimits::TOTAL_CHOICES[..],
                self.cache_limits.total_bytes,
            ),
        ] {
            let labels = choices.iter().map(|&bytes| limit_label(bytes)).collect();
            let index = choices.iter().position(|&bytes| bytes == limit);
            set_choices(select, labels, index, window, cx);
        }

        set_text(
            &self.minimum_input,
            self.settings.loudness_minimum.to_string(),
            window,
            cx,
        );
        set_text(
            &self.maximum_input,
            self.settings.loudness_maximum.to_string(),
            window,
            cx,
        );
        cx.notify();
    }

    /// Sends the changed settings to the main view.
    fn send(&mut self, settings: GuiSettings, cx: &mut Context<Self>) {
        let previous = std::mem::replace(&mut self.settings, settings.clone());
        cx.emit(SettingsEvent::Changed {
            previous: Box::new(previous),
            settings: Box::new(settings),
        });
        cx.notify();
    }

    /// Switches to another output device with its default sample rate and buffer size.
    fn on_device_selected(
        &mut self,
        _select: &Entity<SelectState<Vec<SharedString>>>,
        event: &SelectEvent<Vec<SharedString>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(name)) = event else {
            return;
        };
        let mut settings = self.settings.clone();
        settings.output_device = Some(name.to_string());
        settings.sample_rate = None;
        settings.buffer_size = None;
        self.send(settings, cx);
    }

    /// Switches the output device to another sample rate.
    fn on_rate_selected(
        &mut self,
        _select: &Entity<SelectState<Vec<SharedString>>>,
        event: &SelectEvent<Vec<SharedString>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(label)) = event else {
            return;
        };
        let Some(&rate) = self.sample_rates.iter().find(|&&rate| rate_label(rate) == *label) else {
            return;
        };
        let mut settings = self.settings.clone();
        settings.sample_rate = Some(rate);
        self.send(settings, cx);
    }

    /// Switches the output device to another buffer size.
    fn on_buffer_selected(
        &mut self,
        _select: &Entity<SelectState<Vec<SharedString>>>,
        event: &SelectEvent<Vec<SharedString>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(label)) = event else {
            return;
        };
        let output_rate = self.output_rate;
        let Some(&frames) = self
            .buffer_sizes
            .iter()
            .find(|&&frames| buffer_label(frames, output_rate) == *label)
        else {
            return;
        };
        let mut settings = self.settings.clone();
        settings.buffer_size = frames;
        self.send(settings, cx);
    }

    /// Requests a source visualization while leaving the other preview preferences unchanged.
    fn on_preview_view_selected(
        &mut self,
        _select: &Entity<SelectState<Vec<SharedString>>>,
        event: &SelectEvent<Vec<SharedString>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(label)) = event else {
            return;
        };
        let Some(mode) = PreviewViewMode::ALL
            .into_iter()
            .find(|mode| mode.label() == label.as_ref())
        else {
            return;
        };
        if mode != self.settings.preview_view_mode {
            let mut settings = self.settings.clone();
            settings.preview_view_mode = mode;
            self.send(settings, cx);
        }
    }

    /// Requests a theme while leaving the other preferences unchanged.
    fn on_theme_selected(
        &mut self,
        _select: &Entity<SelectState<Vec<SharedString>>>,
        event: &SelectEvent<Vec<SharedString>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(label)) = event else {
            return;
        };
        let Some(preference) = ThemePreference::ALL
            .into_iter()
            .find(|preference| preference.label() == label.as_ref())
        else {
            return;
        };
        if preference != self.settings.theme {
            let mut settings = self.settings.clone();
            settings.theme = preference;
            self.send(settings, cx);
        }
    }

    /// Requests another limit of the cached spectrograms.
    fn on_spectrogram_limit_selected(
        &mut self,
        _select: &Entity<SelectState<Vec<SharedString>>>,
        event: &SelectEvent<Vec<SharedString>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(bytes) = selected_limit(event, &CacheLimits::SPECTROGRAM_CHOICES) {
            self.send_cache_limits(CacheLimits::new(bytes, self.cache_limits.total_bytes), cx);
        }
    }

    /// Requests another limit of the whole cache.
    fn on_total_limit_selected(
        &mut self,
        _select: &Entity<SelectState<Vec<SharedString>>>,
        event: &SelectEvent<Vec<SharedString>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(bytes) = selected_limit(event, &CacheLimits::TOTAL_CHOICES) {
            self.send_cache_limits(CacheLimits::new(self.cache_limits.spectrogram_bytes, bytes), cx);
        }
    }

    /// Sends changed cache limits to the main view, which stores and applies them.
    fn send_cache_limits(&mut self, limits: CacheLimits, cx: &mut Context<Self>) {
        if limits != self.cache_limits {
            self.cache_limits = limits;
            cx.emit(SettingsEvent::CacheLimitsChanged(limits));
            cx.notify();
        }
    }

    /// Applies the typed loudness range when Enter is pressed or a field loses focus.
    fn on_limit_input(
        &mut self,
        _input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
            self.commit_loudness_range(window, cx);
        }
    }

    /// Validates the typed loudness range and sends it, or restores the saved range and shows the error.
    fn commit_loudness_range(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let minimum = parse_loudness_limit(&self.minimum_input.read(cx).value());
        let maximum = parse_loudness_limit(&self.maximum_input.read(cx).value());
        match (minimum, maximum) {
            (Some(minimum), Some(maximum)) if is_valid_loudness_range(minimum, maximum) => {
                self.range_error = None;
                if minimum != self.settings.loudness_minimum || maximum != self.settings.loudness_maximum {
                    let mut settings = self.settings.clone();
                    settings.loudness_minimum = minimum;
                    settings.loudness_maximum = maximum;
                    self.send(settings, cx);
                }
            }
            _ => {
                self.range_error = Some(SharedString::from(RANGE_ERROR));
                set_text(
                    &self.minimum_input,
                    self.settings.loudness_minimum.to_string(),
                    window,
                    cx,
                );
                set_text(
                    &self.maximum_input,
                    self.settings.loudness_maximum.to_string(),
                    window,
                    cx,
                );
            }
        }
        cx.notify();
    }

    /// Renders the device group: the output device, the sample rate, and the buffer size.
    fn render_device_group(&self, cx: &App) -> Div {
        group("Audio interface and playback", cx)
            .child(choice_row(
                "Output",
                DEVICE_TOOLTIP,
                Select::new(&self.device_select)
                    .id("output-device")
                    .small()
                    .accessibility_label("Output"),
                cx,
            ))
            .child(choice_row(
                "Sample rate",
                SAMPLE_RATE_TOOLTIP,
                Select::new(&self.rate_select)
                    .id("output-sample-rate")
                    .small()
                    .accessibility_label("Sample rate"),
                cx,
            ))
            .child(choice_row(
                "Buffer size",
                BUFFER_SIZE_TOOLTIP,
                Select::new(&self.buffer_select)
                    .id("output-buffer-size")
                    .small()
                    .accessibility_label("Buffer size"),
                cx,
            ))
    }

    /// Renders the preview group: the playback options, source visualization, and source indicators.
    fn render_preview_group(&self, cx: &Context<Self>) -> Div {
        let settings = &self.settings;
        group("Preview preferences", cx)
            .child(choice_row(
                "Preview view",
                PREVIEW_VIEW_TOOLTIP,
                div().flex().justify_end().w_full().child(
                    div().w(relative(PREVIEW_SELECTOR_WIDTH_PROPORTION)).child(
                        Select::new(&self.preview_view_select)
                            .id("preview-view-mode")
                            .small()
                            .accessibility_label("Preview view"),
                    ),
                ),
                cx,
            ))
            .child(Self::option(
                "preview-plugin-chain",
                "Preview plugin chain",
                PLUGIN_PREVIEW_TOOLTIP,
                settings.preview_plugin_chain,
                |settings, checked| settings.preview_plugin_chain = checked,
                cx,
            ))
            .child(Self::option(
                "compensate-preview-latency",
                "Compensate plugin latency",
                COMPENSATION_TOOLTIP,
                settings.compensate_preview_latency,
                |settings, checked| settings.compensate_preview_latency = checked,
                cx,
            ))
            .child(Self::option(
                "continue-playback",
                "Continue playback when changing files",
                CONTINUE_TOOLTIP,
                settings.continue_playback,
                |settings, checked| settings.continue_playback = checked,
                cx,
            ))
            .child(Self::option(
                "play-from-first-cue-point",
                "Play from first cue point",
                FIRST_CUE_TOOLTIP,
                settings.play_from_first_cue_point,
                |settings, checked| settings.play_from_first_cue_point = checked,
                cx,
            ))
            .child(Self::option(
                "serato-waveform-colours",
                "Serato waveform colours",
                SERATO_COLOURS_TOOLTIP,
                settings.serato_waveform_colours,
                |settings, checked| settings.serato_waveform_colours = checked,
                cx,
            ))
            .child(Self::option(
                "show-gain-adjusted-metrics",
                "Show custom gain estimates",
                GAIN_ADJUSTED_METRICS_TOOLTIP,
                settings.show_gain_adjusted_metrics,
                |settings, checked| settings.show_gain_adjusted_metrics = checked,
                cx,
            ))
            .child(self.render_loudness_range(cx))
            .when_some(self.range_error.clone(), |group, error| {
                group.child(
                    div()
                        .text_size(rems(HEADING_FONT_SIZE))
                        .text_color(color(palette(cx).vivid))
                        .child(error),
                )
            })
    }

    /// Keeps the independent source warning types and their shared line option on one row.
    fn render_overload_group(&self, cx: &Context<Self>) -> Div {
        group("Source overload indicators", cx).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .child(div().flex_1().child(Self::option(
                    "show-sample-overloads",
                    "Peak",
                    SAMPLE_OVERLOADS_TOOLTIP,
                    self.settings.show_sample_overloads,
                    |settings, checked| settings.show_sample_overloads = checked,
                    cx,
                )))
                .child(div().flex_1().child(Self::option(
                    "show-true-peak-overloads",
                    "True Peak",
                    TRUE_PEAK_OVERLOADS_TOOLTIP,
                    self.settings.show_true_peak_overloads,
                    |settings, checked| settings.show_true_peak_overloads = checked,
                    cx,
                )))
                .child(div().flex_1().child(Self::option(
                    "show-overload-lines",
                    "Vertical lines",
                    OVERLOAD_LINES_TOOLTIP,
                    self.settings.show_overload_lines,
                    |settings, checked| settings.show_overload_lines = checked,
                    cx,
                ))),
        )
    }

    /// Renders the appearance group with the theme choice.
    fn render_appearance_group(&self, cx: &App) -> Div {
        group("Appearance", cx).child(choice_row(
            "Theme",
            THEME_TOOLTIP,
            div().flex().justify_end().w_full().child(
                div().w(relative(PREVIEW_SELECTOR_WIDTH_PROPORTION)).child(
                    Select::new(&self.theme_select)
                        .id("theme")
                        .small()
                        .accessibility_label("Theme"),
                ),
            ),
            cx,
        ))
    }

    /// Renders the cache group with the limits of the spectrograms and of the whole database.
    fn render_cache_group(&self, cx: &App) -> Div {
        group("Cache", cx)
            .child(choice_row(
                "Spectrograms",
                SPECTROGRAM_LIMIT_TOOLTIP,
                Select::new(&self.spectrogram_limit_select)
                    .id("spectrogram-cache-limit")
                    .small()
                    .accessibility_label("Spectrogram cache limit"),
                cx,
            ))
            .child(choice_row(
                "Total size",
                TOTAL_LIMIT_TOOLTIP,
                Select::new(&self.total_limit_select)
                    .id("total-cache-limit")
                    .small()
                    .accessibility_label("Total cache limit"),
                cx,
            ))
    }

    /// Renders the loudness graph toggle and its two associated axis limits.
    fn render_loudness_range(&self, cx: &Context<Self>) -> Div {
        let enabled = self.settings.show_loudness_graph;
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(rems(PADDING))
            .child(div().flex_1().child(Self::option(
                "show-loudness-graph",
                "Show loudness graph",
                LOUDNESS_GRAPH_TOOLTIP,
                enabled,
                |settings, checked| settings.show_loudness_graph = checked,
                cx,
            )))
            .child(limit_field(
                "loudness-minimum",
                "Min (LUFS)",
                "Minimum loudness (LUFS)",
                &self.minimum_input,
                cx,
            ))
            .child(limit_field(
                "loudness-maximum",
                "Max (LUFS)",
                "Maximum loudness (LUFS)",
                &self.maximum_input,
                cx,
            ))
    }

    /// Renders an option checkbox that changes one setting.
    fn option(
        id: &'static str,
        label: &'static str,
        tooltip_text: &'static str,
        checked: bool,
        update: fn(&mut GuiSettings, bool),
        cx: &Context<Self>,
    ) -> Checkbox {
        Checkbox::new(id)
            .label(label)
            .small()
            .checked(checked)
            .tooltip(tooltip_text)
            .text_size(rems(FONT_SIZE))
            .on_change(cx.listener(move |view, checked: &bool, _, cx| {
                let mut settings = view.settings.clone();
                update(&mut settings, *checked);
                view.send(settings, cx);
            }))
    }
}

impl EventEmitter<SettingsEvent> for SettingsView {}

impl Focusable for SettingsView {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id(crate::control_ids::AUDIO_SETTINGS_WINDOW)
            .key_context(SETTINGS_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|_, _: &CloseAudioSettings, window, _| window.remove_window()))
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .bg(color(palette(cx).window))
            .text_color(color(palette(cx).text))
            .font_family(TEXT_FONT)
            .text_size(rems(FONT_SIZE))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems(SECTION_SPACING))
                    .p_4()
                    .child(self.render_device_group(cx))
                    .child(self.render_preview_group(cx))
                    .child(self.render_overload_group(cx))
                    .child(self.render_appearance_group(cx))
                    .child(self.render_cache_group(cx)),
            )
    }
}

/// Replaces the choices of a select and selects one of them.
fn set_choices(
    select: &Entity<SelectState<Vec<SharedString>>>,
    labels: Vec<SharedString>,
    selected: Option<usize>,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) {
    select.update(cx, |state, cx| {
        state.set_items(labels, window, cx);
        state.set_selected_index(selected.map(IndexPath::new), window, cx);
    });
}

/// Replaces the text of a field unless it already shows it, so the caret of a field being edited stays.
fn set_text(input: &Entity<InputState>, text: String, window: &mut Window, cx: &mut Context<SettingsView>) {
    input.update(cx, |state, cx| {
        if state.value() != text {
            state.set_value(text, window, cx);
        }
    });
}

/// Returns the label of a cache limit.
fn limit_label(bytes: u64) -> SharedString {
    SharedString::from(CacheLimits::label(bytes))
}

/// Returns the limit that a confirmed choice stands for.
fn selected_limit(event: &SelectEvent<Vec<SharedString>>, choices: &[u64]) -> Option<u64> {
    let SelectEvent::Confirm(label) = event;
    let label = label.as_ref()?;
    choices.iter().copied().find(|&bytes| limit_label(bytes) == *label)
}

/// Returns the label of a sample rate, for example "44.1 kHz".
fn rate_label(rate: u32) -> SharedString {
    SharedString::from(format!("{} kHz", format_kilohertz(rate)))
}

/// Returns the label of a buffer size with its duration at the output rate, for example "256 samples (5.3 ms)".
fn buffer_label(frames: Option<u32>, output_rate: Option<u32>) -> SharedString {
    frames.map_or_else(
        || SharedString::from(DEFAULT_BUFFER_LABEL),
        |frames| {
            let text = output_rate.filter(|&rate| rate > 0).map_or_else(
                || format!("{frames} samples"),
                |rate| {
                    format!(
                        "{frames} samples ({:.1} ms)",
                        f64::from(frames) * 1000.0 / f64::from(rate)
                    )
                },
            );
            SharedString::from(text)
        },
    )
}

/// Renders a titled group of rows on a rounded panel.
fn group(title: &'static str, cx: &App) -> Div {
    let palette = palette(cx);
    div()
        .flex()
        .flex_col()
        .gap(rems(ROW_SPACING))
        .p(rems(PADDING))
        .rounded(rems(CORNER_RADIUS * 0.0625))
        .bg(color(palette.panel))
        .border_1()
        .border_color(palette.overlay(OUTLINE_ALPHA))
        .child(
            div()
                .pb(rems(0.125))
                .text_size(rems(HEADING_FONT_SIZE))
                .text_color(color(palette.text_secondary))
                .child(title),
        )
}

/// Renders a captioned row holding a choice, with a tooltip over the whole row.
fn choice_row(
    caption: &'static str,
    tooltip_text: &'static str,
    control: impl IntoElement,
    cx: &App,
) -> impl IntoElement {
    div()
        .id(ElementId::Name(caption.into()))
        .tooltip(tooltip(tooltip_text))
        .flex()
        .flex_row()
        .items_center()
        .gap(rems(PADDING))
        .child(
            div()
                .w(rems(CAPTION_WIDTH))
                .flex_none()
                .text_color(color(palette(cx).text_secondary))
                .child(caption),
        )
        .child(div().flex_1().min_w_0().child(control))
}

/// Renders a captioned loudness limit field.
fn limit_field(
    id: &'static str,
    caption: &'static str,
    label: &'static str,
    input: &Entity<InputState>,
    cx: &App,
) -> AnyElement {
    div()
        .id(id)
        .tooltip(tooltip(LOUDNESS_LIMIT_TOOLTIP))
        .flex()
        .flex_row()
        .items_center()
        .gap(rems(0.375))
        .child(div().text_color(color(palette(cx).text_secondary)).child(caption))
        .child(
            div()
                .w(rems(LIMIT_INPUT_WIDTH))
                .child(Input::new(input).id("loudness-limit-input").aria_label(label).small()),
        )
        .into_any_element()
}

#[cfg(test)]
mod integration_tests {
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{AnyWindowHandle, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, px, size};

    use super::*;
    use crate::test_helpers::open_test_window;

    /// Production preferences view and the framework handle of its owning window.
    struct OpenedSettings {
        handle: AnyWindowHandle,
        view: Entity<SettingsView>,
    }

    /// Opens the production settings view with enough space to exercise every preference without audio hardware.
    fn open_settings(cx: &TestAppContext) -> OpenedSettings {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::install(cx);
        });
        let (window, view) = open_test_window(
            cx,
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Point::default(),
                    size(px(800.0), px(900.0)),
                ))),
                ..WindowOptions::default()
            },
            |window, cx| cx.new(|cx| SettingsView::new(&SettingsSnapshot::default(), window, cx)),
        );
        OpenedSettings { handle: window, view }
    }

    /// Names remain attached to the actual semantic controls after canonical settings synchronization.
    #[gpui_kit::test]
    fn settings_controls_have_names_and_accept_keyboard_edits(cx: &mut TestAppContext) {
        let OpenedSettings { handle, view } = open_settings(cx);
        let snapshot = SettingsSnapshot {
            devices: vec![String::from("Test output")],
            device: Some(String::from("Test output")),
            sample_rate: Some(48_000),
            ..SettingsSnapshot::default()
        };
        for _ in 0..2 {
            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |view, cx| view.sync(&snapshot, window, cx));
                window.render_frame(cx);
                for label in [
                    "Output",
                    "Sample rate",
                    "Buffer size",
                    "Preview view",
                    "Theme",
                    "Spectrogram cache limit",
                    "Total cache limit",
                ] {
                    let control = window.find_by_label(label);
                    assert_eq!(control.role(), Some(gpui_kit::Role::ComboBox), "{label}");
                }
                for label in ["Minimum loudness (LUFS)", "Maximum loudness (LUFS)"] {
                    let control = window.find_by_label(label);
                    assert_eq!(control.role(), Some(gpui_kit::Role::TextInput), "{label}");
                }
                window.within("loudness-minimum").click("input-state", cx);
                window.press(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" }, cx);
                window.input("-36", cx);
                window.press("enter", cx);
            })
            .expect("operates named settings controls");
            cx.run_until_parked();
            cx.read(|cx| assert_eq!(view.read(cx).settings.loudness_minimum, -36));
        }
    }

    /// Named selectors deliver real keyboard requests without opening physical audio devices.
    #[gpui_kit::test]
    fn named_output_choices_deliver_keyboard_requests(cx: &mut TestAppContext) {
        let OpenedSettings { handle, view } = open_settings(cx);
        let snapshot = SettingsSnapshot {
            devices: vec![String::from("First output"), String::from("Second output")],
            device: Some(String::from("First output")),
            sample_rate: Some(44_100),
            capabilities: Some(DeviceCapabilities {
                sample_rates: vec![44_100, 48_000],
                buffer_sizes: vec![256],
                ..DeviceCapabilities::default()
            }),
            ..SettingsSnapshot::default()
        };
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |view, cx| view.sync(&snapshot, window, cx));
        })
        .expect("supplies synthetic device capabilities");
        for (id, label) in [
            ("output-device", "Output"),
            ("output-sample-rate", "Sample rate"),
            ("output-buffer-size", "Buffer size"),
        ] {
            cx.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                assert_eq!(window.find_by_label(label).role(), Some(gpui_kit::Role::ComboBox));
                window.within(id).click("input", cx);
                window.press("down", cx);
                window.press("enter", cx);
            })
            .expect("operates named output selector");
            cx.run_until_parked();
        }
        cx.read(|cx| {
            let settings = &view.read(cx).settings;
            assert_eq!(settings.output_device.as_deref(), Some("Second output"));
            assert_eq!(settings.sample_rate, Some(48_000));
            assert_eq!(settings.buffer_size, Some(256));
        });
    }

    /// Reactivating retained windows never replaces an explicit application motion override.
    /// Native preference probing is deliberately disabled by the framework's test scheduler.
    #[gpui_kit::test]
    fn window_activation_preserves_explicit_motion_preferences(cx: &mut TestAppContext) {
        let first = open_settings(cx);
        let second = open_settings(cx);
        for (window, preference, reduced) in [
            (first.handle, gpui_kit::base::ReduceMotionPreference::Reduce, true),
            (second.handle, gpui_kit::base::ReduceMotionPreference::Allow, false),
        ] {
            cx.update(|cx| gpui_kit::base::set_reduce_motion_preference(preference, cx));
            cx.update_window(window, |_, window, _| window.activate_window())
                .expect("activates the production settings window");
            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| {
                assert!(window.is_window_active());
                assert_eq!(cx.reduce_motion(), reduced);
            })
            .expect("retains the explicit preference after activation");
        }
    }

    #[gpui_kit::test]
    fn gain_adjusted_metrics_are_enabled_by_default_and_can_be_toggled(cx: &mut TestAppContext) {
        let OpenedSettings { handle, view } = open_settings(cx);
        for enabled in [false, true] {
            cx.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                assert_eq!(window.find("show-gain-adjusted-metrics").checked(), Some(!enabled));
                window.click("show-gain-adjusted-metrics", cx);
                window.render_frame(cx);
                assert_eq!(window.find("show-gain-adjusted-metrics").checked(), Some(enabled));
                assert_eq!(view.read(cx).settings.show_gain_adjusted_metrics, enabled);
            })
            .expect("toggles gain-adjusted metrics");
            cx.run_until_parked();
        }
    }

    #[gpui_kit::test]
    fn loudness_range_remains_editable_when_graph_is_hidden(cx: &mut TestAppContext) {
        let OpenedSettings { handle, view } = open_settings(cx);
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            if window.find("show-loudness-graph").checked() == Some(true) {
                window.click("show-loudness-graph", cx);
            }
            window.render_frame(cx);
            for id in ["loudness-minimum", "loudness-maximum"] {
                assert_ne!(window.within(id).find("loudness-limit-input").disabled(), Some(true));
            }
            let minimum = view.read(cx).minimum_input.clone();
            let maximum = view.read(cx).maximum_input.clone();
            minimum.update(cx, |input, cx| input.set_value("-36", window, cx));
            maximum.update(cx, |input, cx| input.set_value("-3", window, cx));
            window.within("loudness-minimum").click("input-state", cx);
            window.press("enter", cx);
        })
        .expect("edits the hidden graph range");
        cx.run_until_parked();
        cx.read(|cx| {
            let settings = &view.read(cx).settings;
            assert!(!settings.show_loudness_graph);
            assert_eq!((settings.loudness_minimum, settings.loudness_maximum), (-36, -3));
        });
    }

    #[gpui_kit::test]
    fn overload_controls_accept_all_eight_independent_combinations(cx: &mut TestAppContext) {
        let OpenedSettings { handle, view } = open_settings(cx);
        for sample in [false, true] {
            for true_peak in [false, true] {
                for lines in [false, true] {
                    for (id, checked) in [
                        ("show-sample-overloads", sample),
                        ("show-true-peak-overloads", true_peak),
                        ("show-overload-lines", lines),
                    ] {
                        cx.update_window(handle, |_, window, cx| {
                            window.render_frame(cx);
                            if window.find(id).checked() != Some(checked) {
                                window.click(id, cx);
                            }
                            assert_eq!(window.find(id).checked(), Some(checked));
                        })
                        .expect("operates an overload checkbox");
                        cx.run_until_parked();
                    }
                    cx.read(|cx| {
                        let settings = &view.read(cx).settings;
                        assert_eq!(settings.show_sample_overloads, sample);
                        assert_eq!(settings.show_true_peak_overloads, true_peak);
                        assert_eq!(settings.show_overload_lines, lines);
                    });
                }
            }
        }
    }

    #[gpui_kit::test]
    fn preview_selector_uses_keyboard_and_retains_its_identity_when_synced(cx: &mut TestAppContext) {
        let OpenedSettings { handle, view } = open_settings(cx);
        let selector = cx.read(|cx| view.read(cx).preview_view_select.entity_id());
        for mode in PreviewViewMode::ALL {
            if mode != PreviewViewMode::Waveform {
                cx.update_window(handle, |_, window, cx| {
                    window.render_frame(cx);
                    window.within("preview-view-mode").click("input", cx);
                    window.press("down", cx);
                    window.press("enter", cx);
                })
                .expect("selects the next preview mode");
                cx.run_until_parked();
            }
            cx.read(|cx| assert_eq!(view.read(cx).settings.preview_view_mode, mode));
        }
        let snapshot = SettingsSnapshot {
            settings: GuiSettings {
                preview_view_mode: PreviewViewMode::Spectrogram,
                ..GuiSettings::default()
            },
            ..SettingsSnapshot::default()
        };
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |view, cx| view.sync(&snapshot, window, cx));
            window.render_frame(cx);
            assert_eq!(window.find("preview-view-mode").value(), Some("Spectrogram"));
            assert_eq!(view.read(cx).preview_view_select.entity_id(), selector);
        })
        .expect("syncs the canonical preview mode");
    }

    #[gpui_kit::test]
    fn theme_selector_requests_every_choice_and_shows_the_synced_one(cx: &mut TestAppContext) {
        let OpenedSettings { handle, view } = open_settings(cx);
        for preference in [ThemePreference::Dark, ThemePreference::Light] {
            cx.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                window.within("theme").click("input", cx);
                window.press("down", cx);
                window.press("enter", cx);
            })
            .expect("selects the next theme");
            cx.run_until_parked();
            cx.read(|cx| assert_eq!(view.read(cx).settings.theme, preference));
        }
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |view, cx| view.sync(&SettingsSnapshot::default(), window, cx));
            window.render_frame(cx);
            assert_eq!(window.find("theme").value(), Some("System"));
        })
        .expect("syncs the saved theme");
    }
}

#[cfg(test)]
mod test_choice_labels {
    use super::*;

    #[test]
    fn buffer_sizes_show_their_duration() {
        assert_eq!(buffer_label(Some(256), Some(48_000)), "256 samples (5.3 ms)");
        assert_eq!(buffer_label(Some(256), None), "256 samples");
        assert_eq!(buffer_label(None, Some(48_000)), DEFAULT_BUFFER_LABEL);
    }

    #[test]
    fn rates_show_kilohertz() {
        assert_eq!(rate_label(44_100), "44.1 kHz");
        assert_eq!(rate_label(48_000), "48 kHz");
    }
}
