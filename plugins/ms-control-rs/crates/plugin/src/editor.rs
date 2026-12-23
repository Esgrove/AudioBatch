//! The Iced program of the editor window, which shows the name of the plugin on the shared theme.

use std::sync::Arc;
use std::time::Instant;

use iced::keyboard::{Key, Modifiers};
use iced::{Element, Length, Size, Subscription, Task, Theme};
use iced_baseview as iced;
use iced_widget::{container, text};
use ms_control_dsp::SharedState;
use plugin_shared_framework::EditorGeometry;
use plugin_shared_ui::theme::{self, ColorRole};
use plugin_shared_ui::theme_preference::{THEME_POLL_INTERVAL, ThemePreference};
use plugin_shared_ui::{ProgramContext, ShortcutState};

use crate::plugin::{EDITOR_SIZES, MsControl};

/// The program that Iced boots in the window of an instance.
pub struct EditorProgram(ProgramContext<MsControl>);

/// State of an open editor.
pub struct EditorState {
    /// Theme that every editor of the plugins shares.
    theme: Arc<ThemePreference>,
    /// Editor scale of the instance.
    geometry: Arc<EditorGeometry>,
    /// When the theme was last read from its file.
    theme_read: Instant,
}

/// Events of the editor.
#[derive(Clone, Copy, Debug)]
pub enum Message {
    /// The window polls for changes from outside the editor.
    Refresh,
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
        self.0.notifier.notify();
        let theme = ThemePreference::shared();
        theme.refresh();
        let state = EditorState {
            theme,
            geometry: Arc::clone(&self.0.geometry),
            theme_read: Instant::now(),
        };
        (state, Task::none())
    }

    fn update(&self, state: &mut EditorState, message: Message) -> Task<Message> {
        match message {
            Message::Refresh => {
                if state.theme_read.elapsed() >= THEME_POLL_INTERVAL {
                    state.theme_read = Instant::now();
                    state.theme.refresh();
                }
                self.0.notifier.notify();
            }
        }
        Task::none()
    }

    fn view<'a>(&self, _state: &'a EditorState, _window: iced::window::Id) -> Element<'a, Message> {
        let title = text("MS Control")
            .font(theme::BOLD)
            .size(theme::TITLE_SIZE)
            .line_height(theme::LINE_HEIGHT)
            .style(theme::colored(ColorRole::TextStrong));
        container(title).center(Length::Fill).style(theme::background).into()
    }

    fn subscription(&self, _state: &EditorState) -> Subscription<Message> {
        iced::poll_events().map(|()| Message::Refresh)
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

impl plugin_shared_ui::EditorProgram for MsControl {
    type Message = Message;
    type Program = EditorProgram;

    fn create_program(context: ProgramContext<Self>) -> EditorProgram {
        EditorProgram(context)
    }

    /// The editor has no shortcuts, so every key reaches the host.
    fn claims_key(_key: &Key, _modifiers: Modifiers, _state: ShortcutState) -> bool {
        false
    }

    fn stop_observation(shared: &SharedState) {
        shared.set_metering_enabled(false);
        shared.set_scope_enabled(false);
    }
}
