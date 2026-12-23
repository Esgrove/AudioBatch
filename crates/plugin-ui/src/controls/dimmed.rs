//! Element that fades while its control has no effect.

use iced::advanced::widget::{Operation, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector, mouse};
use iced_baseview as iced;

use crate::drawing::fill;
use crate::theme::{self, ColorRole};

/// Opacity of a control that has no effect.
pub const DIMMED_OPACITY: f32 = 0.4;

/// Wraps an element that fades while it has no effect.
///
/// The element stays usable, so a value can be set before it matters.
/// It is covered by a veil of the surface behind it, which over a plain surface looks the same as a lower opacity.
pub struct Dimmed<'a, Message, Renderer = iced::Renderer> {
    /// Element that fades.
    content: Element<'a, Message, Theme, Renderer>,
    /// Whether the veil covers the element.
    active: bool,
    /// Color of the surface behind the element.
    surface: ColorRole,
}

impl<'a, Message, Renderer> Dimmed<'a, Message, Renderer> {
    /// Fades an element on a panel while it is dimmed.
    /// The wrapper stays in the view either way, so the element keeps its focus when the state changes.
    #[must_use]
    pub fn new(content: impl Into<Element<'a, Message, Theme, Renderer>>, dimmed: bool) -> Self {
        Self {
            content: content.into(),
            active: dimmed,
            surface: ColorRole::Panel,
        }
    }

    /// Replaces the color of the surface behind the element.
    #[must_use]
    pub const fn surface(mut self, surface: ColorRole) -> Self {
        self.surface = surface;
        self
    }
}

impl<Message, Renderer: iced::advanced::Renderer> Widget<Message, Theme, Renderer> for Dimmed<'_, Message, Renderer> {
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

    /// Forwards every event, because a dimmed element stays usable.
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
    }

    /// Draws the wrapped element, and the veil over it while it is dimmed.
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
        if let Some(clip) = layout.bounds().intersection(viewport).filter(|_| self.active) {
            // A layer of its own covers text and plots, which are drawn after the fills of their layer.
            renderer.with_layer(clip, |renderer| {
                let surface = theme::palette(theme).color(self.surface);
                fill(renderer, clip, surface.scale_alpha(1.0 - DIMMED_OPACITY));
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

    /// Shows the overlays of the wrapped element, such as its tooltip, at their full strength.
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

impl<'a, Message: 'a, Renderer: iced::advanced::Renderer + 'a> From<Dimmed<'a, Message, Renderer>>
    for Element<'a, Message, Theme, Renderer>
{
    /// Converts for any renderer, including the event-only one of the tests.
    fn from(dimmed: Dimmed<'a, Message, Renderer>) -> Self {
        Self::new(dimmed)
    }
}

/// Returns the state of the wrapped element.
fn child(tree: &mut tree::Tree) -> &mut tree::Tree {
    tree.children.first_mut().expect("a dimmed element retains its content")
}

#[cfg(test)]
mod tests {
    use iced::Point;
    use iced::advanced::widget::operation::focusable;
    use iced::widget::{Column, text_input};

    use super::*;
    use crate::controls::control_input;
    use crate::test_support::{Driver, EventRenderer};

    /// Button above a text field, faded or not.
    fn content(dimmed: bool) -> Element<'static, &'static str, Theme, EventRenderer> {
        let field = text_input("", "").id("field").on_input(|_| "typed");
        let button = control_input(
            iced::widget::Space::new(),
            100.0,
            Some("pressed"),
            false,
            ColorRole::Accent,
        );
        Dimmed::new(Column::new().push(button).push(field), dimmed).into()
    }

    /// A dimmed control still works, and dimming it or not leaves its focus alone.
    #[test]
    fn a_dimmed_control_stays_usable_and_keeps_its_focus() {
        let mut driver = Driver::new(content(false));
        driver.operate(Box::new(focusable::focus("field".into())));
        assert!(driver.focused("field"));
        for dimmed in [true, false] {
            driver.rebuild(content(dimmed));
            assert!(driver.focused("field"));
        }
        driver.rebuild(content(true));
        assert_eq!(driver.click(Point::new(20.0, 12.0)), ["pressed"]);
    }
}
