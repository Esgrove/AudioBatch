//! Vector icons, section disclosures, and drag handles that need no icon font.

use std::time::Instant;

use iced::advanced::graphics::geometry;
use iced::advanced::widget::{Id, Operation, operation::Focusable, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer, text};
use iced::widget::canvas::{Frame, LineCap, LineJoin, Path, Stroke, path};
use iced::{Color, Element, Event, Length, Point, Rectangle, Size, Theme, Vector, keyboard, mouse};
use iced_baseview as iced;

use super::ChannelAction;
use crate::drawing::{LineStyle, draw_line, mix};
use crate::theme::{self, Palette};

/// Chevron of a section disclosure, along the edge of its section by its flat depth, which fits between two sections.
const DISCLOSURE_SIZE: Size = Size::new(14.0, 5.0);
/// Stroke width of the chevron of a section disclosure.
const DISCLOSURE_STROKE_WIDTH: f32 = 1.5;
/// Tab behind a highlighted section disclosure, along the edge of its section by its thickness.
const DISCLOSURE_TAB: Size = Size::new(30.0, 8.0);
/// Neighbourhood of the tab in which the pointer highlights a section disclosure.
const DISCLOSURE_PROXIMITY: Size = Size::new(72.0, 20.0);
/// Opacity of the chevron while no pointer is near, which keeps it visible without competing with the content.
const DISCLOSURE_REST_ALPHA: f32 = 0.8;
/// Opacity of the outline that marks keyboard focus on a section disclosure.
const DISCLOSURE_FOCUS_ALPHA: f32 = 0.6;
/// Duration of the highlight's fade in.
const DISCLOSURE_FADE_IN_SECONDS: f32 = 0.14;
/// Duration of the highlight's fade out.
const DISCLOSURE_FADE_OUT_SECONDS: f32 = 0.1;
/// Font size of the label of a hidden section.
const DISCLOSURE_LABEL_SIZE: f32 = 10.0;
/// Chevron of an arrow, along its open side by its depth.
const ARROW_SIZE: Size = Size::new(10.0, 5.0);
/// Side length of the icon of the grid layout.
const GRID_ICON_SIZE: f32 = 12.0;
/// Gap between the squares of the grid icon.
const GRID_ICON_GAP: f32 = 2.0;
/// Space before the label of a hidden section, and at least before the chevron after it.
const DISCLOSURE_LABEL_INSET: f32 = 4.0;

/// Vector control for a click-driven icon, a section disclosure, or a drag handle.
pub struct Chrome<Message> {
    /// Drawn glyph, which also decides the pointer shape.
    symbol: Symbol,
    /// Logical size of the hit target.
    size: Size,
    /// Message of a click, absent while the action is unavailable.
    message: Option<Message>,
    /// Whether the control shows its selected state.
    active: bool,
    /// Name exposed to text operations, also drawn for a hidden section.
    label: Option<&'static str>,
    /// Stable focus target.
    id: Id,
    /// Messages of a pointer drag, which replace the click.
    drag: Option<Drag<Message>>,
    /// Message of an arrow key, which moves the handle by the given distance.
    nudge: Option<fn(f32) -> Message>,
}

/// Messages of a drag that the editor continues from its raw pointer events.
struct Drag<Message> {
    /// Starts the drag at the pressed position.
    start: fn(Point) -> Message,
    /// Ends the drag after a release over the handle.
    end: Message,
}

/// Highlight and focus of a drawn section disclosure.
#[derive(Clone, Copy, Debug)]
struct DisclosureLook {
    /// Strength of the highlight, from 0 at rest to 1.
    highlight: f32,
    /// Keyboard traversal reached the disclosure.
    focused: bool,
}

/// Retained display-only fade advances on Iced redraws without timers or application messages.
#[derive(Default)]
struct DisclosureReveal {
    revealed: bool,
    progress: f32,
    last_frame: Option<Instant>,
}

/// Focus operations own keyboard focus, while pointer acquisition keeps its outline quiet.
#[derive(Default)]
struct Interaction {
    pressed: bool,
    focused: bool,
    keyboard_focus: bool,
    window_inactive: bool,
    disclosure: DisclosureReveal,
}

/// Direction on screen in which a section disclosure points.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    /// Toward the top edge.
    Up,
    /// Toward the bottom edge.
    Down,
    /// Toward the left edge.
    Left,
    /// Toward the right edge.
    Right,
}

