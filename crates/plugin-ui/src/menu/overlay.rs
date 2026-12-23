//! Panels of an open context menu above the whole editor.

use iced::advanced::widget::tree;
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer, text};
use iced::keyboard::key::Named;
use iced::{Border, Color, Element, Event, Length, Point, Rectangle, Size, Theme, alignment, keyboard, mouse, window};
use iced_baseview as iced;

use super::geometry::{ARROW_WIDTH, CHECK_WIDTH, Panel};
use super::{ContextMenu, MenuEvent, MenuItem};
use crate::theme::{self, Palette};

/// Scroll distance of one wheel step.
const WHEEL_STEP: f32 = 24.0;
/// Size of the check mark.
const CHECK_SIZE: f32 = 9.0;
/// Size of the arrow of a submenu.
const ARROW_SIZE: f32 = 14.0;
/// Horizontal inset of a separator line and of the highlight.
const INSET: f32 = 4.0;

/// Shows an open menu and handles all input until it closes.
struct MenuOverlay<'a, Message> {
    /// Menu that is shown.
    menu: &'a ContextMenu<Message>,
    /// Wraps the choice or the dismissal.
    message: fn(MenuEvent<Message>) -> Message,
}

/// One open panel.
#[derive(Clone, Debug)]
struct Level {
    /// Place of the panel.
    panel: Panel,
    /// Highlighted row.
    highlighted: Option<usize>,
    /// Scroll distance of a panel that is taller than the window.
    scroll: f32,
}

/// Panels and input of the menu that was opened last.
#[derive(Debug, Default)]
struct MenuState {
    /// Number of the opening that the panels belong to.
    opening: Option<u64>,
    /// Window size that the panels are placed in.
    window: Size,
    /// Open panels, each opened from the highlighted row of the one before it.
    levels: Vec<Level>,
    /// Whether a press started on a panel, so a release chooses a row.
    pressed: bool,
}

/// What an event did to the menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Reaction {
    /// Nothing visible.
    None,
    /// Another highlight, panel, or scroll distance.
    Redraw,
    /// The highlighted command of the last panel was chosen.
    Choose,
    /// The menu closes.
    Dismiss,
}

impl<Message, Renderer> Widget<Message, Theme, Renderer> for MenuOverlay<'_, Message>
where
    Message: Clone,
    Renderer: text::Renderer<Font = iced::Font>,
{
    /// Identifies the panels of the menu.
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<MenuState>()
    }

    /// Starts without panels, which the first layout places.
    fn state(&self) -> tree::State {
        tree::State::new(MenuState::default())
    }

    /// Covers the whole editor.
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    /// Covers the whole editor and places the panels in it.
    fn layout(&mut self, tree: &mut tree::Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        let size = limits.max();
        tree.state.downcast_mut::<MenuState>().prepare(self.menu, size);
        layout::Node::new(size)
    }

    /// Keeps all pointer and key presses from the editor below.
    /// A window that loses the focus closes the menu.
    fn update(
        &mut self,
        tree: &mut tree::Tree,
        event: &Event,
        _: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<MenuState>();
        let reaction = match event {
            Event::Mouse(event) => {
                shell.capture_event();
                state.point(self.menu, event, cursor.position())
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) => {
                shell.capture_event();
                state.press_key(self.menu, key)
            }
            Event::Window(window::Event::Unfocused) => Reaction::Dismiss,
            _ => Reaction::None,
        };
        match reaction {
            Reaction::None => {}
            Reaction::Redraw => shell.request_redraw(),
            Reaction::Choose => {
                if let Some(message) = state.highlighted_message(self.menu) {
                    shell.publish((self.message)(MenuEvent::Chosen(message.clone())));
                }
            }
            Reaction::Dismiss => shell.publish((self.message)(MenuEvent::Dismissed)),
        }
    }

    /// Draws every panel in its own layer, so it covers the plots and the panels before it.
    fn draw(
        &self,
        tree: &tree::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<MenuState>();
        let colors = theme::palette(theme);
        for (depth, level) in state.levels.iter().enumerate() {
            let items = state.items(self.menu, depth);
            renderer.with_layer(level.panel.bounds, |renderer| {
                draw_panel(renderer, colors, level, items);
            });
        }
    }

    /// Shows the plain pointer, so the controls below never see it over them.
    fn mouse_interaction(
        &self,
        _: &tree::Tree,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        mouse::Interaction::Idle
    }
}

