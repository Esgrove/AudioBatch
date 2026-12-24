//! Retained Iced editor ownership, balanced host gestures, and uncommitted numeric drafts.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::keyboard::{Key, key::Named};
use iced::{Element, Point, Size, Subscription, Task, Theme};
use iced_baseview as iced;
use image_control_dsp::{AnalysisTap, ColourMode, SharedState};

#[path = "editor_choices.rs"]
mod choices;
#[path = "editor_commands.rs"]
mod commands;
#[path = "editor_controls.rs"]
mod controls;
#[cfg(test)]
#[path = "editor_display_tests.rs"]
mod display_tests;
#[path = "editor_render_telemetry.rs"]
pub mod editor_render_telemetry;
#[path = "full_band_panel.rs"]
mod full_band_panel;
#[path = "history_lane.rs"]
mod history_lane;
#[path = "layout.rs"]
mod layout;
#[path = "editor_menus.rs"]
mod menus;
#[path = "plot_layout.rs"]
mod plot_layout;
#[path = "plot_overlay.rs"]
mod plot_overlay;
#[path = "position_profile.rs"]
mod position_profile;
#[path = "editor_refresh.rs"]
mod refresh;
#[path = "editor_rules.rs"]
mod rules;
#[cfg(test)]
#[path = "editor_snapshots.rs"]
mod snapshots;
#[cfg(test)]
#[path = "editor_tests.rs"]
mod tests;
#[path = "editor_view.rs"]
mod view;

use crate::params::{
    BYPASS_PARAMETER, CROSSOVER_PARAMETERS, DELTA_PARAMETER, Parameters, band_parameter_id, parameter_spec,
};
use crate::plugin::ImageControl;
use crate::spectrogram;
use full_band_panel::peak_feed;
use plugin_shared_framework::{EditorGeometry, EditorScale, HostMenuAction};
use plugin_shared_ui::interface::InterfaceChange;
use plugin_shared_ui::menu::{ContextMenu, MenuEvent, MenuOpening, menu_uses_key, opens_menu};
use plugin_shared_ui::meters::{PeakFeed, PeakSignal};
use plugin_shared_ui::sound_editor::{ControlMessage, SoundEditor};
use plugin_shared_ui::theme_preference::ThemePreference;
use plugin_shared_ui::{ProgramContext, ShortcutState, theme};
use rules::ImagerRules;

pub use crate::params::EditorBinding;

/// Initial window size, shared with the native bridge.
pub const EDITOR_SIZE: (f32, f32) = layout::DEFAULT_SIZE;
/// Minimum dimensions shared with the host's resize constraints.
pub const MIN_EDITOR_SIZE: (f32, f32) = layout::MIN_SIZE;
/// Encoded spectrum composites are sampled over a stable window, independently of GUI timer frequency.
const FRAME_RATE_WINDOW: Duration = Duration::from_millis(500);