/// Vector glyphs use the same small paths and logical targets as the C++ editor.
#[derive(Clone, Copy)]
pub enum Symbol {
    /// Gear of the Settings button.
    Settings,
    /// Curved arrow of the Undo button.
    Undo,
    /// Curved arrow of the Redo button.
    Redo,
    /// Vertical chevron of the toolbar disclosure, flipped while the toolbar is expanded.
    Chevron(bool),
    /// Horizontal chevron of the full-band panel, pointing right to collapse it and left to open it.
    SideChevron(bool),
    /// Arrow of a button that steps through a list.
    Arrow(Direction),
    /// Four squares of a button that switches to a grid, in the accent color while the grid is on.
    Grid,
    /// Headphones of a band's Solo button.
    Headphones,
    /// Channel swap or polarity switch.
    Channel(ChannelAction),
    /// Always visible handle that hides or shows a section, pointing the way the edge of the section moves.
    Disclosure(Direction),
    /// Invisible drag target of the divider between the plot and the band controls.
    Divider,
    /// Corner resize grip.
    Resize,
}

impl<Message> Chrome<Message> {
    /// Creates a control for one glyph, with the glyph's default stable focus id.
    /// A control without a message is drawn as unavailable.
    pub fn new(symbol: Symbol, size: Size, message: Option<Message>, active: bool) -> Self {
        Self {
            symbol,
            size,
            message,
            active,
            label: None,
            id: symbol.default_id().into(),
            drag: None,
            nudge: None,
        }
    }

    /// Creates a drag handle, whose movement the editor reads from its raw pointer events.
    pub fn handle(symbol: Symbol, size: Size, start: fn(Point) -> Message, end: Message) -> Self {
        Self {
            drag: Some(Drag { start, end }),
            ..Self::new(symbol, size, None, false)
        }
    }

    /// Gives repeated controls independent stable focus targets.
    #[must_use]
    pub fn id(mut self, id: impl Into<Id>) -> Self {
        self.id = id.into();
        self
    }

    /// Names an icon or the hidden section that a disclosure restores.
    /// A disclosure too narrow for its chevron beside the label shows only the label.
    #[must_use]
    pub const fn label(mut self, label: &'static str) -> Self {
        self.label = Some(label);
        self
    }

    /// Lets the focused handle move with the arrow keys, by 8 logical pixels or by 1 with Shift.
    #[must_use]
    pub fn on_nudge(mut self, message: fn(f32) -> Message) -> Self {
        self.nudge = Some(message);
        self
    }

    /// Reports whether the control accepts input.
    const fn enabled(&self) -> bool {
        self.message.is_some() || self.drag.is_some()
    }

    /// Returns the direction of a section disclosure.
    const fn disclosure(&self) -> Option<Direction> {
        match self.symbol {
            Symbol::Disclosure(direction) => Some(direction),
            _ => None,
        }
    }

    /// Returns the area whose pointer highlights a section disclosure, even when its hit target is a whole row.
    fn disclosure_proximity(&self, bounds: Rectangle) -> Option<Rectangle> {
        self.disclosure()
            .map(|direction| centered_along(bounds, DISCLOSURE_PROXIMITY, direction.sideways()))
    }

    /// Reports whether keyboard traversal reaches the control. A handle without arrow keys belongs to the pointer.
    const fn focusable(&self) -> bool {
        self.message.is_some() || self.nudge.is_some()
    }
}

