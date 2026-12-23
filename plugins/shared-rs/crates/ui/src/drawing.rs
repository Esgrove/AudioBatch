//! Small drawing helpers of the widgets that paint their own quads and text lines.

use iced::advanced::{renderer, text};
use iced::{Color, Font, Point, Rectangle};
use iced_baseview as iced;

/// Appearance of one line of text that a widget draws itself.
#[derive(Clone, Copy, Debug)]
pub struct LineStyle {
    /// Typeface and weight.
    pub font: Font,
    /// Font size, in logical pixels.
    pub size: f32,
    /// Text colour.
    pub color: Color,
    /// Horizontal placement inside the area.
    pub alignment: text::Alignment,
}

/// Draws one unwrapped line of text, centred vertically in an area.
pub fn draw_line(
    renderer: &mut impl text::Renderer<Font = Font>,
    content: String,
    bounds: Rectangle,
    style: LineStyle,
    clip: &Rectangle,
) {
    let x = match style.alignment {
        text::Alignment::Right => bounds.x + bounds.width,
        text::Alignment::Center => bounds.center_x(),
        text::Alignment::Left | text::Alignment::Default | text::Alignment::Justified => bounds.x,
    };
    renderer.fill_text(
        text::Text {
            content,
            bounds: bounds.size(),
            size: style.size.into(),
            line_height: text::LineHeight::Relative(1.0),
            font: style.font,
            align_x: style.alignment,
            align_y: iced::alignment::Vertical::Center,
            shaping: text::Shaping::Basic,
            wrapping: text::Wrapping::None,
        },
        Point::new(x, bounds.center_y()),
        style.color,
        *clip,
    );
}

/// Fills a rectangle without a border.
pub fn fill(renderer: &mut impl iced::advanced::Renderer, bounds: Rectangle, color: Color) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            ..renderer::Quad::default()
        },
        color,
    );
}

/// Moves a color toward another one by a proportion, including its opacity.
#[must_use]
pub fn mix(color: Color, target: Color, amount: f32) -> Color {
    let channel = |from: f32, to: f32| (to - from).mul_add(amount, from);
    Color {
        r: channel(color.r, target.r),
        g: channel(color.g, target.g),
        b: channel(color.b, target.b),
        a: channel(color.a, target.a),
    }
}

/// Reports whether a widget has a drawable area inside the viewport.
#[must_use]
pub fn is_visible(bounds: Rectangle, viewport: &Rectangle) -> bool {
    bounds.width > 0.0
        && bounds.height > 0.0
        && bounds
            .intersection(viewport)
            .is_some_and(|clip| clip.width > 0.0 && clip.height > 0.0)
}