/// Window-owned state keeps parameter atomics authoritative and never holds mutable audio-processing state.
pub struct EditorState {
    /// Gestures, value entry, comparison, and presets of the sound parameters.
    sound: SoundEditor<Parameters, ImagerRules>,
    /// Authoritative sound parameters, layout preferences, and editing history.
    parameters: Arc<Parameters>,
    /// Controls and editor transport shared with the audio thread.
    shared: Arc<SharedState>,
    /// Host adapter for window resize requests and changes outside the sound parameters.
    binding: Rc<dyn EditorBinding>,
    /// Spectrogram widget state, or the error that left analysis unavailable.
    spectrogram: Result<spectrogram::Spectrogram, std::io::Error>,
    /// Host-accepted logical window size, absent in tests without a native window.
    window_size: Option<iced::shell::SharedWindowSize>,
    /// Wakes the native poll subscription, absent in tests without a native window.
    notifier: Option<iced::PollSubNotifier>,
    /// Dark or light theme that every editor of the plugins shares.
    theme: Arc<ThemePreference>,
    /// Editor scale of this instance, which the window follows.
    geometry: Arc<EditorGeometry>,
    /// Whether the narrow-layout comparison and preset toolbar is shown.
    toolbar_shown: bool,
    /// Whether the band correlation meters are shown.
    correlation_shown: bool,
    /// Whether the history lanes are shown.
    history_shown: bool,
    /// Whether the full-band panel is open rather than collapsed to its rail.
    full_band_open: bool,
    /// Whether the open full-band panel shows its history lane.
    full_band_history_shown: bool,
    /// Readings the history lanes draw, shared by the lanes that advance it from their redraws.
    history: Rc<RefCell<history_lane::HistoryFeed>>,
    /// Mid and Side peak ballistics that the full-band panel and rail draw.
    peaks: Rc<RefCell<PeakFeed>>,
    /// Height of the band controls area, which the divider drag changes.
    band_height: f32,
    /// Origin of the divider drag between the plot and the band controls.
    divider_drag: Option<GeometryDrag>,
    /// Origin of the resize-grip drag.
    resize_drag: Option<GeometryDrag>,
    /// Whether the bands show only their compact values.
    compact_bands: bool,
    /// Whether the spectrogram is hidden, which also stops its analysis.
    spectrogram_hidden: bool,
    /// Whether the plot fills the editor.
    maximize_spectrogram: bool,
    /// Whether the position profile shows beside the plot.
    position_profile_shown: bool,
    /// Whether the user stopped analysis while keeping the plot visible.
    analysis_stopped: bool,
    /// Whether the shortcut help is shown.
    shortcuts_shown: bool,
    /// Why the user guide could not be opened the last time.
    guide_error: Option<String>,
    /// Open context menu.
    menu: Option<ContextMenu<Message>>,
    /// Band under the pointer in the plot.
    plot_band: Option<usize>,
    /// Origin of the latest vertical trim drag in the plot, which applies while its gesture is open.
    plot_gain: Option<PlotGain>,
    /// Measured spectrogram frames per second, for the frame-rate diagnostic.
    refresh_rate: f32,
    /// Start of the current frame-rate measurement window.
    frame_rate_started: Instant,
    /// Rendered frame count at the start of the current measurement window.
    measured_frames: u64,
    /// Render timing recorder of the render benchmark, absent in normal use.
    editor_render_telemetry: Option<editor_render_telemetry::Recorder>,
}

/// Native window construction retains immutable inputs, with all interactive state created at boot.
pub struct EditorProgram(ProgramContext<ImageControl>);

/// Captured drag origin is independent of host-accepted resize updates during raw pointer motion.
struct GeometryDrag {
    pointer: Point,
    size: Size,
}

/// Starting value of a band trim that a vertical plot drag offsets.
struct PlotGain {
    /// Restore generation the drag belongs to.
    generation: u64,
    /// Dragged Mid or Side trim.
    id: u32,
    /// Plain value of the trim when the drag began, in dB.
    baseline: f64,
}

/// Window parts of an editor, which are absent without a native window.
struct EditorResources {
    /// Spectrogram widget state, or the error that left analysis unavailable.
    spectrogram: Result<spectrogram::Spectrogram, std::io::Error>,
    /// Host-accepted logical window size.
    window_size: Option<iced::shell::SharedWindowSize>,
    /// Wakes the native poll subscription.
    notifier: Option<iced::PollSubNotifier>,
    /// Dark or light theme that every editor of the plugins shares.
    theme: Arc<ThemePreference>,
    /// Editor scale of this instance.
    geometry: Arc<EditorGeometry>,
    /// Render timing recorder of the render benchmark.
    telemetry: Option<editor_render_telemetry::Recorder>,
}

/// Messages carry stable parameter ids instead of borrowed widget or host objects.
#[derive(Clone, Debug)]
pub enum Message {
    Control(ControlMessage),
    Plot(plot_overlay::PlotEvent),
    SoloHovered,
    Shortcut(Box<Self>),
    DividerNudge(f32),
    MelScale(bool),
    SolidRendering(bool),
    PanMidpoint(f32),
    PanEdge(f32),
    SmoothCorrelation,
    ShowFps,
    Interface(InterfaceChange),
    HideSpectrogram,
    MaximizeSpectrogram,
    PositionProfile,
    StopAnalysis,
    Shortcuts,
    FocusNext(bool),
    Link(usize, bool),
    Toolbar,
    Correlation,
    FullBandPanel,
    FullBandHistory,
    History,
    HistorySeconds(f32),
    HistoryTraces(image_control_dsp::HistoryTraces),
    ProfileRange(f32),
    Settings,
    UserGuide,
    Tap(AnalysisTap),
    Persistence(f32),
    Contrast(f32),
    Colour(ColourMode),
    Refresh,
    Resize,
    DividerStart(Point),
    ResizeStart(Point),
    Pointer(Point),
    CompactBands,
    CloseSettings,
    ResetAppearance,
    OpenMenu(menus::MenuTarget, MenuOpening),
    Menu(Box<MenuEvent<Self>>),
    HostMenu(HostMenuAction),
    ResetPeakHold,
    ResetBand(usize),
    ResetStripHeight,
    Ignore,
}

