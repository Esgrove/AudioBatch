//! Native slider interruption and modal background barriers preserve Iced's production widget behavior.

use iced::advanced::widget::{Id, Operation, operation::Focusable, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer};
use iced::widget::slider::{self, Slider};
use iced::{Element, Event, Length, Pixels, Rectangle, Size, Theme, Vector, keyboard, mouse};
use iced_baseview as iced;

use crate::theme;

#[cfg(test)]
#[path = "slider_tests.rs"]
mod tests;

/// Native slider that releases its drag when the embedded window loses focus.
///
/// Native layout, pointer hit testing, keyboard increments, wheel steps, drawing, and operations remain authoritative.
pub struct FocusSafeSlider<'a, Value, Message> {
    child: Slider<'a, Value, Message>,
    id: Option<Id>,
    on_release: Option<Message>,
    on_numeric: Option<Message>,
}

/// Retains the entire ordinary background without exposing its controls to modal input dispatch.
struct ModalBackground<'a, Message, Renderer: iced::advanced::Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    blocked: bool,
}

/// Retains only adapter input state. The native child remains authoritative for values, defaults, and dragging.
#[derive(Default)]
struct SliderInteraction {
    modifiers: keyboard::Modifiers,
    last_click: Option<iced::advanced::mouse::Click>,
    reset_pending: bool,
    focused: bool,
    keyboard_focus: bool,
    window_inactive: bool,
}

/// Selects native event adaptations without reading or mirroring the slider's private state.
#[derive(Default)]
struct SliderDispatch {
    ignored: bool,
    modifiers: Option<keyboard::Modifiers>,
    finish_reset: bool,
    interrupt: bool,
    numeric: bool,
}

impl<'a, Value: Copy + From<u8> + PartialOrd, Message: Clone> FocusSafeSlider<'a, Value, Message> {
    /// Adopts a fully configured native slider without introducing another value or gesture model.
    #[must_use]
    pub const fn new(child: Slider<'a, Value, Message>) -> Self {
        Self {
            child,
            id: None,
            on_release: None,
            on_numeric: None,
        }
    }

    /// Exposes an ordinary native-operation focus target without replacing the slider's input state.
    /// The slider then takes the arrow keys only while it has the focus.
    #[must_use]
    pub fn id(mut self, id: impl Into<Id>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Gives native drag releases and synthesized default resets the same gesture completion message.
    #[must_use]
    pub fn on_release(mut self, message: Message) -> Self {
        self.child = self.child.on_release(message.clone());
        self.on_release = Some(message);
        self
    }

    /// Keeps the compact and expanded production builders' native height customization available.
    #[must_use]
    pub fn height(mut self, height: impl Into<Pixels>) -> Self {
        self.child = self.child.height(height);
        self
    }

    /// Publishes a message that opens the exact value entry on Enter or Space.
    #[must_use]
    pub fn on_numeric(mut self, message: Message) -> Self {
        self.on_numeric = Some(message);
        self
    }

    /// Keeps the compact production builder's native slider styling available.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme, slider::Status) -> slider::Style + 'a) -> Self {
        self.child = self.child.style(style);
        self
    }
}

impl<'a, Value, Message: Clone, Renderer: iced::advanced::Renderer> Widget<Message, Theme, Renderer>
    for FocusSafeSlider<'a, Value, Message>
