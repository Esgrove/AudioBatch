//! Focus target of the whole scope card, whose Left and Right keys step through the displays.

use iced::advanced::widget::operation::Focusable;
use iced::advanced::widget::{Id, Operation, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, overlay, renderer};
use iced::keyboard::key::Named;
use iced::{Border, Color, Element, Event, Length, Rectangle, Size, Theme, Vector, keyboard, mouse};
use iced_baseview as iced;
use plugin_shared_ui::theme;

/// Focus id of the card.
pub const SCOPE_ID: &str = "scope";

/// Opacity of the outline that marks the keyboard focus.
const FOCUS_ALPHA: f32 = 0.55;

/// Messages of the two arrow keys.
#[derive(Clone, Debug)]
pub struct StepMessages<Message> {
    /// Message of the Left key.
    pub left: Option<Message>,
    /// Message of the Right key.
    pub right: Option<Message>,
}

/// Wraps an element that takes the focus as a whole, and handles the arrow keys that no focused control in it used.
pub struct StepArea<'a, Message, Renderer = iced::Renderer> {
    /// Element inside the area.
    content: Element<'a, Message, Theme, Renderer>,
    /// Messages of the arrow keys.
    messages: StepMessages<Message>,
}

/// Focus of an area.
#[derive(Clone, Copy, Debug, Default)]
struct AreaFocus {
    /// Whether the area itself has the focus.
    focused: bool,
    /// Whether the focus came from the keyboard, which draws an outline.
    from_keyboard: bool,
}

/// Finds out whether an element inside an area has the focus.
#[derive(Default)]
struct FocusProbe {
    /// Whether any element has the focus.
    found: bool,
}

impl<'a, Message, Renderer> StepArea<'a, Message, Renderer> {
    /// Makes an element a focus target with two keys.
    pub fn new(content: impl Into<Element<'a, Message, Theme, Renderer>>, messages: StepMessages<Message>) -> Self {
        Self {
            content: content.into(),
            messages,
        }
    }
}

impl<Message: Clone, Renderer: iced::advanced::Renderer> Widget<Message, Theme, Renderer>
    for StepArea<'_, Message, Renderer>
{
    /// Identifies the focus of an area.
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<AreaFocus>()
    }

    /// Starts without the focus.
    fn state(&self) -> tree::State {
        tree::State::new(AreaFocus::default())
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

    /// Adds no layout of its own.
    fn layout(&mut self, tree: &mut tree::Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(child(tree), renderer, limits)
    }

    /// Offers the area to Tab traversal before the controls inside it.
    fn operate(
        &mut self,
        tree: &mut tree::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.focusable(
            Some(&Id::new(SCOPE_ID)),
            layout.bounds(),
            tree.state.downcast_mut::<AreaFocus>(),
        );
        self.content
            .as_widget_mut()
            .operate(child(tree), layout, renderer, operation);
    }

    /// Offers every event to the wrapped element first.
    /// A press that no control used takes the focus, and the arrow keys work while the focus is anywhere inside.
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
        self.content
            .as_widget_mut()
            .update(child(tree), event, layout, cursor, renderer, clipboard, shell, viewport);
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                let focus = tree.state.downcast_mut::<AreaFocus>();
                let focused = !shell.is_event_captured() && cursor.is_over(layout.bounds());
                if focus.focused || focused {
                    shell.request_redraw();
                }
                *focus = AreaFocus {
                    focused,
                    from_keyboard: false,
                };
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
                if modifiers.is_empty() && !shell.is_event_captured() =>
            {
                let message = match key {
                    keyboard::Key::Named(Named::ArrowLeft) => self.messages.left.clone(),
                    keyboard::Key::Named(Named::ArrowRight) => self.messages.right.clone(),
                    _ => None,
                };
                if let Some(message) = message
                    && self.contains_focus(tree, layout, renderer)
                {
                    shell.publish(message);
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }

    /// Draws the wrapped element, and an outline over it while the keyboard focus is on the area itself.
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
        let focus = tree.state.downcast_ref::<AreaFocus>();
        if focus.focused && focus.from_keyboard {
            renderer.with_layer(*viewport, |renderer| {
                let outline = renderer::Quad {
                    bounds: layout.bounds(),
                    border: Border {
                        color: theme::palette(theme).text_secondary.scale_alpha(FOCUS_ALPHA),
                        width: 1.0,
                        radius: theme::PANEL_RADIUS.into(),
                    },
                    ..renderer::Quad::default()
                };
                renderer.fill_quad(outline, Color::TRANSPARENT);
            });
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

    /// Shows the overlays of the wrapped element, such as its tooltips.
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

impl<Message: Clone, Renderer: iced::advanced::Renderer> StepArea<'_, Message, Renderer> {
    /// Returns whether the area or an element inside it has the focus.
    fn contains_focus(&mut self, tree: &mut tree::Tree, layout: Layout<'_>, renderer: &Renderer) -> bool {
        let mut probe = FocusProbe::default();
        self.operate(tree, layout, renderer, &mut probe);
        probe.found
    }
}

impl Focusable for AreaFocus {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        *self = Self {
            focused: true,
            from_keyboard: true,
        };
    }

    fn unfocus(&mut self) {
        *self = Self::default();
    }
}

impl Operation for FocusProbe {
    /// Looks at every element of the area.
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    /// Remembers that an element has the focus.
    fn focusable(&mut self, _: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
        self.found |= state.is_focused();
    }
}

impl<'a, Message, Renderer> From<StepArea<'a, Message, Renderer>> for Element<'a, Message, Theme, Renderer>
where
    Message: Clone + 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    /// Converts for any renderer, including the event-only one of the tests.
    fn from(area: StepArea<'a, Message, Renderer>) -> Self {
        Self::new(area)
    }
}