impl EditorState {
    /// Builds the production update owner without native resources for host-binding contract tests.
    #[cfg(test)]
    pub fn for_host_test(
        parameters: Arc<Parameters>,
        shared: Arc<SharedState>,
        binding: Rc<dyn EditorBinding>,
    ) -> Self {
        Self::new(
            parameters,
            shared,
            binding,
            EditorResources {
                spectrogram: Err(std::io::Error::other("headless host interaction test")),
                window_size: None,
                notifier: None,
                theme: Arc::new(ThemePreference::in_memory()),
                geometry: Arc::new(EditorGeometry::new(&crate::plugin::EDITOR_SIZES)),
                telemetry: None,
            },
        )
    }

    /// Starts from the saved layout, with no pending edit.
    fn new(
        parameters: Arc<Parameters>,
        shared: Arc<SharedState>,
        binding: Rc<dyn EditorBinding>,
        resources: EditorResources,
    ) -> Self {
        let preferences = parameters.layout.preferences();
        let rules = ImagerRules {
            linked: preferences.linked,
        };
        if let Ok(spectrogram) = &resources.spectrogram {
            spectrogram.set_position_profile_enabled(preferences.position_profile_shown);
        }
        Self {
            sound: SoundEditor::new(Arc::clone(&parameters), Rc::clone(&binding), rules),
            parameters,
            binding,
            spectrogram: resources.spectrogram,
            window_size: resources.window_size,
            notifier: resources.notifier,
            theme: resources.theme,
            geometry: resources.geometry,
            toolbar_shown: preferences.toolbar_shown,
            correlation_shown: preferences.correlation_shown,
            history_shown: preferences.history_shown,
            full_band_open: preferences.full_band_panel_shown,
            full_band_history_shown: preferences.full_band_history_shown,
            history: Rc::new(RefCell::new(history_lane::HistoryFeed::new(Arc::clone(&shared)))),
            peaks: Rc::new(RefCell::new(peak_feed(preferences.meter_range, Arc::clone(&shared)))),
            shared,
            band_height: preferences.band_height,
            divider_drag: None,
            resize_drag: None,
            compact_bands: preferences.compact_bands,
            spectrogram_hidden: preferences.spectrogram_hidden,
            maximize_spectrogram: preferences.maximize_spectrogram,
            position_profile_shown: preferences.position_profile_shown,
            analysis_stopped: preferences.analysis_stopped,
            shortcuts_shown: false,
            guide_error: None,
            menu: None,
            plot_band: None,
            plot_gain: None,
            refresh_rate: 0.0,
            frame_rate_started: Instant::now(),
            measured_frames: 0,
            editor_render_telemetry: resources.telemetry,
        }
    }

