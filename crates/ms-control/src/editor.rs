//! The Iced editor of the window: its state, its messages, and its connection to the host's window.
//!
//! The parameters and the saved editor choices stay the only owners of their values.
//! The editor reads them when it builds its view and keeps only what belongs to an open window.

use std::rc::Rc;
use std::sync::Arc;

use iced::keyboard::{Key, Modifiers};
use iced::{Element, Size, Subscription, Task, Theme};
use iced_baseview as iced;
use ms_control_dsp::{SharedState, StripParameters};
use plugin_shared_framework::{EditorBinding, EditorGeometry, EditorScale, HostMenuAction, MeterRange};
use plugin_shared_ui::controls::ChannelAction;
use plugin_shared_ui::interface::InterfaceChange;
use plugin_shared_ui::menu::{ContextMenu, MenuEvent, MenuOpening};
use plugin_shared_ui::refresh::{self, RefreshSource};
use plugin_shared_ui::sound_editor::{ControlMessage, EditRules, SoundEditor};
use plugin_shared_ui::theme;
use plugin_shared_ui::theme_preference::ThemePreference;
use plugin_shared_ui::{ProgramContext, ShortcutState};

mod cards;
mod choices;
mod effects;
mod hints;
mod layout;
#[cfg(test)]
mod menu_tests;
mod menus;
mod meters;
mod observation;
mod scope;
mod settings;
mod shortcuts;
#[cfg(test)]
mod snapshots;
#[cfg(test)]
mod tests;
mod view;
#[cfg(test)]
mod view_tests;

use crate::editor_preferences::EditorPreferences;
use crate::params::{DELTA_PARAMETER, LISTEN_CHOICES, LISTEN_PARAMETER, Parameters, strip_parameters};
use crate::plugin::{EDITOR_SIZES, MsControl};
use effects::ControlEffects;
use layout::ContentLayout;
use menus::MenuTarget;
use meters::OutputMeterFeed;
use observation::Observation;
use scope::{Scope, ScopeMessage};

/// Choice of Listen that plays the plain output.
const LISTEN_STEREO: usize = 0;
/// Choice of Listen that plays what the Delta switch plays.
/// Hosts and saved projects can hold it, and the editor shows it as Stereo with Delta lit.
const LISTEN_DELTA: usize = LISTEN_CHOICES.len() - 1;
/// Largest difference between two lengths that count as the same,
/// because a window has whole native units and its content often has not.
const SAME_LENGTH: f64 = 1.0;

/// The program that Iced boots in the window of an instance.
pub struct EditorProgram(ProgramContext<MsControl>);

/// State of an open editor.
pub struct EditorState {
    /// Gestures, value entry, comparison, and presets of the sound.
    sound: SoundEditor<Parameters, FreeRules>,
    /// Sound parameters, editing history, and saved editor choices.
    parameters: Arc<Parameters>,
    /// Channel layout and measurements of the processor.
    shared: Arc<SharedState>,
    /// Host adapter for window requests and changes outside the sound.
    binding: Rc<dyn EditorBinding>,
    /// Theme that every editor of the plugins shares.
    theme: Arc<ThemePreference>,
    /// Accepted size, limits, and scale of the window.
    geometry: Arc<EditorGeometry>,
    /// Reads the content size of the window.
    window_size: Box<dyn Fn() -> Size>,
    /// Wakes the polls of the window, absent in tests without one.
    notifier: Option<iced::PollSubNotifier>,
    /// Output readings that the meters draw.
    meters: OutputMeterFeed,
    /// Stereo scope of the output.
    scope: Scope,
    /// Why the user guide could not be opened the last time.
    guide_error: Option<String>,
    /// Open menu.
    menu: Option<ContextMenu<Message>>,
}

/// Parts of an editor that belong to its window.
struct EditorResources {
    /// Theme that every editor of the plugins shares.
    theme: Arc<ThemePreference>,
    /// Accepted size, limits, and scale of the window.
    geometry: Arc<EditorGeometry>,
    /// Reads the content size of the window.
    window_size: Box<dyn Fn() -> Size>,
    /// Wakes the polls of the window.
    notifier: Option<iced::PollSubNotifier>,
}

/// Rules of an editor whose controls take every value as it is.
struct FreeRules;