/// Returns the state of the wrapped element.
fn child(tree: &mut tree::Tree) -> &mut tree::Tree {
    tree.children.first_mut().expect("an area retains its element")
}

#[cfg(test)]
mod tests {
    use iced::advanced::widget::operation::focusable;
    use iced::widget::{Row, Space};
    use iced::{Point, keyboard::Key};
    use plugin_shared_ui::controls::{Chrome, Direction, Symbol};
    use plugin_shared_ui::test_support::{Driver, EventRenderer};

    use super::*;

    /// Messages of an event that the area leaves alone.
    const NOTHING: [TestMessage; 0] = [];

    /// Message of a test.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum TestMessage {
        /// The Left key.
        Left,
        /// The Right key.
        Right,
        /// The button inside the area.
        Button,
    }

    /// Creates an area of 122 by 40 with a focusable button at its left.
    fn area() -> Driver<TestMessage> {
        let button = Chrome::new(
            Symbol::Arrow(Direction::Left),
            Size::new(22.0, 40.0),
            Some(TestMessage::Button),
            false,
        );
        let content = Row::new().push(button).push(Space::new().width(100.0).height(40.0));
        let messages = StepMessages {
            left: Some(TestMessage::Left),
            right: Some(TestMessage::Right),
        };
        let element: Element<'static, TestMessage, Theme, EventRenderer> = StepArea::new(content, messages).into();
        Driver::new(Row::new().push(element).push(Space::new().width(50.0)).into())
    }

    /// Presses a key without a pointer.
    fn press(driver: &mut Driver<TestMessage>, named: Named, modifiers: keyboard::Modifiers) -> Vec<TestMessage> {
        let key = Key::Named(named);
        driver.send(
            Event::Keyboard(keyboard::Event::KeyPressed {
                modified_key: key.clone(),
                key,
                physical_key: keyboard::key::Physical::Unidentified(keyboard::key::NativeCode::Unidentified),
                location: keyboard::Location::Standard,
                modifiers,
                text: None,
                repeat: false,
            }),
            mouse::Cursor::Unavailable,
        )
    }

    /// The arrow keys belong to the area only while the focus is inside it.
    #[test]
    fn arrow_keys_step_while_the_focus_is_inside() {
        let mut driver = area();
        let none = keyboard::Modifiers::empty();
        assert_eq!(press(&mut driver, Named::ArrowLeft, none), NOTHING);
        assert_eq!(driver.click(Point::new(80.0, 20.0)), NOTHING);
        assert!(driver.focused(SCOPE_ID));
        assert_eq!(press(&mut driver, Named::ArrowLeft, none), [TestMessage::Left]);
        assert_eq!(press(&mut driver, Named::ArrowRight, none), [TestMessage::Right]);
        assert_eq!(
            press(&mut driver, Named::ArrowRight, keyboard::Modifiers::SHIFT),
            NOTHING
        );
        assert_eq!(press(&mut driver, Named::ArrowUp, none), NOTHING);
        assert_eq!(driver.click(Point::new(150.0, 20.0)), NOTHING);
        assert!(!driver.focused(SCOPE_ID));
        assert_eq!(press(&mut driver, Named::ArrowLeft, none), NOTHING);
    }

    /// A focused control inside the area keeps the focus and leaves the arrow keys to the area.
    #[test]
    fn a_control_inside_leaves_the_arrow_keys() {
        let mut driver = area();
        let none = keyboard::Modifiers::empty();
        assert_eq!(driver.click(Point::new(10.0, 20.0)), [TestMessage::Button]);
        assert!(!driver.focused(SCOPE_ID));
        assert_eq!(press(&mut driver, Named::ArrowRight, none), [TestMessage::Right]);
        assert_eq!(press(&mut driver, Named::Space, none), [TestMessage::Button]);
    }

    /// Tab reaches the area before the controls inside it.
    #[test]
    fn tab_reaches_the_area_first() {
        let mut driver = area();
        driver.operate(Box::new(focusable::focus_next::<()>()));
        assert!(driver.focused(SCOPE_ID));
        driver.operate(Box::new(focusable::focus_next::<()>()));
        assert!(driver.focused("arrow"));
    }
}