    /// Applies only local user messages, leaving host automation as atomics read directly by each view.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        if self.synchronize_restore() && message.continues_edit() {
            return Task::none();
        }
        match message {
            Message::Control(control) => {
                if matches!(control, ControlMessage::EndGesture) {
                    self.divider_drag = None;
                    self.resize_drag = None;
                }
                self.sound.update(control);
            }
            Message::MelScale(_)
            | Message::SolidRendering(_)
            | Message::PanMidpoint(_)
            | Message::PanEdge(_)
            | Message::SmoothCorrelation
            | Message::ShowFps
            | Message::Persistence(_)
            | Message::Contrast(_)
            | Message::Colour(_)
            | Message::HistorySeconds(_)
            | Message::HistoryTraces(_)
            | Message::ProfileRange(_)
            | Message::ResetAppearance => self.update_display(&message),
            Message::DividerNudge(_)
            | Message::HideSpectrogram
            | Message::MaximizeSpectrogram
            | Message::PositionProfile
            | Message::StopAnalysis
            | Message::Shortcuts
            | Message::CompactBands
            | Message::CloseSettings
            | Message::Toolbar
            | Message::Correlation
            | Message::FullBandPanel
            | Message::FullBandHistory
            | Message::History
            | Message::Settings
            | Message::UserGuide
            | Message::Tap(_) => self.update_layout(&message),
            Message::Plot(event) => self.update_plot(event),
            Message::Shortcut(command) => {
                if command.is_sound_shortcut() && !self.sound.sound_shortcuts_enabled() {
                    return Task::none();
                }
                return self.update(*command);
            }
            Message::SoloHovered => {
                if let Some(band) = self.plot_band {
                    self.sound
                        .toggle_parameter(band_parameter_id(band, 5).expect("band Solo"));
                }
            }
            Message::FocusNext(backwards) => return self.focus_next(backwards),
            Message::DividerStart(pointer) => self.start_divider(pointer),
            Message::ResizeStart(pointer) => self.start_resize(pointer),
            Message::Pointer(pointer) => self.move_pointer(pointer),
            Message::Resize => self.sound.interrupt(),
            Message::Link(band, linked) => {
                if let Some(value) = self.sound.rules.linked.get_mut(band) {
                    *value = linked;
                }
            }
            Message::Interface(change) => self.change_interface(change),
            Message::OpenMenu(target, opening) => self.open_menu(target, opening),
            Message::Menu(event) => return self.finish_menu(*event),
            Message::HostMenu(action) => {
                self.binding.invoke_host_menu(action);
            }
            Message::ResetPeakHold => {
                let mut peaks = self.peaks.borrow_mut();
                peaks.reset_hold(PeakSignal::Mid);
                peaks.reset_hold(PeakSignal::Side);
            }
            Message::ResetBand(band) => self.reset_band(band),
            Message::ResetStripHeight => self.band_height = crate::editor_preferences::DEFAULT_BAND_HEIGHT,
            Message::Refresh => self.refresh(),
            Message::Ignore => {}
        }
        if !self.synchronize_restore() {
            self.remember_layout();
        }
        self.synchronize_restore();
        Task::none()
    }

    /// Subscribes to the bridge's timer and raw releases, including events already handled by a child widget.
    pub fn subscription() -> Subscription<Message> {
        Subscription::batch([
            iced::window_resized().map(|()| Message::Resize),
            iced::event::listen_raw(|event, status, _| {
                if status == iced::event::Status::Ignored
                    && let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Tab),
                        modifiers,
                        ..
                    }) = &event
                {
                    Some(Message::FocusNext(modifiers.shift()))
                } else {
                    shortcut_event_message(&event)
                        .map(|message| Message::Shortcut(Box::new(message)))
                        .filter(|_| status == iced::event::Status::Ignored)
                        .or_else(|| release_message(&event))
                }
            }),
        ])
    }

    /// Captures the state that decides which keys the editor claims from the host.
    const fn shortcut_state(&self) -> ShortcutState {
        ShortcutState {
            sound_shortcuts_enabled: self.sound.sound_shortcuts_enabled(),
            modal_shown: self.sound.modal_shown() || self.shortcuts_shown,
            band_hovered: self.plot_band.is_some(),
            menu_shown: self.menu.is_some(),
        }
    }

    /// Captures view choices before notifying hosts, without retaining editor state in the state codec.
    fn remember_layout(&self) {
        let preferences = crate::editor_preferences::LayoutPreferences {
            linked: self.sound.rules.linked,
            toolbar_shown: self.toolbar_shown,
            correlation_shown: self.correlation_shown,
            history_shown: self.history_shown,
            full_band_panel_shown: self.full_band_open,
            full_band_history_shown: self.full_band_history_shown,
            compact_bands: self.compact_bands,
            band_height: self.band_height.clamp(layout::MIN_BAND_HEIGHT, 4096.0),
            spectrogram_hidden: self.spectrogram_hidden,
            maximize_spectrogram: self.maximize_spectrogram,
            position_profile_shown: self.position_profile_shown,
            analysis_stopped: self.analysis_stopped,
            meter_range: self.peaks.borrow().range(),
        };
        if preferences != self.parameters.layout.preferences()
            && self.parameters.layout.publish_preferences(preferences)
        {
            self.binding.mark_dirty();
        }
    }

    /// Resolves the previous draft before native traversal and cancels it if a host callback recalls state.
    fn focus_next(&mut self, backwards: bool) -> Task<Message> {
        if self.sound.settings_shown && !self.sound.presets.shown {
            return Task::none();
        }
        self.sound.commit_before_traversal();
        self.synchronize_restore();
        if backwards {
            iced::widget::operation::focus_previous()
        } else {
            iced::widget::operation::focus_next()
        }
    }

    /// Publishes a validated appearance change once, independently of sound automation.
    fn set_display_preferences(&self, display: image_control_dsp::DisplayPreferences) {
        if self.shared.display_preferences() != display && self.shared.set_display_preferences(display) {
            self.binding.mark_dirty();
        }
    }

    /// Applies one setting of the editor itself, independently of sound and undo.
    fn change_interface(&self, change: InterfaceChange) {
        match change {
            // A failed write still applies the theme to this process, so there is nothing to report.
            InterfaceChange::Theme(theme) => drop(self.theme.select(theme)),
            InterfaceChange::Scale(scale) => self.set_scale(scale),
            InterfaceChange::MeterBottom(level) => {
                let mut peaks = self.peaks.borrow_mut();
                let range = peaks.range().with_bottom(level);
                peaks.set_range(range);
            }
            InterfaceChange::MeterTop(level) => {
                let mut peaks = self.peaks.borrow_mut();
                let range = peaks.range().with_top(level);
                peaks.set_range(range);
            }
        }
    }

    /// Stores the editor scale, which the window follows with a resize that keeps the content size.
    /// The scale stays as it is when the host declines that size.
    fn set_scale(&self, scale: EditorScale) {
        if self.geometry.scale() != scale {
            self.geometry.set_scale(scale);
            self.binding.mark_dirty();
        }
    }

    /// Discards pre-recall GUI work and closes its exact gesture participants without replaying any values.
    fn synchronize_restore(&mut self) -> bool {
        if !self.sound.synchronize_restore() {
            return false;
        }
        self.discard_menu();
        let preferences = self.parameters.layout.preferences();
        self.sound.rules.linked = preferences.linked;
        self.toolbar_shown = preferences.toolbar_shown;
        self.correlation_shown = preferences.correlation_shown;
        self.history_shown = preferences.history_shown;
        self.full_band_open = preferences.full_band_panel_shown;
        self.full_band_history_shown = preferences.full_band_history_shown;
        self.peaks.borrow_mut().set_range(preferences.meter_range);
        self.compact_bands = preferences.compact_bands;
        self.band_height = preferences.band_height;
        self.spectrogram_hidden = preferences.spectrogram_hidden;
        self.maximize_spectrogram = preferences.maximize_spectrogram;
        self.show_position_profile(preferences.position_profile_shown);
        self.analysis_stopped = preferences.analysis_stopped;
        self.shared.set_correlation_enabled(preferences.metering_shown());
        self.shared
            .set_analysis_enabled(!self.analysis_stopped && !self.spectrogram_hidden);
        self.divider_drag = None;
        self.resize_drag = None;
        true
    }

    /// Polls observational state without fabricating parameter gestures. Recalls discard unfinished numeric drafts.
    fn refresh(&mut self) {
        let benchmark_started = self.editor_render_telemetry.as_ref().map(|_| Instant::now());
        self.sound.refresh();
        let now = Instant::now();
        let rendered = self
            .spectrogram
            .as_ref()
            .map_or(0, spectrogram::Spectrogram::rendered_frame_count);
        self.observe_frame_rate(now, rendered);
        if let Some(notifier) = &self.notifier {
            notifier.notify();
        }
        let benchmark_size = self.editor_render_telemetry.as_ref().map(|_| self.size());
        if let (Some(recorder), Some(started), Some(size)) =
            (&mut self.editor_render_telemetry, benchmark_started, benchmark_size)
        {
            recorder.observe(started, rendered, size);
        }
    }

    /// Samples completed spectrum command encoding, never timer callbacks or physical display presentation.
    fn observe_frame_rate(&mut self, now: Instant, rendered: u64) {
        let window = now.saturating_duration_since(self.frame_rate_started);
        if window >= FRAME_RATE_WINDOW {
            self.refresh_rate = rendered.saturating_sub(self.measured_frames) as f32 / window.as_secs_f32();
            self.measured_frames = rendered;
            self.frame_rate_started = now;
        }
    }

    /// Captures section geometry for a view-only drag after resolving any numeric entry.
    fn start_divider(&mut self, pointer: Point) {
        self.sound.finish_numeric();
        self.sound.end_gesture();
        let size = self.size();
        self.band_height = self.sections(size).band;
        self.divider_drag = Some(GeometryDrag {
            pointer,
            size: Size::new(size.width, self.band_height),
        });
    }

    /// Captures the accepted geometry before requesting a host-owned resize drag.
    fn start_resize(&mut self, pointer: Point) {
        self.sound.finish_numeric();
        self.sound.end_gesture();
        self.resize_drag = Some(GeometryDrag {
            pointer,
            size: self.size(),
        });
    }

    /// Continues captured drags outside their widget bounds. Host acceptance remains authoritative.
    fn move_pointer(&mut self, pointer: Point) {
        if let Some(drag) = &self.divider_drag {
            self.band_height = (drag.size.height + drag.pointer.y - pointer.y).max(layout::MIN_BAND_HEIGHT);
        }
        if let Some(drag) = &self.resize_drag {
            let width = (drag.size.width + pointer.x - drag.pointer.x)
                .round()
                .clamp(layout::minimum_width(self.full_band_open), layout::MAX_SIZE.0);
            let height = (drag.size.height + pointer.y - drag.pointer.y)
                .round()
                .clamp(layout::minimum_height(self.history_shown), layout::MAX_SIZE.1);
            self.binding.request_resize(width as u32, height as u32);
        }
    }

    /// Uses host-accepted logical dimensions, not a locally optimistic resize mirror.
    fn size(&self) -> Size {
        self.window_size
            .as_ref()
            .map_or(Size::new(EDITOR_SIZE.0, EDITOR_SIZE.1), |window| {
                let logical = window.get().logical;
                Size::new(logical.width as f32, logical.height as f32)
            })
    }

    /// Returns the view choices that place the plot in its section.
    const fn plot_layout(&self) -> plot_layout::PlotLayout {
        plot_layout::PlotLayout {
            maximized: self.maximize_spectrogram,
        }
    }

    /// Shows or hides the position profile, which the analysis worker averages only while it shows.
    fn show_position_profile(&mut self, shown: bool) {
        self.position_profile_shown = shown;
        if let Ok(spectrogram) = &self.spectrogram {
            spectrogram.set_position_profile_enabled(shown);
        }
    }

    /// Reports whether a shown display reads the band meters, so the editor requests metering.
    const fn metering_shown(&self) -> bool {
        self.correlation_shown || self.history_shown || self.full_band_open
    }

    /// Resolves view-only section choices against the current host-approved logical size.
    fn sections(&self, size: Size) -> layout::Sections {
        layout::Sections::with_visibility(
            size,
            layout::Visibility {
                toolbar: self.toolbar_shown,
                correlation: self.correlation_shown,
                history: self.history_shown,
                full_band_open: self.full_band_open,
                compact: self.compact_bands,
                hidden: self.spectrogram_hidden,
            },
            self.band_height,
        )
    }

    /// Reads all three visible markers from the same registry used by the host and sliders.
    fn crossovers(&self) -> [f64; 3] {
        rules::ordered_crossovers(&self.parameters)
    }
}