impl Level {
    /// Opens a panel without a highlighted row.
    const fn new(panel: Panel) -> Self {
        Self {
            panel,
            highlighted: None,
            scroll: 0.0,
        }
    }
}

impl MenuState {
    /// Places the panels for a menu that is new or whose window changed.
    fn prepare<Message>(&mut self, menu: &ContextMenu<Message>, window: Size) {
        if self.opening == Some(menu.opening) && self.window == window {
            return;
        }
        self.opening = Some(menu.opening);
        self.window = window;
        self.levels = vec![Level::new(Panel::first(menu.items(), menu.anchor, window))];
        self.pressed = false;
    }

    /// Returns the rows of an open panel.
    fn items<'a, Message>(&self, menu: &'a ContextMenu<Message>, depth: usize) -> &'a [MenuItem<Message>] {
        self.levels.iter().take(depth).fold(menu.items(), |items, level| {
            match level.highlighted.and_then(|index| items.get(index)) {
                Some(MenuItem::Submenu { items, .. }) => items,
                _ => &[],
            }
        })
    }

    /// Returns the innermost panel under a position.
    fn depth_at(&self, position: Point) -> Option<usize> {
        self.levels
            .iter()
            .rposition(|level| level.panel.bounds.contains(position))
    }

    /// Highlights a row, and closes the panels that another row opened.
    fn highlight(&mut self, depth: usize, row: Option<usize>) -> Reaction {
        let Some(level) = self.levels.get_mut(depth) else {
            return Reaction::None;
        };
        if level.highlighted == row {
            return Reaction::None;
        }
        level.highlighted = row;
        if let Some(row) = row {
            level.scroll = level.panel.revealing_scroll(row, level.scroll);
        }
        self.levels.truncate(depth + 1);
        Reaction::Redraw
    }

    /// Opens the submenu of the highlighted row of the last panel.
    fn open_submenu<Message>(&mut self, menu: &ContextMenu<Message>) -> Reaction {
        let depth = self.levels.len();
        let items = self.items(menu, depth);
        let row = self
            .levels
            .last()
            .and_then(|level| level.panel.row(level.highlighted?, level.scroll));
        match row {
            Some(row) if !items.is_empty() => {
                self.levels.push(Level::new(Panel::submenu(items, row, self.window)));
                Reaction::Redraw
            }
            _ => Reaction::None,
        }
    }

    /// Highlights the row under the pointer and opens its submenu.
    /// Outside every panel, the last highlight stays.
    fn hover<Message>(&mut self, menu: &ContextMenu<Message>, position: Point) -> Reaction {
        let Some(depth) = self.depth_at(position) else {
            return Reaction::None;
        };
        let items = self.items(menu, depth);
        let row = self
            .levels
            .get(depth)
            .and_then(|level| level.panel.row_at(position, level.scroll))
            .filter(|&index| items.get(index).is_some_and(MenuItem::is_selectable));
        let reaction = self.highlight(depth, row);
        if reaction == Reaction::Redraw {
            self.open_submenu(menu);
        }
        reaction
    }

    /// Highlights the next selectable row of the last panel in a direction, starting again at the other end.
    fn step<Message>(&mut self, menu: &ContextMenu<Message>, forwards: bool) -> Reaction {
        let depth = self.levels.len().saturating_sub(1);
        let items = self.items(menu, depth);
        let count = items.len();
        let start = self.levels.get(depth).and_then(|level| level.highlighted);
        let row = (1..=count)
            .map(|step| match (start, forwards) {
                (Some(start), true) => (start + step) % count,
                (Some(start), false) => (start + count - step) % count,
                (None, true) => step - 1,
                (None, false) => count - step,
            })
            .find(|&index| items.get(index).is_some_and(MenuItem::is_selectable));
        self.highlight(depth, row)
    }

    /// Forgets the highlight of the last panel and steps from outside it, to its first or last selectable row.
    fn step_from_end<Message>(&mut self, menu: &ContextMenu<Message>, forwards: bool) -> Reaction {
        if let Some(level) = self.levels.last_mut() {
            level.highlighted = None;
        }
        self.step(menu, forwards);
        Reaction::Redraw
    }

    /// Opens the highlighted submenu with its first row highlighted, or chooses the highlighted command.
    fn activate<Message>(&mut self, menu: &ContextMenu<Message>) -> Reaction {
        if self.highlighted_message(menu).is_some() {
            return Reaction::Choose;
        }
        self.enter_submenu(menu)
    }

    /// Opens the highlighted submenu with its first row highlighted.
    fn enter_submenu<Message>(&mut self, menu: &ContextMenu<Message>) -> Reaction {
        let reaction = self.open_submenu(menu);
        if reaction == Reaction::Redraw {
            self.step(menu, true);
        }
        reaction
    }

    /// Closes the last panel, or keeps the first one.
    fn leave_submenu(&mut self) -> Reaction {
        if self.levels.len() < 2 {
            return Reaction::None;
        }
        self.levels.pop();
        Reaction::Redraw
    }

    /// Handles a key press like a native menu.
    fn press_key<Message>(&mut self, menu: &ContextMenu<Message>, key: &keyboard::Key) -> Reaction {
        let keyboard::Key::Named(key) = key else {
            return Reaction::None;
        };
        // A submenu that the pointer opened has no highlight yet, so the arrows still move in the panel before it.
        if matches!(key, Named::ArrowUp | Named::ArrowDown | Named::Enter | Named::Space)
            && self.levels.len() > 1
            && self.levels.last().is_some_and(|level| level.highlighted.is_none())
        {
            self.levels.pop();
        }
        match key {
            Named::ArrowDown => self.step(menu, true),
            Named::ArrowUp => self.step(menu, false),
            Named::Home => self.step_from_end(menu, true),
            Named::End => self.step_from_end(menu, false),
            Named::ArrowRight if self.levels.last().is_some_and(|level| level.highlighted.is_none()) => {
                self.step(menu, true)
            }
            Named::ArrowRight => self.enter_submenu(menu),
            Named::ArrowLeft => self.leave_submenu(),
            Named::Enter | Named::Space => self.activate(menu),
            Named::Escape if self.levels.len() > 1 => self.leave_submenu(),
            Named::Escape => Reaction::Dismiss,
            _ => Reaction::None,
        }
    }

    /// Handles a pointer event at a position, which is absent outside the window.
    fn point<Message>(
        &mut self,
        menu: &ContextMenu<Message>,
        event: &mouse::Event,
        position: Option<Point>,
    ) -> Reaction {
        let depth = position.and_then(|position| self.depth_at(position));
        match event {
            mouse::Event::CursorMoved { .. } => position.map_or(Reaction::None, |position| self.hover(menu, position)),
            mouse::Event::ButtonPressed(button) => {
                if depth.is_none() {
                    return Reaction::Dismiss;
                }
                self.pressed = *button == mouse::Button::Left;
                position.map_or(Reaction::None, |position| self.hover(menu, position))
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) if std::mem::take(&mut self.pressed) => {
                let Some((position, depth)) = position.zip(depth) else {
                    return Reaction::None;
                };
                let row = self
                    .levels
                    .get(depth)
                    .and_then(|level| level.panel.row_at(position, level.scroll));
                let highlighted = self.levels.get(depth).and_then(|level| level.highlighted);
                let is_last = depth + 1 == self.levels.len();
                if is_last && row.is_some() && row == highlighted && self.highlighted_message(menu).is_some() {
                    Reaction::Choose
                } else {
                    Reaction::None
                }
            }
            mouse::Event::WheelScrolled { delta } => {
                let distance = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y * WHEEL_STEP,
                    mouse::ScrollDelta::Pixels { y, .. } => *y,
                };
                let Some(level) = depth.and_then(|depth| {
                    self.levels.truncate(depth + 1);
                    self.levels.last_mut()
                }) else {
                    return Reaction::None;
                };
                level.scroll = level.panel.limited_scroll(level.scroll - distance);
                Reaction::Redraw
            }
            _ => Reaction::None,
        }
    }

    /// Returns the message of the highlighted command in the last panel.
    fn highlighted_message<'a, Message>(&self, menu: &'a ContextMenu<Message>) -> Option<&'a Message> {
        let level = self.levels.last()?;
        match self.items(menu, self.levels.len() - 1).get(level.highlighted?)? {
            MenuItem::Action {
                enabled: true, message, ..
            } => Some(message),
            _ => None,
        }
    }
}