impl<Message, Renderer> Widget<Message, Theme, Renderer> for Chrome<Message>
where
    Message: Clone,
    Renderer: geometry::Renderer + text::Renderer<Font = iced::Font>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Interaction>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(Interaction::default())
    }
    /// Disabled actions cannot retain a keyboard target or revive an unfinished pointer activation.
    fn diff(&self, tree: &mut tree::Tree) {
        if !self.enabled() {
            *tree.state.downcast_mut::<Interaction>() = Interaction::default();
        }
    }
    fn size(&self) -> Size<Length> {
        Size::new(self.size.width.into(), self.size.height.into())
    }
    fn layout(&mut self, _: &mut tree::Tree, _: &Renderer, _: &layout::Limits) -> layout::Node {
        layout::Node::new(self.size)
    }
    /// Registers the real retained focus state with Iced's focus and Tab traversal operations.
    fn operate(&mut self, tree: &mut tree::Tree, layout: Layout<'_>, _: &Renderer, operation: &mut dyn Operation) {
        if let Some(label) = self.label {
            operation.text(Some(&self.id), layout.bounds(), label);
        }
        if self.focusable() {
            operation.focusable(
                Some(&self.id),
                layout.bounds(),
                tree.state.downcast_mut::<Interaction>(),
            );
        }
    }

    fn update(
        &mut self,
        tree: &mut tree::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        if !self.enabled() {
            return;
        }
        let state = tree.state.downcast_mut::<Interaction>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(layout.bounds()) => {
                state.pressed = true;
                state.focused = self.focusable();
                state.keyboard_focus = false;
                shell.request_redraw();
                if let (Some(drag), Some(position)) = (&self.drag, cursor.position()) {
                    shell.publish((drag.start)(position));
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                shell.request_redraw();
                if let Some(drag) = &self.drag {
                    shell.publish(drag.end.clone());
                } else if cursor.is_over(layout.bounds())
                    && let Some(message) = self.message.clone()
                {
                    shell.publish(message);
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                state.unfocus();
                shell.request_redraw();
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key, modifiers, repeat, ..
            }) if state.focused
                && !state.window_inactive
                && !modifiers
                    .intersects(keyboard::Modifiers::CTRL | keyboard::Modifiers::ALT | keyboard::Modifiers::LOGO) =>
            {
                if let Some(nudge) = self.nudge.filter(|_| !state.pressed) {
                    let step = if modifiers.shift() { 1.0 } else { 8.0 };
                    let delta = match key {
                        keyboard::Key::Named(keyboard::key::Named::ArrowUp) => Some(-step),
                        keyboard::Key::Named(keyboard::key::Named::ArrowDown) => Some(step),
                        _ => None,
                    };
                    if let Some(delta) = delta {
                        shell.publish(nudge(delta));
                        shell.capture_event();
                    }
                } else if self.drag.is_none()
                    && matches!(
                        key,
                        keyboard::Key::Named(keyboard::key::Named::Space | keyboard::key::Named::Enter)
                    )
                {
                    if !repeat && let Some(message) = self.message.clone() {
                        shell.publish(message);
                    }
                    shell.capture_event();
                }
            }
            Event::Window(iced::window::Event::Unfocused) => {
                state.pressed = false;
                state.window_inactive = true;
                shell.request_redraw();
            }
            Event::Window(iced::window::Event::Focused) => {
                state.window_inactive = false;
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                shell.request_redraw();
            }
            _ => {}
        }
        if self.disclosure().is_some() {
            let now = if let Event::Window(iced::window::Event::RedrawRequested(now)) = event {
                state.disclosure.advance(*now);
                *now
            } else {
                Instant::now()
            };
            let revealed = !state.window_inactive
                && !matches!(event, Event::Mouse(mouse::Event::CursorLeft))
                && self
                    .disclosure_proximity(layout.bounds())
                    .is_some_and(|area| cursor.is_over(area));
            let changed = state.disclosure.revealed != revealed;
            state.disclosure.retarget(revealed, now);
            if changed || state.disclosure.animating() {
                shell.request_redraw();
            }
        }
    }
    fn mouse_interaction(
        &self,
        tree: &tree::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if self.enabled() && (tree.state.downcast_ref::<Interaction>().pressed || cursor.is_over(layout.bounds())) {
            match self.symbol {
                Symbol::Resize => mouse::Interaction::ResizingDiagonallyDown,
                Symbol::Divider => mouse::Interaction::ResizingVertically,
                _ => mouse::Interaction::Pointer,
            }
        } else {
            mouse::Interaction::None
        }
    }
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
        let colors = theme::palette(theme);
        let bounds = layout.bounds();
        let state = tree.state.downcast_ref::<Interaction>();
        let focused = self.focusable() && state.focused && state.keyboard_focus && !state.window_inactive;
        if let Some(direction) = self.disclosure() {
            let look = DisclosureLook {
                highlight: if state.pressed || focused {
                    1.0
                } else {
                    state.disclosure.highlight()
                },
                focused,
            };
            self.draw_disclosure(renderer, direction, bounds, colors, look, viewport);
            return;
        }
        let hovered = cursor.is_over(bounds) || state.pressed || focused;
        if matches!(self.symbol, Symbol::Undo | Symbol::Redo) {
            quad(
                renderer,
                bounds.shrink(1.0),
                history_background(colors, self.enabled(), hovered, state.pressed),
                3.0,
            );
        }
        if matches!(self.symbol, Symbol::Channel(_)) {
            let background = if self.active {
                colors.accent.scale_alpha(if self.enabled() { 0.2 } else { 0.08 })
            } else if self.enabled() && hovered {
                colors.control
            } else {
                colors.field
            };
            quad(renderer, bounds, background, theme::CONTROL_RADIUS);
        }
        if focused {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: bounds.shrink(1.0),
                    border: iced::Border {
                        color: colors.text_secondary.scale_alpha(0.55),
                        width: 1.0,
                        radius: 3.0.into(),
                    },
                    ..renderer::Quad::default()
                },
                Color::TRANSPARENT,
            );
        }
        let color = if !self.enabled() {
            colors.text_secondary.scale_alpha(0.3)
        } else if self.active && matches!(self.symbol, Symbol::Headphones) {
            colors.caution
        } else if self.active && matches!(self.symbol, Symbol::Grid | Symbol::Channel(_)) {
            colors.accent
        } else if hovered {
            colors.text_strong
        } else {
            colors.text_secondary
        };
        draw_symbol(renderer, self.symbol, bounds, color, colors, hovered);
    }
}

