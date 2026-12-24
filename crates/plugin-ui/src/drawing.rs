//! Small drawing helpers of the widgets that paint their own quads and text lines.

use iced::advanced::{renderer, text};
use iced::{Border, Color, Font, Point, Rectangle, Size};
use iced_baseview as iced;

use crate::theme::{ANNOTATION_SIZE, MONO, PLOT};

/// Width of a character of the monospaced font, as a share of its size.
const MONO_ADVANCE: f32 = 0.6;
/// Space between the text of a readout and the left and right end of its background.
const READOUT_PADDING: f32 = 4.0;
/// Opacity of the background of a readout, which keeps the text readable over a bright picture.
const READOUT_ALPHA: f32 = 0.8;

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

/// Returns the background of a readout at the right end of an area, as wide as its text and never wider than the area.
#[must_use]
pub fn readout_bounds(content: &str, area: Rectangle) -> Rectangle {
    let text_width = content.chars().count() as f32 * ANNOTATION_SIZE * MONO_ADVANCE;
    let width = READOUT_PADDING.mul_add(2.0, text_width).min(area.width);
    Rectangle::new(
        Point::new(area.x + area.width - width, area.y),
        Size::new(width, area.height),
    )
}

/// Draws a monospaced readout, such as the frame rate, on a dark rounded background at the right end of an area.
/// Both lie on the plot, which is dark in every theme.
pub fn draw_readout(
    renderer: &mut impl text::Renderer<Font = Font>,
    content: String,
    area: Rectangle,
    clip: &Rectangle,
) {
    let bounds = readout_bounds(&content, area);
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border: Border::default().rounded(bounds.height * 0.5),
            ..renderer::Quad::default()
        },
        PLOT.window.scale_alpha(READOUT_ALPHA),
    );
    let style = LineStyle {
        font: MONO,
        size: ANNOTATION_SIZE,
        color: PLOT.text,
        alignment: text::Alignment::Center,
    };
    draw_line(renderer, content, bounds, style, clip);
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