impl Drop for EditorState {
    /// Ends host edits before releasing the analysis worker and GPU identity on the GUI thread.
    fn drop(&mut self) {
        self.sound.end_gesture();
        if let Some(recorder) = &self.editor_render_telemetry {
            // Missing or failed telemetry is reported by the dedicated host, never logged by a plugin callback.
            let _ = recorder.flush();
        }
    }
}

impl iced_program::Program for EditorProgram {
    type State = EditorState;
    type Message = Message;
    type Theme = Theme;
    type Renderer = iced::Renderer;
    type Executor = plugin_shared_ui::executor::Executor;

    fn name() -> &'static str {
        "image_control"
    }

    fn settings(&self) -> iced::Settings {
        iced::Settings {
            fonts: vec![
                theme::ROBOTO.into(),
                theme::ROBOTO_SEMIBOLD.into(),
                theme::ROBOTO_BOLD.into(),
                theme::ROBOTO_MONO.into(),
            ],
            default_font: theme::TEXT,
            default_text_size: theme::LABEL_SIZE.into(),
            vsync: false,
            ..iced::Settings::default()
        }
    }

    fn window(&self) -> Option<iced::window::Settings> {
        Some(iced::window::Settings {
            size: Size::new(EDITOR_SIZE.0, EDITOR_SIZE.1),
            min_size: Some(Size::new(MIN_EDITOR_SIZE.0, MIN_EDITOR_SIZE.1)),
            ..iced::window::Settings::default()
        })
    }

    fn boot(&self) -> (EditorState, Task<Message>) {
        let ProgramContext {
            parameters,
            shared,
            geometry,
            binding,
            window_size,
            notifier,
            closing,
            ..
        } = &self.0;
        notifier.notify();
        let theme = ThemePreference::shared();
        theme.refresh();
        let preferences = parameters.layout.preferences();
        shared.set_correlation_enabled(preferences.metering_shown());
        // The full-band rail and panel meter the final-output peaks whenever the editor shows.
        shared.set_peak_metering_enabled(true);
        let editor_render_telemetry = editor_render_telemetry::Recorder::from_environment();
        let mut spectrogram = spectrogram::Spectrogram::new(Arc::clone(shared));
        if let (Some(recorder), Ok(spectrogram)) = (&editor_render_telemetry, &mut spectrogram) {
            spectrogram.set_frame_telemetry(recorder.frame_samples());
        }
        if let Ok(spectrogram) = &spectrogram {
            let analysis = spectrogram.shutdown_handle();
            closing.register(move || analysis.shutdown());
        }
        shared.set_analysis_enabled(!preferences.analysis_stopped && !preferences.spectrogram_hidden);
        (
            EditorState::new(
                Arc::clone(parameters),
                Arc::clone(shared),
                Rc::clone(binding),
                EditorResources {
                    spectrogram,
                    window_size: Some(window_size.clone()),
                    notifier: Some(notifier.clone()),
                    theme,
                    geometry: Arc::clone(geometry),
                    telemetry: editor_render_telemetry,
                },
            ),
            Task::none(),
        )
    }

    fn update(&self, state: &mut EditorState, message: Message) -> Task<Message> {
        let task = state.update(message);
        self.0.shortcuts.store(state.shortcut_state());
        task
    }
    fn view<'a>(&self, state: &'a EditorState, _: iced::window::Id) -> Element<'a, Message> {
        state.view()
    }
    fn subscription(&self, state: &EditorState) -> Subscription<Message> {
        Subscription::batch([
            refresh::subscription(
                Arc::clone(&state.parameters),
                Arc::clone(&state.shared),
                Arc::clone(&state.theme),
                Arc::clone(&state.geometry),
                state.sound.has_pending_work(),
                state.notifier.clone(),
            ),
            EditorState::subscription(),
        ])
    }
    fn theme(&self, state: &EditorState, _: iced::window::Id) -> Option<Theme> {
        Some(state.theme.current().iced_theme())
    }
    fn scale_factor(&self, state: &EditorState, _: iced::window::Id) -> f32 {
        state.geometry.scale().factor() as f32
    }
    fn title(&self, _: &EditorState, _: iced::window::Id) -> String {
        "ImageControl".into()
    }
}