impl<Message> Chrome<Message> {
    /// Draws the label of a hidden section, the tab of a highlighted disclosure, and the chevron over it.
    /// A focused label is the whole target, so the outline follows it rather than the tab.
    fn draw_disclosure<Renderer>(
        &self,
        renderer: &mut Renderer,
        direction: Direction,
        bounds: Rectangle,
        colors: &Palette,
        look: DisclosureLook,
        viewport: &Rectangle,
    ) where
        Renderer: geometry::Renderer + text::Renderer<Font = iced::Font>,
    {
        let tab = centered_along(bounds, DISCLOSURE_TAB, direction.sideways());
        let mut chevron_shown = true;
        if let Some(label) = self.label {
            let width = theme::text_width(label, theme::TEXT, DISCLOSURE_LABEL_SIZE);
            chevron_shown = DISCLOSURE_LABEL_INSET.mul_add(2.0, bounds.x + width) <= tab.x;
            draw_line(
                renderer,
                label.into(),
                Rectangle {
                    x: bounds.x + DISCLOSURE_LABEL_INSET,
                    width: DISCLOSURE_LABEL_INSET.mul_add(-2.0, bounds.width).max(0.0),
                    ..bounds
                },
                LineStyle {
                    font: theme::TEXT,
                    size: DISCLOSURE_LABEL_SIZE,
                    color: colors.text_secondary,
                    alignment: text::Alignment::Left,
                },
                viewport,
            );
        }
        let radius = tab.width.min(tab.height) * 0.5;
        if chevron_shown && look.highlight > 0.0 {
            quad(renderer, tab, colors.control.scale_alpha(look.highlight), radius);
        }
        if look.focused {
            let (outline, radius) = if self.label.is_some() {
                (bounds.shrink(1.0), theme::CONTROL_RADIUS)
            } else {
                (tab.expand(1.0), radius + 1.0)
            };
            renderer.fill_quad(
                renderer::Quad {
                    bounds: outline,
                    border: iced::Border {
                        color: colors.text_secondary.scale_alpha(DISCLOSURE_FOCUS_ALPHA),
                        width: 1.0,
                        radius: radius.into(),
                    },
                    ..renderer::Quad::default()
                },
                Color::TRANSPARENT,
            );
        }
        if !chevron_shown || bounds.width <= 0.0 || bounds.height <= 0.0 {
            return;
        }
        let rest = colors.text_secondary.scale_alpha(DISCLOSURE_REST_ALPHA);
        let color = mix(rest, colors.text_strong, look.highlight);
        let mut frame = Frame::new(renderer, bounds.size());
        let center = Point::new(bounds.width * 0.5, bounds.height * 0.5);
        frame.stroke(
            &disclosure_path(center, direction),
            icon_stroke(color, DISCLOSURE_STROKE_WIDTH),
        );
        let geometry = frame.into_geometry();
        renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
            renderer.draw_geometry(geometry);
        });
    }
}

impl DisclosureReveal {
    /// Immediately changes the proximity target while preserving a partially completed fade.
    const fn retarget(&mut self, revealed: bool, now: Instant) {
        if self.revealed != revealed {
            self.revealed = revealed;
            self.last_frame = Some(now);
        }
    }