where
    Slider<'a, Value, Message>: Widget<Message, Theme, Renderer>,
{
    /// Separates adapter focus and click tracking from the native child's private drag state.
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<SliderInteraction>()
    }

    /// Retains adapter bookkeeping without copying private native slider fields.
    fn state(&self) -> tree::State {
        tree::State::new(SliderInteraction::default())
    }

    /// Leaves native value and drag state in one unchanged child tree.
    fn children(&self) -> Vec<tree::Tree> {
        vec![tree::Tree::new(&self.child as &dyn Widget<Message, Theme, Renderer>)]
    }

    /// Preserves both native interaction and adapter focus through ordinary view rebuilds.
    fn diff(&self, tree: &mut tree::Tree) {
        tree.diff_children(&[&self.child as &dyn Widget<Message, Theme, Renderer>]);
        if self.id.is_none() {
            tree.state.downcast_mut::<SliderInteraction>().unfocus();
        }
    }

    /// Preserves the native slider's size request.
    fn size(&self) -> Size<Length> {
        Widget::<Message, Theme, Renderer>::size(&self.child)
    }

    /// Preserves the native slider's size hints.
    fn size_hint(&self) -> Size<Length> {
        Widget::<Message, Theme, Renderer>::size_hint(&self.child)
    }

    /// Returns the native slider bounds without inserting another layout node.
    fn layout(&mut self, tree: &mut tree::Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.child.layout(child_tree(tree), renderer, limits)
    }

    /// Preserves native widget operations instead of replacing the slider with a custom interaction model.
    fn operate(
        &mut self,
        tree: &mut tree::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(id) = &self.id {
            operation.focusable(
                Some(id),
                layout.bounds(),
                tree.state.downcast_mut::<SliderInteraction>(),
            );
        }
        self.child.operate(child_tree(tree), layout, renderer, operation);
    }

    /// Adapts ordinary wheel and double-click reset into native modifier-driven paths, restoring modifiers afterwards.
    /// Keyboard focus routes native arrow increments without requiring the pointer to remain over the rail,
    /// and a slider that could have the focus leaves the keys alone while another control has it.
    /// Deactivation releases native dragging and clears missed modifier releases.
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
        let state = tree.state.downcast_mut::<SliderInteraction>();
        let focus_before = (state.focused, state.keyboard_focus, state.window_inactive);
        let dispatch = state.prepare(
            event,
            cursor,
            layout.bounds(),
            self.id.is_some(),
            self.on_release.is_some(),
            self.on_numeric.is_some(),
        );
        if focus_before != (state.focused, state.keyboard_focus, state.window_inactive) {
            shell.request_redraw();
        }
        if dispatch.ignored {
            return;
        }
        if dispatch.numeric
            && let Some(message) = self.on_numeric.clone()
        {
            shell.publish(message);
            shell.capture_event();
            return;
        }
        let modifiers = state.modifiers;
        let cursor = if dispatch.interrupt {
            mouse::Cursor::Unavailable
        } else if state.focused
            && !state.window_inactive
            && matches!(event, Event::Keyboard(keyboard::Event::KeyPressed { .. }))
        {
            mouse::Cursor::Available(layout.bounds().center())
        } else {
            cursor
        };
        // Synthesized modifiers live only for this native dispatch. Shift remains authoritative for fine steps.
        for adapted in [
            dispatch
                .interrupt
                .then_some(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))),
            (dispatch.interrupt || dispatch.modifiers.is_some()).then(|| {
                Event::Keyboard(keyboard::Event::ModifiersChanged(
                    dispatch.modifiers.unwrap_or(modifiers),
                ))
            }),
            Some(event.clone()),
            dispatch
                .modifiers
                .map(|_| Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers))),
        ]
        .into_iter()
        .flatten()
        {
            self.child.update(
                child_tree(tree),
                &adapted,
                layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
        // Native command-click ends its drag immediately, so its default-reset path does not emit on_release itself.
        if dispatch.finish_reset
            && let Some(message) = self.on_release.clone()
        {
            shell.publish(message);
        }
    }

    /// Draws the real native slider with its ordinary theme and retained state.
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
        self.child
            .draw(child_tree_ref(tree), renderer, theme, style, layout, cursor, viewport);
        let state = tree.state.downcast_ref::<SliderInteraction>();
        if state.focused && state.keyboard_focus && !state.window_inactive {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: layout.bounds().shrink(1.0),
                    border: iced::Border {
                        color: theme::palette(theme).text_secondary.scale_alpha(0.55),
                        width: 1.0,
                        radius: 3.0.into(),
                    },
                    ..renderer::Quad::default()
                },
                iced::Color::TRANSPARENT,
            );
        }
    }

    /// Uses the native slider's pointer feedback after interrupted drags have been released.
    fn mouse_interaction(
        &self,
        tree: &tree::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.child
            .mouse_interaction(child_tree_ref(tree), layout, cursor, viewport, renderer)
    }
}

impl<Message, Renderer: iced::advanced::Renderer> Widget<Message, Theme, Renderer>
    for ModalBackground<'_, Message, Renderer>
{
    /// Retains one normal background subtree regardless of the modal state.
    fn children(&self) -> Vec<tree::Tree> {
        vec![tree::Tree::new(&self.content)]
    }

    /// Reconciles the same subtree so opening Settings never replaces retained controls or GPU resources.
    fn diff(&self, tree: &mut tree::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    /// Preserves the background's ordinary size request.
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    /// Preserves native container sizing hints.
    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    /// Adds no inset or target, retaining the child's original coordinate system.
    fn layout(&mut self, tree: &mut tree::Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(child_tree(tree), renderer, limits)
    }

    /// Excludes background controls from every operation pass, including native Tab traversal and explicit focus.
    fn operate(
        &mut self,
        tree: &mut tree::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if !self.blocked {
            self.content
                .as_widget_mut()
                .operate(child_tree(tree), layout, renderer, operation);
        }
    }

    /// Rejects background input while forwarding frame and lifecycle events so live monitoring never freezes.
    /// Changed modifiers pass too, because the controls keep them for the first input after the modal closes.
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
        let is_forwarded = matches!(
            event,
            Event::Window(_) | Event::Keyboard(keyboard::Event::ModifiersChanged(_))
        );
        if self.blocked && !is_forwarded {
            return;
        }
        self.content.as_widget_mut().update(
            child_tree(tree),
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    /// Draws the unchanged background beneath the modal content.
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
        self.content
            .as_widget()
            .draw(child_tree_ref(tree), renderer, theme, style, layout, cursor, viewport);
    }

    /// Leaves the modal shield and foreground controls in sole charge of pointer affordances.
    fn mouse_interaction(
        &self,
        tree: &tree::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.blocked {
            mouse::Interaction::None
        } else {
            self.content
                .as_widget()
                .mouse_interaction(child_tree_ref(tree), layout, cursor, viewport, renderer)
        }
    }

    /// Prevents background menus from escaping above the modal while retaining ordinary overlays when unblocked.
    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut tree::Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'a, Message, Theme, Renderer>> {
        if self.blocked {
            None
        } else {
            self.content
                .as_widget_mut()
                .overlay(child_tree(tree), layout, renderer, viewport, translation)
        }
    }
}

