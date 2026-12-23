//! Pictures of an editor without a window, for looking at a design by eye while changing it.
//!
//! The pictures are a tool. Tests never compare them.

use std::borrow::Cow;

use iced::advanced::renderer::{Headless, Style};
use iced::futures::executor::block_on;
use iced::runtime::user_interface::{Cache, UserInterface};
use iced::{Element, Event, Size, Theme, mouse, window};
use iced_baseview as iced;

use crate::theme;

/// Offscreen GPU renderer that draws views into pictures.
pub struct SnapshotRenderer(iced::Renderer);

/// Picture of a view.
pub struct Snapshot {
    /// Width and height in pixels.
    pub size: [u32; 2],
    /// Rows of red, green, blue, and alpha bytes from the top.
    pub pixels: Vec<u8>,
}

impl SnapshotRenderer {
    /// Loads the bundled fonts and opens the first GPU adapter, or returns nothing without one.
    #[must_use]
    pub fn new() -> Option<Self> {
        let mut fonts = iced::advanced::graphics::text::font_system().write().ok()?;
        for font in [
            theme::ROBOTO,
            theme::ROBOTO_SEMIBOLD,
            theme::ROBOTO_BOLD,
            theme::ROBOTO_MONO,
        ] {
            fonts.load_font(Cow::Borrowed(font));
        }
        drop(fonts);
        let renderer = <iced::Renderer as Headless>::new(theme::TEXT, theme::LABEL_SIZE.into(), None);
        block_on(renderer).map(Self)
    }

    /// Draws a view at a logical size and scale after the given events and one redraw.
    pub fn draw<Message>(
        &mut self,
        content: Element<'_, Message, Theme, iced::Renderer>,
        theme: &Theme,
        size: Size,
        scale: f32,
        events: &[Event],
    ) -> Snapshot {
        let mut interface = UserInterface::build(content, size, Cache::new(), &mut self.0);
        let redraw = Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
        for event in events.iter().chain([&redraw]) {
            let cursor = match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => mouse::Cursor::Available(*position),
                _ => mouse::Cursor::Unavailable,
            };
            // The messages are dropped, because a picture shows one state.
            let _ = interface.update(
                std::slice::from_ref(event),
                cursor,
                &mut self.0,
                &mut iced::advanced::clipboard::Null,
                &mut Vec::new(),
            );
        }
        let style = Style {
            text_color: theme::palette(theme).text,
        };
        interface.draw(&mut self.0, theme, &style, mouse::Cursor::Unavailable);
        let pixels = Size::new(
            (size.width * scale).round() as u32,
            (size.height * scale).round() as u32,
        );
        Snapshot {
            size: [pixels.width, pixels.height],
            pixels: Headless::screenshot(&mut self.0, pixels, scale, theme::palette(theme).window),
        }
    }
}