    /// Advances the bounded linear progress using elapsed time, including the full exit duration.
    fn advance(&mut self, now: Instant) {
        if let Some(previous) = self.last_frame {
            let elapsed = now.saturating_duration_since(previous).as_secs_f32();
            let step = elapsed
                / if self.revealed {
                    DISCLOSURE_FADE_IN_SECONDS
                } else {
                    DISCLOSURE_FADE_OUT_SECONDS
                };
            self.progress = (self.progress + if self.revealed { step } else { -step }).clamp(0.0, 1.0);
        }
        self.last_frame = Some(now);
    }

    /// Requests frames only while the finite transition has not reached its current endpoint.
    fn animating(&self) -> bool {
        if self.revealed {
            self.progress < 1.0
        } else {
            self.progress > 0.0
        }
    }

    /// Eases the progress into the strength of the highlight, from 0 at rest to 1.
    fn highlight(&self) -> f32 {
        self.progress * self.progress * 2.0_f32.mul_add(-self.progress, 3.0)
    }
}

impl Focusable for Interaction {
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

impl Direction {
    /// Returns the way a disclosure points when its section closes toward this direction:
    /// that way while the section is open, and back the way it opens while it is closed.
    #[must_use]
    pub const fn pointing(self, open: bool) -> Self {
        if open {
            return self;
        }
        match self {
            Self::Up => Self::Down,
            Self::Down => Self::Up,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    /// Reports whether the edge of the section is vertical.
    const fn sideways(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

impl Symbol {
    /// Symbol identity does not depend on the current expanded or selected presentation.
    const fn default_id(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Undo => "undo",
            Self::Redo => "redo",
            Self::Chevron(_) => "processing-toolbar-disclosure",
            Self::SideChevron(_) => "full-band-chevron",
            Self::Arrow(_) => "arrow",
            Self::Grid => "grid",
            Self::Headphones => "solo",
            Self::Channel(action) => action.name(),
            Self::Disclosure(_) => "section-disclosure",
            Self::Divider => "split-divider",
            Self::Resize => "resize-grip",
        }
    }
}

impl<'a, Message, Renderer> From<Chrome<Message>> for Element<'a, Message, Theme, Renderer>
where
    Message: Clone + 'a,
    Renderer: geometry::Renderer + text::Renderer<Font = iced::Font> + 'a,
{
    fn from(chrome: Chrome<Message>) -> Self {
        Self::new(chrome)
    }
}

/// Draws smooth local canvas paths while leaving focus and hit geometry in the retained widget.
fn draw_symbol<Renderer: geometry::Renderer>(
    renderer: &mut Renderer,
    symbol: Symbol,
    bounds: Rectangle,
    color: Color,
    colors: &Palette,
    hovered: bool,
) {
    if bounds.width <= 0.0 || bounds.height <= 0.0 {
        return;
    }
    let mut frame = Frame::new(renderer, bounds.size());
    let center = Point::new(bounds.width * 0.5, bounds.height * 0.5);
    match symbol {
        Symbol::Settings => {
            frame.stroke(&settings_path(center), icon_stroke(color, 1.5));
            frame.stroke(&Path::circle(center, 3.0), icon_stroke(color, 1.5));
        }
        Symbol::Undo | Symbol::Redo => {
            frame.stroke(
                &history_path(center, matches!(symbol, Symbol::Redo)),
                icon_stroke(color, 1.5),
            );
        }
        Symbol::Chevron(expanded) => {
            let sign: f32 = if expanded { -1.0 } else { 1.0 };
            let path = Path::new(|path| {
                path.move_to(Point::new(center.x - 3.5, sign.mul_add(-1.5, center.y)));
                path.line_to(Point::new(center.x, sign.mul_add(1.5, center.y)));
                path.line_to(Point::new(center.x + 3.5, sign.mul_add(-1.5, center.y)));
            });
            frame.stroke(&path, icon_stroke(color, 1.0));
        }
        Symbol::SideChevron(points_right) => {
            let sign: f32 = if points_right { 1.0 } else { -1.0 };
            let path = Path::new(|path| {
                path.move_to(Point::new(sign.mul_add(-1.5, center.x), center.y - 3.5));
                path.line_to(Point::new(sign.mul_add(1.5, center.x), center.y));
                path.line_to(Point::new(sign.mul_add(-1.5, center.x), center.y + 3.5));
            });
            frame.stroke(&path, icon_stroke(color, 1.0));
        }
        Symbol::Arrow(direction) => {
            frame.stroke(&chevron_path(center, ARROW_SIZE, direction), icon_stroke(color, 1.5));
        }
        Symbol::Grid => {
            let side = (GRID_ICON_SIZE - GRID_ICON_GAP) * 0.5;
            for (column, row) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let middle = Vector::new(column, row) * f32::midpoint(side, GRID_ICON_GAP);
                let corner = center + middle - Vector::new(side, side) * 0.5;
                frame.fill_rectangle(corner, Size::new(side, side), color);
            }
        }
        Symbol::Channel(action) => frame.stroke(&action.path(center), icon_stroke(color, 1.5)),
        Symbol::Headphones => {
            let radius = bounds.height * 0.29;
            let headband = Path::new(|path| {
                path.arc(path::Arc {
                    center: Point::new(center.x, center.y + 1.0),
                    radius,
                    start_angle: std::f32::consts::PI.into(),
                    end_angle: std::f32::consts::TAU.into(),
                });
            });
            frame.stroke(&headband, icon_stroke(color, 1.5));
            for x in [center.x - radius - 0.7, center.x + radius - 2.9] {
                frame.fill(
                    &Path::rounded_rectangle(Point::new(x, center.y), Size::new(3.6, 6.2), 1.2.into()),
                    color,
                );
            }
        }
        Symbol::Divider if hovered => {
            frame.fill(
                &Path::rounded_rectangle(
                    Point::new(center.x - 18.0, center.y - 1.0),
                    Size::new(36.0, 2.0),
                    1.0.into(),
                ),
                colors.text_secondary.scale_alpha(0.5),
            );
        }
        Symbol::Resize => {
            let path = Path::new(|path| {
                for offset in [4.0, 8.0, 12.0] {
                    path.move_to(Point::new(bounds.width - offset, bounds.height - 2.0));
                    path.line_to(Point::new(bounds.width - 2.0, bounds.height - offset));
                }
            });
            frame.stroke(
                &path,
                icon_stroke(color.scale_alpha(if hovered { 0.8 } else { 0.3 }), 1.0),
            );
        }
        Symbol::Disclosure(_) | Symbol::Divider => return,
    }
    let geometry = frame.into_geometry();
    renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
        renderer.draw_geometry(geometry);
    });
}

/// Gives history actions restrained boxes without adding selected-state or layout changes.
fn history_background(colors: &Palette, enabled: bool, hovered: bool, pressed: bool) -> Color {
    if !enabled {
        colors.field.scale_alpha(0.5)
    } else if pressed {
        colors.muted.scale_alpha(0.3)
    } else if hovered {
        colors.control
    } else {
        colors.field
    }
}

/// Rounded joins and caps keep small vector symbols continuous at fractional backing scales.
fn icon_stroke(color: Color, width: f32) -> Stroke<'static> {
    Stroke::default()
        .with_color(color)
        .with_width(width)
        .with_line_cap(LineCap::Round)
        .with_line_join(LineJoin::Round)
}

