//! Footer of the Settings callouts with the version of a plugin, which a click copies.

use std::time::{Duration, Instant};

use iced::advanced::{Clipboard, Layout, Shell, Widget, clipboard, layout, renderer, text, widget::tree};
use iced::{Element, Event, Font, Length, Rectangle, Size, Theme, mouse, window};
use iced_baseview as iced;

use super::hint;
use crate::drawing::{LineStyle, draw_line};
use crate::theme;

/// Height of the line.
const HEIGHT: f32 = 16.0;
/// Time the confirmation stays after a click.
const CONFIRMATION: Duration = Duration::from_millis(1500);

/// One line of secondary text that a click copies together with the name of the plugin.
struct BuildInfo {
    /// Shown line.
    text: String,
    /// Copied line.
    copied_text: String,
}

/// Pointer and confirmation state, which survives rebuilding the view.
#[derive(Default)]
struct BuildInfoState {
    /// Whether the button went down on the line and is still held.
    pressed: bool,
    /// Time of the last copy, while its confirmation shows.
    copied: Option<Instant>,
}

impl<Message, Renderer: text::Renderer<Font = Font>> Widget<Message, Theme, Renderer> for BuildInfo {
    /// Identifies the retained state.
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<BuildInfoState>()
    }

    /// Starts without a confirmation.
    fn state(&self) -> tree::State {
        tree::State::new(BuildInfoState::default())
    }

    /// Takes the width of the settings and the height of one line.
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(HEIGHT))
    }

    /// Fills the width.
    fn layout(&mut self, _: &mut tree::Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, HEIGHT)
    }

    /// Copies the line when a click ends on it, and ends the confirmation in time.
    fn update(
        &mut self,
        tree: &mut tree::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<BuildInfoState>();
        let is_over = cursor.is_over(layout.bounds());
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if is_over => {
                state.pressed = true;
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if std::mem::take(&mut state.pressed) && is_over =>
            {
                clipboard.write(clipboard::Kind::Standard, self.copied_text.clone());
                state.copied = Some(Instant::now());
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                if let Some(end) = state.copied.map(|copied| copied + CONFIRMATION) {
                    if *now < end {
                        shell.request_redraw_at(end);
                    } else {
                        state.copied = None;
                    }
                }
            }
            _ => {}
        }
    }

    /// Draws the line in secondary text, brighter under the pointer to show that it can be clicked.
    fn draw(
        &self,
        tree: &tree::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let is_confirming = tree.state.downcast_ref::<BuildInfoState>().copied.is_some();
        let palette = theme::palette(theme);
        let style = LineStyle {
            font: theme::TEXT,
            size: theme::LABEL_SIZE,
            color: if is_confirming || cursor.is_over(layout.bounds()) {
                palette.text
            } else {
                palette.text_secondary
            },
            alignment: text::Alignment::Left,
        };
        let line = if is_confirming { "Copied" } else { &self.text };
        draw_line(renderer, line.into(), layout.bounds(), style, viewport);
    }

    /// Shows the hand over the line.
    fn mouse_interaction(
        &self,
        _: &tree::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }
}

impl BuildInfo {
    /// Joins the version, build date, and commit into one line, such as "Version 1.0.0 · 2026-12-19 · 1a2b3c4d".
    /// The build script records the UTC time as "YYYY-MM-DD_HH:MM:SS", and the footer shows only its date.
    fn new(name: &str, version: &str, build_time: &str, commit: &str) -> Self {
        let build_date = build_time.split_once('_').map_or(build_time, |(date, _)| date);
        let text = format!("Version {version} · {build_date} · {commit}");
        let copied_text = format!("{name} {text}");
        Self { text, copied_text }
    }
}

/// Shows the version, the build date, and the commit of a plugin as the footer of its Settings.
/// A click copies them with the name of the plugin.
#[must_use]
pub fn build_info_row<Message: 'static>(
    name: &str,
    version: &str,
    build_time: &str,
    commit: &str,
) -> Element<'static, Message> {
    hint(
        Element::new(BuildInfo::new(name, version, build_time, commit)),
        "Copy the version, build date, and commit, such as for a bug report.",
        iced::widget::tooltip::Position::Top,
    )
}

#[cfg(test)]
mod tests {
    use iced::Point;

    use super::*;
    use crate::test_support::EventRenderer;

    /// Clipboard that keeps the text instead of replacing the one of the system.
    #[derive(Default)]
    struct ClipboardText(Option<String>);

    impl Clipboard for ClipboardText {
        fn read(&self, _: clipboard::Kind) -> Option<String> {
            self.0.clone()
        }

        fn write(&mut self, _: clipboard::Kind, contents: String) {
            self.0 = Some(contents);
        }
    }

    /// A build time without its separator is shown whole.
    #[test]
    fn the_line_has_the_version_date_and_commit() {
        let info = BuildInfo::new("MS Control RS", "1.0.0", "2026-12-19_10:11:12", "1a2b3c4d");
        assert_eq!(info.text, "Version 1.0.0 · 2026-12-19 · 1a2b3c4d");
        assert_eq!(BuildInfo::new("", "1", "unknown", "x").text, "Version 1 · unknown · x");
    }

    /// Only a click that starts and ends on the line copies it, and the confirmation goes after its time.
    #[test]
    fn a_click_copies_the_line_and_confirms_it() {
        let mut info = BuildInfo::new("MS Control RS", "1.0.0", "2026-12-19_10:11:12", "1a2b3c4d");
        let widget: &mut dyn Widget<(), Theme, EventRenderer> = &mut info;
        let mut tree = tree::Tree::new(&*widget);
        let limits = layout::Limits::new(Size::ZERO, Size::new(300.0, 40.0));
        let node = widget.layout(&mut tree, &EventRenderer, &limits);
        let mut clipboard = ClipboardText::default();
        let mut send = |tree: &mut tree::Tree, event: Event, y: f32| {
            let mut messages = Vec::new();
            widget.update(
                tree,
                &event,
                Layout::new(&node),
                mouse::Cursor::Available(Point::new(20.0, y)),
                &EventRenderer,
                &mut clipboard,
                &mut Shell::new(&mut messages),
                &Rectangle::with_size(Size::new(300.0, 40.0)),
            );
            clipboard.0.clone()
        };
        let press = || Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let release = || Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let copied = |tree: &tree::Tree| tree.state.downcast_ref::<BuildInfoState>().copied;
        for (pressed_at, released_at) in [(8.0, 30.0), (30.0, 8.0)] {
            send(&mut tree, press(), pressed_at);
            assert_eq!(send(&mut tree, release(), released_at), None);
        }
        send(&mut tree, press(), 8.0);
        assert_eq!(
            send(&mut tree, release(), 8.0).as_deref(),
            Some("MS Control RS Version 1.0.0 · 2026-12-19 · 1a2b3c4d")
        );
        let started = copied(&tree).expect("confirmation");
        let redraw = |time| Event::Window(window::Event::RedrawRequested(time));
        send(&mut tree, redraw(started + CONFIRMATION / 2), 8.0);
        assert!(copied(&tree).is_some());
        send(&mut tree, redraw(started + CONFIRMATION), 8.0);
        assert!(copied(&tree).is_none());
    }
}