impl Message {
    /// Reports whether the message continues an edit or drag that began before a restore.
    const fn continues_edit(&self) -> bool {
        match self {
            Self::Control(control) => control.continues_edit(),
            // A drag and the rows of a menu refer to what the project held before.
            Self::Pointer(_) | Self::Menu(_) => true,
            _ => false,
        }
    }

    /// Reports whether a shortcut changes the sound, which dialogs and value entry suppress.
    const fn is_sound_shortcut(&self) -> bool {
        match self {
            Self::Control(control) => control.is_sound_shortcut(),
            Self::SoloHovered => true,
            _ => false,
        }
    }
}

impl plugin_shared_ui::EditorProgram for ImageControl {
    type Message = Message;
    type Program = EditorProgram;

    fn create_program(context: ProgramContext<Self>) -> EditorProgram {
        EditorProgram(context)
    }

    fn claims_key(key: &Key, modifiers: iced::keyboard::Modifiers, state: ShortcutState) -> bool {
        claims_key(key, modifiers, state)
    }

    fn stop_observation(shared: &SharedState) {
        shared.set_correlation_enabled(false);
        shared.set_peak_metering_enabled(false);
        shared.set_analysis_enabled(false);
    }
}

/// Returns whether the editor handles this key press, so the window keeps it from the host.
///
/// It reads the same table as the shortcut subscription,
/// with Tab for focus navigation and Escape while a dialog or overlay can close.
/// Solo needs a hovered band, and sound commands follow their dialog and draft suppression.
/// An open context menu alone takes its keys, and otherwise the keys that open one belong to the editor.
/// Keys that a focused widget captures, such as digits in a numeric field, stay in the editor without a claim.
pub fn claims_key(key: &Key, modifiers: iced::keyboard::Modifiers, state: ShortcutState) -> bool {
    if state.menu_shown {
        return menu_uses_key(key);
    }
    if opens_menu(key, modifiers) {
        return !state.modal_shown;
    }
    match key {
        Key::Named(Named::Tab) => true,
        Key::Named(Named::Escape) => state.modal_shown,
        _ => shortcut_message(key, modifiers).is_some_and(|message| match message {
            Message::SoloHovered => state.band_hovered && state.sound_shortcuts_enabled,
            message => !message.is_sound_shortcut() || state.sound_shortcuts_enabled,
        }),
    }
}