/// Events of the editor. They name parameters by id and never carry objects of the host.
#[derive(Clone, Debug)]
pub enum Message {
    /// Edits the sound through a shared control.
    Control(ControlMessage),
    /// Runs a command of the keyboard, which dialogs and value entry can suppress.
    Shortcut(Box<Self>),
    /// Moves the focus to the next control, or to the previous one.
    FocusNext(bool),
    /// Turns Delta on or off.
    Delta,
    /// Opens or closes Settings.
    Settings,
    /// Opens the user guide.
    UserGuide,
    /// Closes Settings or the presets.
    CloseDialog,
    /// Changes a setting of the editor itself.
    Interface(InterfaceChange),
    /// Runs a command of the stereo scope.
    Scope(ScopeMessage),
    /// Opens the context menu of an element.
    OpenMenu(MenuTarget, MenuOpening),
    /// Ends the open menu.
    Menu(Box<MenuEvent<Self>>),
    /// Runs a command that the host added to a menu.
    HostMenu(HostMenuAction),
    /// Restarts the held peaks of the meters.
    ResetPeakHold,
    /// Something changed outside the editor, or its own work needs a look.
    Refresh,
    /// The window has another size.
    Resize,
    /// Keeps a press inside a callout from closing it.
    Ignore,
}

impl iced_program::Program for EditorProgram {
    type State = EditorState;
    type Message = Message;
    type Theme = Theme;
    type Renderer = iced::Renderer;
    type Executor = plugin_shared_ui::executor::Executor;

    fn name() -> &'static str {
        "ms_control"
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
        let size = |dimensions: plugin_shared_framework::EditorDimensions| {
            Size::new(dimensions.width as f32, dimensions.height as f32)
        };
        Some(iced::window::Settings {
            size: size(EDITOR_SIZES.default),
            min_size: Some(size(EDITOR_SIZES.minimum)),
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
            ..
        } = &self.0;
        notifier.notify();
        let theme = ThemePreference::shared();
        theme.refresh();
        shared.set_metering_enabled(true);
        let window_size = window_size.clone();
        let state = EditorState::new(
            Arc::clone(parameters),
            Arc::clone(shared),
            Rc::clone(binding),
            EditorResources {
                theme,
                geometry: Arc::clone(geometry),
                window_size: Box::new(move || {
                    let size = window_size.get().logical;
                    Size::new(size.width as f32, size.height as f32)
                }),
                notifier: Some(notifier.clone()),
            },
        );
        (state, Task::none())
    }

    fn update(&self, state: &mut EditorState, message: Message) -> Task<Message> {
        let task = state.update(message);
        self.0.shortcuts.store(state.shortcut_state());
        task
    }

    fn view<'a>(&self, state: &'a EditorState, _window: iced::window::Id) -> Element<'a, Message> {
        state.view()
    }

    fn subscription(&self, state: &EditorState) -> Subscription<Message> {
        state.subscription()
    }

    fn theme(&self, state: &EditorState, _window: iced::window::Id) -> Option<Theme> {
        Some(state.theme.current().iced_theme())
    }

    fn scale_factor(&self, state: &EditorState, _window: iced::window::Id) -> f32 {
        state.geometry.scale().factor() as f32
    }

    fn title(&self, _state: &EditorState, _window: iced::window::Id) -> String {
        "MS Control".into()
    }
}

impl EditorState {
    /// Builds an editor without a native window.
    #[cfg(test)]
    fn without_window(
        parameters: Arc<Parameters>,
        shared: Arc<SharedState>,
        geometry: Arc<EditorGeometry>,
        binding: Rc<dyn EditorBinding>,
        window_size: Box<dyn Fn() -> Size>,
    ) -> Self {
        let resources = EditorResources {
            theme: Arc::new(ThemePreference::in_memory()),
            geometry,
            window_size,
            notifier: None,
        };
        Self::new(parameters, shared, binding, resources)
    }

    /// Starts from the saved choices, with no pending edit.
    fn new(
        parameters: Arc<Parameters>,
        shared: Arc<SharedState>,
        binding: Rc<dyn EditorBinding>,
        resources: EditorResources,
    ) -> Self {
        let EditorResources {
            theme,
            geometry,
            window_size,
            notifier,
        } = resources;
        let mut state = Self {
            sound: SoundEditor::new(Arc::clone(&parameters), Rc::clone(&binding), FreeRules),
            meters: OutputMeterFeed::new(parameters.editor.snapshot().meter_range, Arc::clone(&shared)),
            parameters,
            shared,
            binding,
            theme,
            geometry,
            window_size,
            notifier,
            scope: Scope::default(),
            guide_error: None,
            menu: None,
        };
        state.follow_scope();
        state
    }

    /// Applies one event, and then gives the scope the work that the result asks for.
    fn update(&mut self, message: Message) -> Task<Message> {
        if self.synchronize_restore() && message.continues_edit() {
            return Task::none();
        }
        let task = self.apply(message);
        self.synchronize_restore();
        self.finish_hidden_entry();
        self.follow_scope();
        task
    }

