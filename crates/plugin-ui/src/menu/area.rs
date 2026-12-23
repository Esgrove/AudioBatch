//! Element that asks for its context menu.

use iced::advanced::widget::operation::{Focusable, TextInput};
use iced::advanced::widget::{Id, Operation, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector, keyboard, mouse};
use iced_baseview as iced;

use super::opens_menu;

/// Where an element was asked for its menu, in the coordinates of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuOpening {
    /// Corner for the menu.
    pub anchor: Point,
    /// Position of the press, or nothing when a key opened the menu.
    pub press: Option<Point>,
    /// Bounds of the element.
    pub bounds: Rectangle,
}

/// Wraps an element with a context menu of its own.
///
/// An area inside another one answers first, so the menu always belongs to the innermost element under the pointer
/// or with the focus. The area around the whole editor also answers when nothing has the focus.
pub struct MenuArea<'a, Message, Renderer = iced::Renderer> {
    /// Element that the menu belongs to.
    content: Element<'a, Message, Theme, Renderer>,
    /// Builds the message that opens the menu.
    on_open: Box<dyn Fn(MenuOpening) -> Message + 'a>,
    /// Whether this is the area around the whole editor.
    outermost: bool,
}

/// Input state of an area.
#[derive(Clone, Copy, Debug, Default)]
struct AreaState {
    /// Held modifier keys, which tell a Control click on macOS.
    modifiers: keyboard::Modifiers,
}

/// Finds the focused element, and whether it is a text field with a menu key use of its own.
#[derive(Default)]
struct FocusProbe {
    /// Bounds of the focused element.
    focused: Option<Rectangle>,
    /// Bounds of the text fields.
    text_fields: Vec<Rectangle>,
}

impl<'a, Message, Renderer> MenuArea<'a, Message, Renderer> {
    /// Gives an element a menu.
    #[must_use]
    pub fn new(
        content: impl Into<Element<'a, Message, Theme, Renderer>>,
        on_open: impl Fn(MenuOpening) -> Message + 'a,
    ) -> Self {
        Self {
            content: content.into(),
            on_open: Box::new(on_open),
            outermost: false,
        }
    }

    /// Makes this the area around the whole editor, which answers when no other element does.
    #[must_use]
    pub const fn outermost(mut self) -> Self {
        self.outermost = true;
        self
    }
}

impl<Message, Renderer: iced::advanced::Renderer> MenuArea<'_, Message, Renderer> {
    /// Returns the opening that a key press asks for, when the focus is inside the area.
    fn key_opening(
        &mut self,
        tree: &mut tree::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> Option<MenuOpening> {
        let mut probe = FocusProbe::default();
        self.content
            .as_widget_mut()
            .operate(child(tree), layout, renderer, &mut probe);
        let bounds = layout.bounds();
        let anchor = match probe.focused {
            Some(focused) if probe.text_fields.contains(&focused) => return None,
            Some(focused) => Point::new(focused.x, focused.y + focused.height),
            None if self.outermost => cursor.position_over(bounds).unwrap_or_else(|| bounds.center()),
            None => return None,
        };
        Some(MenuOpening {
            anchor,
            press: None,
            bounds,
        })
    }
}

impl<Message, Renderer: iced::advanced::Renderer> Widget<Message, Theme, Renderer> for MenuArea<'_, Message, Renderer> {
    /// Identifies the input state of an area.
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<AreaState>()
    }

    /// Starts without held modifiers.
    fn state(&self) -> tree::State {
        tree::State::new(AreaState::default())
    }

    /// Retains the wrapped element as the only child.
    fn children(&self) -> Vec<tree::Tree> {
        vec![tree::Tree::new(&self.content)]
    }

    /// Keeps the state of the wrapped element across view rebuilds.
    fn diff(&self, tree: &mut tree::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    /// Takes the size of the wrapped element.
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    /// Takes the size hint of the wrapped element.
    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    /// Adds no layout of its own.
    fn layout(&mut self, tree: &mut tree::Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(child(tree), renderer, limits)
    }

    /// Forwards operations, such as Tab traversal.
    fn operate(
        &mut self,
        tree: &mut tree::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(child(tree), layout, renderer, operation);
    }

    /// Offers every event to the wrapped element first, and answers a menu press or key that it left.
    ///
    /// On macOS the element gets a Control click as a right click, so it never starts a drag or a button press.
    fn update(
        &mut self,
        tree: &mut tree::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<AreaState>();
        if let Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) = event {
            state.modifiers = *modifiers;
        }
        let event = as_menu_press(event, state.modifiers);
        self.content.as_widget_mut().update(
            child(tree),
            &event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if shell.is_event_captured() {
            return;
        }
        let opening = match &event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                cursor.position_over(layout.bounds()).map(|press| MenuOpening {
                    anchor: press,
                    press: Some(press),
                    bounds: layout.bounds(),
                })
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modifiers,
                repeat: false,
                ..
            }) if opens_menu(key, *modifiers) => self.key_opening(tree, layout, cursor, renderer),
            _ => None,
        };
        if let Some(opening) = opening {
            shell.publish((self.on_open)(opening));
            shell.capture_event();
        }
    }

    /// Draws the wrapped element.
    fn draw(
        &self,
        tree: &tree::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if let Some(tree) = tree.children.first() {
            self.content
                .as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    }

    /// Takes the pointer of the wrapped element.
    fn mouse_interaction(
        &self,
        tree: &tree::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        tree.children.first().map_or(mouse::Interaction::None, |tree| {
            self.content
                .as_widget()
                .mouse_interaction(tree, layout, cursor, viewport, renderer)
        })
    }

    /// Shows the overlays of the wrapped element, such as its tooltip.
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut tree::Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(child(tree), layout, renderer, viewport, translation)
    }
}

impl Operation for FocusProbe {
    /// Looks at every element of the area.
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    /// Remembers the focused element.
    fn focusable(&mut self, _: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        if state.is_focused() {
            self.focused = Some(bounds);
        }
    }

    /// Remembers the text fields, which report their focus separately.
    fn text_input(&mut self, _: Option<&Id>, bounds: Rectangle, _: &mut dyn TextInput) {
        self.text_fields.push(bounds);
    }
}

impl<'a, Message: 'a, Renderer: iced::advanced::Renderer + 'a> From<MenuArea<'a, Message, Renderer>>
    for Element<'a, Message, Theme, Renderer>
{
    /// Converts for any renderer, including the event-only one of the tests.
    fn from(area: MenuArea<'a, Message, Renderer>) -> Self {
        Self::new(area)
    }
}

/// Turns a Control click on macOS into the right click that it stands for.
fn as_menu_press(event: &Event, modifiers: keyboard::Modifiers) -> Event {
    let is_control_click = cfg!(target_os = "macos")
        && modifiers.control()
        && matches!(event, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
    if is_control_click {
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))
    } else {
        event.clone()
    }
}

/// Returns the state of the wrapped element.
fn child(tree: &mut tree::Tree) -> &mut tree::Tree {
    tree.children.first_mut().expect("a menu area retains its element")
}