impl SliderInteraction {
    /// Tracks adapter-only input and chooses transient native modifiers for the current event.
    fn prepare(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        bounds: Rectangle,
        focusable: bool,
        reset_enabled: bool,
        numeric_enabled: bool,
    ) -> SliderDispatch {
        let mut dispatch = SliderDispatch::default();
        let hovered = cursor.is_over(bounds);
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => self.modifiers = *modifiers,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if hovered => {
                self.focused = focusable;
                self.keyboard_focus = false;
                if let Some(position) = cursor.position() {
                    let click = iced::advanced::mouse::Click::new(position, mouse::Button::Left, self.last_click);
                    self.last_click = Some(click);
                    // Native defaults are private. Completion configuration marks reset-capable parameter sliders.
                    let double = reset_enabled && matches!(click.kind(), iced::advanced::mouse::click::Kind::Double);
                    self.reset_pending = double || self.modifiers.command();
                    if double {
                        dispatch.modifiers = Some(self.modifiers | keyboard::Modifiers::COMMAND);
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(_)) => self.unfocus(),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                dispatch.finish_reset = std::mem::take(&mut self.reset_pending);
            }
            // The native slider takes every event that does not scroll down for a step up.
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { y, .. } | mouse::ScrollDelta::Pixels { y, .. },
            }) if hovered => {
                dispatch.ignored = *y == 0.0;
                dispatch.modifiers = Some(self.modifiers | keyboard::Modifiers::CTRL);
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key, modifiers, repeat, ..
            }) if self.focused
                && !self.window_inactive
                && numeric_enabled
                && !modifiers
                    .intersects(keyboard::Modifiers::CTRL | keyboard::Modifiers::ALT | keyboard::Modifiers::LOGO)
                && matches!(
                    key,
                    keyboard::Key::Named(keyboard::key::Named::Enter | keyboard::key::Named::Space)
                ) =>
            {
                dispatch.numeric = !repeat;
            }
            // The native slider takes the arrow keys while the pointer is over it, wherever the focus is.
            // Only a slider without an id, which cannot have the focus, keeps that behavior.
            Event::Keyboard(keyboard::Event::KeyPressed { .. }) => dispatch.ignored = focusable && !self.focused,
            Event::Window(iced::window::Event::Unfocused) => {
                dispatch.interrupt = true;
                dispatch.finish_reset = std::mem::take(&mut self.reset_pending);
                self.modifiers = keyboard::Modifiers::NONE;
                self.last_click = None;
                self.window_inactive = true;
            }
            Event::Window(iced::window::Event::Focused) => self.window_inactive = false,
            _ => {}
        }
        dispatch
    }
}

impl Focusable for SliderInteraction {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
        self.keyboard_focus = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
        self.keyboard_focus = false;
    }
}

impl<'a, Value: 'a, Message: Clone + 'a, Renderer: iced::advanced::Renderer + 'a>
    From<FocusSafeSlider<'a, Value, Message>> for Element<'a, Message, Theme, Renderer>
where
    Slider<'a, Value, Message>: Widget<Message, Theme, Renderer>,
{
    /// Converts to any native renderer, including the hardware-free production event renderer used by tests.
    fn from(slider: FocusSafeSlider<'a, Value, Message>) -> Self {
        Self::new(slider)
    }
}

/// Keeps the background laid out and drawn, but without input or focus, under a modal callout.
///
/// The callout, outside-click shield, and Settings opener belong above this element in the editor's stack.
pub fn modal_background<'a, Message: 'a, Renderer: iced::advanced::Renderer + 'a>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
    blocked: bool,
) -> Element<'a, Message, Theme, Renderer> {
    Element::new(ModalBackground {
        content: content.into(),
        blocked,
    })
}

/// Borrows the retained native child without changing its coordinate system.
fn child_tree(tree: &mut tree::Tree) -> &mut tree::Tree {
    tree.children
        .first_mut()
        .expect("interaction wrapper retains one native child")
}

/// Borrows the retained child for unchanged native drawing and pointer queries.
fn child_tree_ref(tree: &tree::Tree) -> &tree::Tree {
    tree.children
        .first()
        .expect("interaction wrapper retains one native child")
}