    /// Applies one event.
    fn apply(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Control(ControlMessage::Toggle(id) | ControlMessage::Reset(id))
                if band_channel_action(id).is_some() && self.shared.layout().has_mono_input() =>
            {
                return Task::none();
            }
            Message::Control(control) => self.sound.update(control),
            Message::Shortcut(command) => {
                if !command.is_sound_shortcut() || self.sound.sound_shortcuts_enabled() {
                    return self.apply(*command);
                }
            }
            Message::FocusNext(backwards) => return self.focus_next(backwards),
            Message::Delta => self.toggle_delta(),
            Message::Settings => self.toggle_settings(),
            Message::UserGuide => self.open_user_guide(),
            Message::CloseDialog => self.close_dialog(),
            Message::Interface(change) => self.change_interface(change),
            Message::Scope(message) => self.update_scope(message),
            Message::OpenMenu(target, opening) => self.open_menu(target, opening),
            Message::Menu(event) => return self.finish_menu(*event),
            Message::HostMenu(action) => {
                self.binding.invoke_host_menu(action);
            }
            Message::ResetPeakHold => self.meters.reset_hold(),
            Message::Refresh => {
                self.sound.refresh();
                if let Some(notifier) = &self.notifier {
                    notifier.notify();
                }
            }
            Message::Resize => self.sound.interrupt(),
            Message::Ignore => {}
        }
        Task::none()
    }

    /// Drops work from before a restored project, and takes over its editor choices.
    fn synchronize_restore(&mut self) -> bool {
        if !self.sound.synchronize_restore() {
            return false;
        }
        self.discard_menu();
        self.restore_window();
        self.meters.set_range(self.preferences().meter_range);
        true
    }

    /// Turns Delta on, or off together with the choice of Listen that plays the same, as one undo step.
    fn toggle_delta(&mut self) {
        let (is_on, listens) = (self.is_on(DELTA_PARAMETER), self.listen() == LISTEN_DELTA);
        if !is_on && !listens {
            self.sound.toggle_parameter(DELTA_PARAMETER);
            return;
        }
        let changed = [(DELTA_PARAMETER, is_on), (LISTEN_PARAMETER, listens)];
        self.sound
            .begin_group(changed.into_iter().filter_map(|(id, changes)| changes.then_some(id)));
        self.sound.change_group(|_| 0.0);
        self.sound.end_gesture();
    }

    /// Opens or closes Settings after finishing any other edit.
    fn toggle_settings(&mut self) {
        if self.sound.settings_shown {
            self.sound.settings_shown = false;
        } else if !self.sound.presets.shown && self.sound.prepare_command().is_some() {
            self.sound.settings_shown = true;
        }
    }

    /// Opens the user guide, or shows in Settings why that failed.
    fn open_user_guide(&mut self) {
        self.guide_error = crate::USER_GUIDE.open().err();
        self.sound.settings_shown |= self.guide_error.is_some();
    }

    /// Closes the callout over the controls.
    const fn close_dialog(&mut self) {
        if self.sound.presets.shown {
            self.sound.presets.shown = false;
            self.sound.presets.confirmation = None;
        } else {
            self.sound.settings_shown = false;
        }
    }

    /// Finishes a value entry, and then moves the focus. The controls behind Settings take none.
    fn focus_next(&mut self, backwards: bool) -> Task<Message> {
        if self.sound.settings_shown && !self.sound.presets.shown {
            return Task::none();
        }
        self.sound.commit_before_traversal();
        if backwards {
            iced::widget::operation::focus_previous()
        } else {
            iced::widget::operation::focus_next()
        }
    }

    /// Applies one setting of the editor itself, which is no step of the undo history.
    fn change_interface(&self, change: InterfaceChange) {
        match change {
            // A failed write still applies the theme to this process, so there is nothing to report.
            InterfaceChange::Theme(theme) => drop(self.theme.select(theme)),
            InterfaceChange::Scale(scale) => self.set_scale(scale),
            InterfaceChange::MeterBottom(level) => {
                self.set_meter_range(self.preferences().meter_range.with_bottom(level));
            }
            InterfaceChange::MeterTop(level) => self.set_meter_range(self.preferences().meter_range.with_top(level)),
        }
    }

    /// Stores and shows the levels at the two ends of the peak meters.
    fn set_meter_range(&self, range: MeterRange) {
        self.edit_preferences(|preferences| preferences.meter_range = range);
        self.meters.set_range(range);
    }

    /// Stores the editor scale, which the window follows with a resize that keeps the content size.
    fn set_scale(&self, scale: EditorScale) {
        if self.geometry.scale() != scale {
            self.geometry.set_scale(scale);
            self.binding.mark_dirty();
        }
    }

    /// Returns the saved editor choices.
    fn preferences(&self) -> EditorPreferences {
        self.parameters.editor.snapshot()
    }

    /// Changes the saved editor choices, and tells the host when that changed its project.
    fn edit_preferences(&self, edit: impl FnOnce(&mut EditorPreferences)) {
        let before = self.preferences();
        let mut preferences = before;
        edit(&mut preferences);
        if preferences != before && self.parameters.editor.publish(preferences) {
            self.binding.mark_dirty();
        }
    }

    /// Asks the host for the window size of a restored project.
    /// Nothing else resizes the window, so opening the scope works in a host that declines other sizes.
    fn restore_window(&self) {
        let saved = self.geometry.snapshot();
        let window = self.size();
        let differs = |saved: f64, shown: f32| (saved - f64::from(shown)).abs() >= SAME_LENGTH;
        if differs(saved.width, window.width) || differs(saved.height, window.height) {
            self.binding.request_exact_resize(saved);
        }
    }

    /// Applies the open value entry when the scope takes the place of its control.
    fn finish_hidden_entry(&mut self) {
        if self.content_layout().controls.is_none() {
            self.sound.finish_numeric();
        }
    }

    /// Returns the content size of the window that the host accepted.
    fn size(&self) -> Size {
        (self.window_size)()
    }

    /// Places the content in the window. A window below the smallest size shows a part of the content.
    fn content_layout(&self) -> ContentLayout {
        let size = self.size();
        let smallest = EDITOR_SIZES.minimum;
        ContentLayout::new(
            Size::new(
                size.width.max(smallest.width as f32),
                size.height.max(smallest.height as f32),
            ),
            self.strip().band_count,
            self.preferences().scope.open_placement(),
        )
    }

    /// Returns the plain values of the controls.
    fn strip(&self) -> StripParameters {
        strip_parameters(&self.parameters.values())
    }

    /// Returns which controls have an effect now.
    fn effects(&self) -> ControlEffects {
        ControlEffects::new(self.shared.layout(), &self.strip())
    }

    /// Returns the index of the choice of Listen.
    fn listen(&self) -> usize {
        self.sound.plain(LISTEN_PARAMETER).round() as usize
    }

    /// Returns whether a switch is on.
    fn is_on(&self, id: u32) -> bool {
        self.sound.normalized(id) >= 0.5
    }

    /// Returns the state that decides which keys the editor claims from the host.
    const fn shortcut_state(&self) -> ShortcutState {
        ShortcutState {
            sound_shortcuts_enabled: self.sound.sound_shortcuts_enabled(),
            modal_shown: self.sound.modal_shown(),
            band_hovered: false,
            menu_shown: self.menu.is_some(),
        }
    }

    /// Subscribes to changes from outside, the keyboard, and the size of the window.
    fn subscription(&self) -> Subscription<Message> {
        let parameters = Arc::clone(&self.parameters);
        let shared = Arc::clone(&self.shared);
        let theme = Arc::clone(&self.theme);
        let geometry = Arc::clone(&self.geometry);
        let changes = refresh::subscription(
            RefreshSource {
                instance: Arc::as_ptr(&self.parameters) as usize,
                theme: Arc::clone(&self.theme),
                pending_work: self.sound.has_pending_work(),
                notifier: self.notifier.clone(),
            },
            move || Observation::read(&parameters, &shared, &theme, &geometry),
            Message::Refresh,
        );
        Subscription::batch([changes, shortcuts::subscription()])
    }
}