/// Shows an open menu above the editor. It belongs last in the stack of the editor's layers.
#[must_use]
pub fn context_menu<Message, Renderer>(
    menu: &ContextMenu<Message>,
    message: fn(MenuEvent<Message>) -> Message,
) -> Element<'_, Message, Theme, Renderer>
where
    Message: Clone,
    Renderer: text::Renderer<Font = iced::Font>,
{
    Element::new(MenuOverlay { menu, message })
}

/// Draws the surface and the visible rows of one panel.
fn draw_panel<Message, Renderer: text::Renderer<Font = iced::Font>>(
    renderer: &mut Renderer,
    colors: &Palette,
    level: &Level,
    items: &[MenuItem<Message>],
) {
    fill(
        renderer,
        level.panel.bounds,
        colors.panel,
        Border {
            color: colors.control,
            width: 1.0,
            radius: theme::CONTROL_RADIUS.into(),
        },
    );
    for (index, item) in items.iter().enumerate() {
        let Some(row) = level.panel.row(index, level.scroll) else {
            continue;
        };
        if row.intersects(&level.panel.bounds) {
            draw_row(
                renderer,
                colors,
                item,
                row,
                level.panel.bounds,
                level.highlighted == Some(index),
            );
        }
    }
}

/// Draws one row with its check mark or arrow.
fn draw_row<Message, Renderer: text::Renderer<Font = iced::Font>>(
    renderer: &mut Renderer,
    colors: &Palette,
    item: &MenuItem<Message>,
    row: Rectangle,
    clip: Rectangle,
    highlighted: bool,
) {
    let inner = Rectangle {
        x: row.x + INSET,
        width: 2.0_f32.mul_add(-INSET, row.width),
        ..row
    };
    if matches!(item, MenuItem::Separator) {
        let line = Rectangle {
            y: (row.center_y() - 0.5).round(),
            height: 1.0,
            ..inner
        };
        fill(renderer, line, colors.control, Border::default());
        return;
    }
    if highlighted {
        fill(
            renderer,
            inner,
            colors.accent,
            Border::default().rounded(theme::FIELD_RADIUS),
        );
    }
    let color = match (item, highlighted) {
        (MenuItem::Title(_), _) => colors.text_secondary,
        (_, true) => colors.on_accent,
        _ if item.is_selectable() => colors.text,
        _ => colors.muted,
    };
    let mut write = |content: String, font, size, x| {
        renderer.fill_text(
            text::Text {
                content,
                bounds: Size::new(row.width, row.height),
                size: iced::Pixels(size),
                line_height: text::LineHeight::Relative(theme::LINE_HEIGHT),
                font,
                align_x: text::Alignment::Left,
                align_y: alignment::Vertical::Center,
                shaping: text::Shaping::Basic,
                wrapping: text::Wrapping::None,
            },
            Point::new(x, row.center_y()),
            color,
            clip,
        );
    };
    let label_x = row.x + CHECK_WIDTH;
    match item {
        MenuItem::Separator => {}
        MenuItem::Title(label) => write(label.clone(), theme::SEMIBOLD, theme::LABEL_SIZE, label_x),
        MenuItem::Action { label, checked, .. } => {
            write(label.clone(), theme::TEXT, theme::LABEL_SIZE, label_x);
            if *checked {
                let mark = Renderer::CHECKMARK_ICON.to_string();
                write(mark, Renderer::ICON_FONT, CHECK_SIZE, row.x + 10.0);
            }
        }
        MenuItem::Submenu { label, .. } => {
            write(label.clone(), theme::TEXT, theme::LABEL_SIZE, label_x);
            let arrow_x = row.x + row.width - ARROW_WIDTH + 10.0;
            write("\u{203a}".to_owned(), theme::TEXT, ARROW_SIZE, arrow_x);
        }
    }
}