/// Builds the open chevron of a section disclosure, inside its bounds by half of its stroke.
fn disclosure_path(center: Point, direction: Direction) -> Path {
    let size = Size::new(
        DISCLOSURE_SIZE.width - DISCLOSURE_STROKE_WIDTH,
        DISCLOSURE_SIZE.height - DISCLOSURE_STROKE_WIDTH,
    );
    chevron_path(center, size, direction)
}

/// Builds an open chevron whose tip points in a direction, with the width of its open side and its depth as the size.
fn chevron_path(center: Point, size: Size, direction: Direction) -> Path {
    let along = size.width * 0.5;
    let across = size.height * 0.5;
    let offset = |along: f32, across: f32| match direction {
        Direction::Up => Vector::new(along, -across),
        Direction::Down => Vector::new(along, across),
        Direction::Left => Vector::new(-across, along),
        Direction::Right => Vector::new(across, along),
    };
    Path::new(|path| {
        path.move_to(center + offset(-along, -across));
        path.line_to(center + offset(0.0, across));
        path.line_to(center + offset(along, -across));
    })
}

/// Centers an area in bounds, with its width along the edge of the section that a disclosure moves.
fn centered_along(bounds: Rectangle, size: Size, sideways: bool) -> Rectangle {
    let size = if sideways {
        Size::new(size.height, size.width)
    } else {
        size
    };
    Rectangle::new(
        Point::new(
            size.width.mul_add(-0.5, bounds.center_x()),
            size.height.mul_add(-0.5, bounds.center_y()),
        ),
        size,
    )
}