/// Converts real marker gestures to registry-normalized events without a separate crossover slider row.
fn plot_message(event: plot_overlay::PlotEvent) -> Message {
    match event {
        plot_overlay::PlotEvent::Begin(index) => Message::Control(ControlMessage::Begin(
            *CROSSOVER_PARAMETERS.get(index).expect("fixed crossover id"),
        )),
        plot_overlay::PlotEvent::Change(index, frequency) => {
            let id = *CROSSOVER_PARAMETERS.get(index).expect("fixed crossover id");
            let spec = parameter_spec(id).expect("fixed crossover id");
            Message::Control(ControlMessage::Change(id, spec.plain_to_normalized(frequency)))
        }
        plot_overlay::PlotEvent::End => Message::Control(ControlMessage::EndGesture),
        event => Message::Plot(event),
    }
}

/// Routes uncaptured plugin commands, leaving ordinary text-input shortcuts with their focused field.
fn shortcut_event_message(event: &iced::Event) -> Option<Message> {
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    shortcut_message(key, *modifiers)
}

/// Maps a key press to its plugin command, the one table that both handling and host key claims read.
fn shortcut_message(key: &Key, modifiers: iced::keyboard::Modifiers) -> Option<Message> {
    if matches!(key, Key::Named(Named::F1)) {
        return Some(Message::Shortcuts);
    }
    if !modifiers.command()
        && !modifiers.alt()
        && matches!(key, Key::Character(character) if character.eq_ignore_ascii_case("s"))
    {
        return Some(Message::SoloHovered);
    }
    if !modifiers.command() {
        return None;
    }
    let Key::Character(character) = key else {
        return None;
    };
    match character.to_lowercase().as_str() {
        "z" => Some(if modifiers.shift() {
            Message::Control(ControlMessage::Redo)
        } else {
            Message::Control(ControlMessage::Undo)
        }),
        "y" => Some(Message::Control(ControlMessage::Redo)),
        "b" => Some(Message::Control(ControlMessage::Toggle(BYPASS_PARAMETER))),
        "d" => Some(Message::Control(ControlMessage::Toggle(DELTA_PARAMETER))),
        "," => Some(Message::Settings),
        _ => None,
    }
}

/// Closes pointer, keyboard, touch, and interrupted gestures even when a child captured their release.
const fn release_message(event: &iced::Event) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => Some(Message::Pointer(*position)),
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            ..
        }) => Some(Message::CloseSettings),
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { .. })
        | iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left))
        | iced::Event::Touch(iced::touch::Event::FingerPressed { .. }) => Some(Message::Control(ControlMessage::Hold)),
        iced::Event::Keyboard(iced::keyboard::Event::KeyReleased { .. })
        | iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))
        | iced::Event::Touch(iced::touch::Event::FingerLifted { .. } | iced::touch::Event::FingerLost { .. })
        | iced::Event::Window(iced::window::Event::Unfocused) => Some(Message::Control(ControlMessage::EndGesture)),
        _ => None,
    }
}