/// Fills a rectangle with one color.
fn fill<Renderer: iced::advanced::Renderer>(renderer: &mut Renderer, bounds: Rectangle, color: Color, border: Border) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border,
            ..renderer::Quad::default()
        },
        color,
    );
}

#[cfg(test)]
mod tests {
    use iced::keyboard::key::Named::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, End, Enter, Escape, Home};
    use iced::keyboard::{Key, Location, Modifiers, key};
    use iced::widget::Space;

    use super::super::{MenuArea, MenuOpening};
    use super::*;
    use crate::controls::parameter_slider;
    use crate::sound_editor::ControlMessage;
    use crate::test_schema::{GAIN, SCHEMA};
    use crate::test_support::{Driver, EventRenderer};

    /// Messages of an editor with one menu.
    #[derive(Clone, Debug, PartialEq)]
    enum Message {
        Reset,
        Edit,
        Dark,
        Light,
        Menu(Box<MenuEvent<Self>>),
        Open(&'static str, MenuOpening),
        Control,
    }

    /// Builds a menu with a command, a disabled command, a submenu, and a last command.
    fn menu() -> ContextMenu<Message> {
        ContextMenu::new(
            vec![
                MenuItem::action("Reset to default", Message::Reset),
                MenuItem::Action {
                    label: "Not now".to_owned(),
                    enabled: false,
                    checked: false,
                    message: Message::Control,
                },
                MenuItem::Separator,
                MenuItem::Submenu {
                    label: "Theme".to_owned(),
                    enabled: true,
                    items: vec![
                        MenuItem::action("Dark", Message::Dark),
                        MenuItem::action("Light", Message::Light),
                    ],
                },
                MenuItem::action("Edit value", Message::Edit),
            ],
            Point::new(10.0, 10.0),
        )
        .expect("menu with rows")
    }

    /// Shows the menu with the production overlay.
    fn driver() -> Driver<Message> {
        let menu: &'static ContextMenu<Message> = Box::leak(Box::new(menu()));
        Driver::new(context_menu::<_, EventRenderer>(menu, |event| {
            Message::Menu(Box::new(event))
        }))
    }

    /// Returns a press of a named key.
    fn key_press(named: Named, modifiers: Modifiers) -> Event {
        let key = Key::Named(named);
        Event::Keyboard(keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    /// Sends named keys and returns what they did.
    fn press(driver: &mut Driver<Message>, keys: &[Named]) -> Vec<Message> {
        keys.iter()
            .flat_map(|&key| driver.send(key_press(key, Modifiers::empty()), mouse::Cursor::Unavailable))
            .collect()
    }

    /// Returns the message of a chosen command.
    fn chosen(message: Message) -> [Message; 1] {
        [Message::Menu(Box::new(MenuEvent::Chosen(message)))]
    }

    /// Returns the message of a menu that closed.
    fn dismissed() -> [Message; 1] {
        [Message::Menu(Box::new(MenuEvent::Dismissed))]
    }

    /// The arrow keys skip rows that cannot be chosen, open and close submenus, and start again at the ends.
    #[test]
    fn keys_choose_like_a_native_menu() {
        assert_eq!(press(&mut driver(), &[ArrowDown, Enter]), chosen(Message::Reset));
        assert_eq!(press(&mut driver(), &[ArrowUp, Enter]), chosen(Message::Edit));
        assert_eq!(
            press(&mut driver(), &[ArrowDown, ArrowDown, ArrowRight, ArrowDown, Enter]),
            chosen(Message::Light)
        );
        assert_eq!(
            press(&mut driver(), &[ArrowDown, ArrowDown, Enter, ArrowUp, Enter]),
            chosen(Message::Light)
        );
        assert_eq!(
            press(
                &mut driver(),
                &[ArrowDown, ArrowDown, ArrowRight, ArrowLeft, ArrowDown, Enter]
            ),
            chosen(Message::Edit)
        );
        assert_eq!(press(&mut driver(), &[End, ArrowDown, Enter]), chosen(Message::Reset));
        assert_eq!(press(&mut driver(), &[End, Home, Enter]), chosen(Message::Reset));
        let mut nested = driver();
        assert_eq!(press(&mut nested, &[ArrowDown, ArrowDown, ArrowRight, Escape]), []);
        assert_eq!(press(&mut nested, &[Escape]), dismissed());
    }

    /// The pointer opens a submenu by moving over its row, and only a press and release on a command chooses it.
    #[test]
    fn the_pointer_chooses_rows_and_closes_the_menu_outside() {
        let mut driver = driver();
        let at = |x, y| mouse::Cursor::Available(Point::new(x, y));
        let moved = |x, y| {
            Event::Mouse(mouse::Event::CursorMoved {
                position: Point::new(x, y),
            })
        };
        let released = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        // Rows start at 14, 38, 62 for the separator, 71, and 95.
        assert_eq!(
            driver.send(released, at(40.0, 26.0)),
            [],
            "no press on the menu came before"
        );
        assert_eq!(driver.click(Point::new(40.0, 50.0)), [], "the row is disabled");
        driver.send(moved(40.0, 83.0), at(40.0, 83.0));
        let panel = Panel::first(menu().items(), Point::new(10.0, 10.0), Size::new(400.0, 160.0));
        let light = Point::new(panel.bounds.x + panel.bounds.width + 30.0, 71.0 + 24.0 + 12.0);
        driver.send(moved(light.x, light.y), mouse::Cursor::Available(light));
        assert_eq!(driver.click(light), chosen(Message::Light));
        assert_eq!(driver.click(Point::new(40.0, 26.0)), chosen(Message::Reset));
        assert_eq!(driver.click(Point::new(390.0, 150.0)), dismissed());
        let unfocused = Event::Window(window::Event::Unfocused);
        assert_eq!(driver.send(unfocused, mouse::Cursor::Unavailable), dismissed());
    }

    /// Builds a slider with its own menu inside the area around the whole editor.
    fn areas() -> Driver<Message> {
        let slider: Element<'static, ControlMessage, Theme, EventRenderer> =
            parameter_slider(SCHEMA.parameter(GAIN).expect("gain"), 0.5, 26.0).into();
        let slider = MenuArea::new(slider.map(|_| Message::Control), |opening| {
            Message::Open("slider", opening)
        });
        let editor = iced::widget::Column::new()
            .push(slider)
            .push(Space::new().width(400.0).height(100.0));
        Driver::new(
            MenuArea::new(editor, |opening| Message::Open("editor", opening))
                .outermost()
                .into(),
        )
    }

    /// Returns the element that answered and where its menu opens.
    fn opened(messages: &[Message]) -> Option<(&'static str, Point)> {
        match messages {
            [Message::Open(element, opening)] => Some((*element, opening.anchor)),
            _ => None,
        }
    }

    /// A right click asks the innermost element under the pointer.
    #[test]
    fn a_right_click_opens_the_innermost_menu() {
        let mut areas = areas();
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
        for (element, point) in [("slider", Point::new(50.0, 10.0)), ("editor", Point::new(50.0, 90.0))] {
            let messages = areas.send(press.clone(), mouse::Cursor::Available(point));
            assert_eq!(opened(&messages), Some((element, point)));
        }
    }

    /// A menu key asks the focused element, and the editor when nothing has the focus.
    #[test]
    fn the_menu_key_opens_the_menu_of_the_focused_element() {
        let mut areas = areas();
        let menu_key = || key_press(Named::F10, Modifiers::SHIFT);
        let cursor = mouse::Cursor::Available(Point::new(50.0, 90.0));
        assert_eq!(
            opened(&areas.send(menu_key(), cursor)),
            Some(("editor", Point::new(50.0, 90.0)))
        );
        areas.operate(Box::new(iced::advanced::widget::operation::focusable::focus_next()));
        assert_eq!(
            opened(&areas.send(menu_key(), cursor)),
            Some(("slider", Point::new(0.0, 26.0)))
        );
        assert_eq!(areas.send(key_press(Named::F10, Modifiers::empty()), cursor), []);
    }

    /// A Control click opens the menu on macOS without pressing the slider, and stays an ordinary click elsewhere.
    #[test]
    fn a_control_click_is_a_menu_press_only_on_macos() {
        let mut areas = areas();
        let point = Point::new(50.0, 10.0);
        let cursor = mouse::Cursor::Available(point);
        areas.send(
            Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::CTRL)),
            cursor,
        );
        let messages = areas.send(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), cursor);
        let expected = cfg!(target_os = "macos").then_some(("slider", point));
        assert_eq!(opened(&messages), expected);
    }
}