/// Retains the native eight-tooth polygon as a single closed outline.
fn settings_path(center: Point) -> Path {
    Path::new(|path| {
        for point in 0..32 {
            let angle = point as f32 * std::f32::consts::TAU / 32.0;
            let radius: f32 = if point % 4 < 2 { 8.0 } else { 6.5 };
            let position = Point::new(
                radius.mul_add(angle.cos(), center.x),
                radius.mul_add(angle.sin(), center.y),
            );
            if point == 0 {
                path.move_to(position);
            } else {
                path.line_to(position);
            }
        }
        path.close();
    })
}

/// Preserves the native cubic and open arrowhead, with exact horizontal reflection for Redo.
fn history_path(center: Point, redo: bool) -> Path {
    let direction = if redo { -1.0 } else { 1.0 };
    let point = |x: f32, y: f32| Point::new((x - 7.0).mul_add(direction, center.x), center.y - 5.0 + y);
    Path::new(|path| {
        path.move_to(point(12.0, 11.0));
        path.bezier_curve_to(point(15.0, 4.0), point(7.0, 0.0), point(1.0, 6.0));
        path.move_to(point(1.0, 2.0));
        path.line_to(point(1.0, 6.0));
        path.line_to(point(5.0, 6.0));
    })
}

/// Fills a rounded chrome rectangle through the editor's retained renderer.
fn quad(renderer: &mut impl iced::advanced::Renderer, bounds: Rectangle, color: Color, radius: f32) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border: iced::Border {
                radius: radius.into(),
                ..iced::Border::default()
            },
            ..renderer::Quad::default()
        },
        color,
    );
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use path::lyon_path::Event as PathEvent;

    /// The icon paths and names distinguish the polarity controls even without a font.
    #[test]
    fn channel_icons_are_distinct_and_disabled_icons_skip_focus() {
        let mut paths = Vec::new();
        for (action, name) in ChannelAction::ALL
            .into_iter()
            .zip(["Swap L/R", "Invert Left", "Invert Right"])
        {
            assert_eq!(action.name(), name);
            let path = action.path(Point::new(11.0, 9.0));
            let events: Vec<_> = path.raw().iter().collect();
            assert!(!events.is_empty() && !paths.contains(&events));
            paths.push(events);
            let icon = Chrome::<()>::new(Symbol::Channel(action), Size::new(22.0, 18.0), None, true);
            assert!(!icon.focusable());
        }
    }

    /// Checks the continuous cubic path independently of renderer tessellation or pixels.
    #[test]
    fn history_is_one_cubic_with_a_separate_open_arrowhead() {
        let center = Point::new(12.0, 12.0);
        let events: Vec<_> = history_path(center, false).raw().iter().collect();
        let [
            PathEvent::Begin { .. },
            PathEvent::Cubic { from, ctrl1, ctrl2, to },
            PathEvent::End { close: false, .. },
            PathEvent::Begin { .. },
            PathEvent::Line { .. },
            PathEvent::Line { .. },
            PathEvent::End { close: false, .. },
        ] = events.as_slice()
        else {
            unreachable!("history path must preserve the cubic and open arrowhead");
        };
        assert_eq!(*from, path::lyon_path::math::point(17.0, 18.0));
        assert_eq!(*ctrl1, path::lyon_path::math::point(20.0, 11.0));
        assert_eq!(*ctrl2, path::lyon_path::math::point(12.0, 7.0));
        assert_eq!(*to, path::lyon_path::math::point(6.0, 13.0));
        let redo: Vec<_> = history_path(center, true).raw().iter().collect();
        let PathEvent::Cubic {
            from: redo_from,
            ctrl1: redo_first,
            ctrl2: redo_second,
            to: redo_to,
        } = redo.get(1).expect("redo cubic")
        else {
            unreachable!("redo must preserve the cubic");
        };
        for (undo, redo) in [
            (from, redo_from),
            (ctrl1, redo_first),
            (ctrl2, redo_second),
            (to, redo_to),
        ] {
            assert!(center.x.mul_add(-2.0, undo.x + redo.x).abs() < f32::EPSILON);
            assert!((undo.y - redo.y).abs() < f32::EPSILON);
        }
    }

    /// The chevron is one open line whose tip points in the direction, inside its flat bounds.
    #[test]
    fn a_disclosure_points_its_open_chevron_in_each_direction() {
        let center = Point::new(50.0, 10.0);
        for (direction, start, tip, end) in [
            (Direction::Down, (43.75, 8.25), (50.0, 11.75), (56.25, 8.25)),
            (Direction::Up, (43.75, 11.75), (50.0, 8.25), (56.25, 11.75)),
            (Direction::Right, (48.25, 3.75), (51.75, 10.0), (48.25, 16.25)),
            (Direction::Left, (51.75, 3.75), (48.25, 10.0), (51.75, 16.25)),
        ] {
            let events: Vec<_> = disclosure_path(center, direction).raw().iter().collect();
            let [
                PathEvent::Begin { at },
                PathEvent::Line { to: reached, .. },
                PathEvent::Line { .. },
                PathEvent::End { last, close: false, .. },
            ] = events.as_slice()
            else {
                unreachable!("a disclosure must be one open chevron");
            };
            for (point, (x, y)) in [(at, start), (reached, tip), (last, end)] {
                assert_eq!(*point, path::lyon_path::math::point(x, y), "{direction:?}");
            }
        }
    }

    /// An open section points the way it closes, and a closed one back the way it opens.
    #[test]
    fn a_closed_section_points_the_opposite_way() {
        for (closing, opening) in [
            (Direction::Up, Direction::Down),
            (Direction::Down, Direction::Up),
            (Direction::Left, Direction::Right),
            (Direction::Right, Direction::Left),
        ] {
            assert_eq!(closing.pointing(true), closing);
            assert_eq!(closing.pointing(false), opening);
        }
    }

    /// Proximity follows the small native reveal region, not an arbitrary full-width action target.
    #[test]
    fn disclosure_reveal_proximity_is_independent_of_hit_target_width() {
        let bounds = Rectangle::new(Point::new(100.0, 200.0), Size::new(800.0, 20.0));
        let disclosure = |direction| Chrome::<()>::new(Symbol::Disclosure(direction), bounds.size(), None, false);
        let proximity = disclosure(Direction::Up)
            .disclosure_proximity(bounds)
            .expect("disclosure");
        assert_eq!(proximity.size(), Size::new(72.0, 20.0));
        let sideways = disclosure(Direction::Left)
            .disclosure_proximity(bounds)
            .expect("disclosure");
        assert_eq!(sideways.size(), Size::new(20.0, 72.0));
        assert_eq!(proximity.center(), bounds.center());
        assert!(proximity.contains(bounds.center()));
        assert!(!proximity.contains(Point::new(bounds.x + 10.0, bounds.center_y())));
    }

    /// Smoothstep fades finish within 140 ms in and 100 ms out, with no delayed release tail.
    #[test]
    fn disclosure_fade_is_eased_with_a_bounded_exit() {
        let start = Instant::now();
        let mut reveal = DisclosureReveal::default();
        reveal.retarget(true, start);
        reveal.advance(start + Duration::from_millis(70));
        assert!((reveal.highlight() - 0.5).abs() < 0.000_001);
        reveal.advance(start + Duration::from_millis(140));
        assert!((reveal.highlight() - 1.0).abs() < 0.000_001);
        assert!(!reveal.animating());
        reveal.retarget(false, start + Duration::from_millis(150));
        reveal.advance(start + Duration::from_millis(200));
        assert!((reveal.highlight() - 0.5).abs() < 0.000_001);
        reveal.advance(start + Duration::from_millis(250));
        assert!(reveal.highlight().abs() < f32::EPSILON);
        assert!(!reveal.animating());
    }

    /// Interrupted fades reverse immediately from their current progress instead of restarting.
    #[test]
    fn disclosure_fade_retargets_without_extending_the_exit_bound() {
        let start = Instant::now();
        let mut reveal = DisclosureReveal::default();
        reveal.retarget(true, start);
        reveal.advance(start + Duration::from_millis(35));
        let highlight = reveal.highlight();
        reveal.retarget(false, start + Duration::from_millis(40));
        assert!((reveal.highlight() - highlight).abs() < f32::EPSILON);
        reveal.advance(start + Duration::from_millis(140));
        assert!(reveal.highlight().abs() < f32::EPSILON);
        assert!(!reveal.animating());
    }

    /// Disabled history controls retain their box without adopting hover or pressed feedback.
    #[test]
    fn disabled_history_background_ignores_hover_and_press() {
        assert_eq!(
            history_background(&theme::DARK, false, true, true),
            history_background(&theme::DARK, false, false, false)
        );
        assert_ne!(
            history_background(&theme::DARK, true, false, false),
            history_background(&theme::DARK, true, true, false)
        );
        assert_ne!(
            history_background(&theme::DARK, true, true, false),
            history_background(&theme::DARK, true, true, true)
        );
    }
}