impl EditRules for FreeRules {}

impl Message {
    /// Returns whether the message continues an edit that began before a restore.
    const fn continues_edit(&self) -> bool {
        match self {
            Self::Control(control) => control.continues_edit(),
            // The rows of the menu described what the project held before.
            Self::Menu(_) => true,
            _ => false,
        }
    }

    /// Returns whether a shortcut changes the sound, which dialogs and value entry suppress.
    const fn is_sound_shortcut(&self) -> bool {
        match self {
            Self::Control(control) => control.is_sound_shortcut(),
            Self::Delta => true,
            _ => false,
        }
    }
}

impl plugin_shared_ui::EditorProgram for MsControl {
    type Message = Message;
    type Program = EditorProgram;

    fn create_program(context: ProgramContext<Self>) -> EditorProgram {
        EditorProgram(context)
    }

    fn claims_key(key: &Key, modifiers: Modifiers, state: ShortcutState) -> bool {
        shortcuts::claims_key(key, modifiers, state)
    }

    fn stop_observation(shared: &SharedState) {
        shared.set_metering_enabled(false);
        shared.set_scope_enabled(false);
    }
}

/// Identifies band switches without treating the global input controls as stereo-only.
fn band_channel_action(id: u32) -> Option<ChannelAction> {
    crate::params::BAND_PARAMETERS.into_iter().find_map(|band| {
        [band.swap, band.invert_left, band.invert_right]
            .into_iter()
            .zip(ChannelAction::ALL)
            .find_map(|(switch, action)| (id == switch).then_some(action))
    })
}
