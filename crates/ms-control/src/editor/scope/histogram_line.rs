//! The position histogram: the level over the stereo position as a line with a filled area below it.
//!
//! The pieces of the line are computed apart from drawing them, so tests can check them without a renderer.

use iced::advanced::graphics::geometry;
use iced::widget::canvas::gradient::{self, Linear};
use iced::widget::canvas::{Frame, LineCap, Path, Stroke};
use iced::{Color, Point, Rectangle};
use iced_baseview as iced;
use ms_control_dsp::scope::{HistogramBin, ScopeColors, frequency_color, level_color, phase_color};

use super::geometry::level_y;
use super::history_lanes::{FILL_SHARE, ReadingLook, TRACE_THICKNESS};

/// Opacity of the area below the line, whose guides show through.
const FILL_ALPHA: f32 = 0.35;
/// Number of colors along the level axis of the area, the most that one gradient holds.
const GRADIENT_STOPS: usize = 8;

/// Piece of the line between two neighboring places, with the area below it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LinePiece {
    /// Left end.
    from: Point,
    /// Right end.
    to: Point,
    /// Color of the line, and of the area apart from the level colors.
    color: Color,
}

/// Draws the histogram in the area of its pane, with full left at the left edge.
/// The level colors follow the height, and the other colors the content at each position.
pub fn draw_histogram<Renderer: geometry::Renderer>(
    renderer: &mut Renderer,
    bins: &[HistogramBin],
    area: Rectangle,
    look: &ReadingLook,
) {
    let pieces = line_pieces(bins, area, look);
    if pieces.is_empty() {
        return;
    }
    let bottom = area.y + area.height;
    let alpha = if look.is_solid { FILL_SHARE } else { FILL_ALPHA };
    renderer.with_layer(area, |renderer| {
        let mut frame = Frame::with_bounds(renderer, area);
        if look.colors == ScopeColors::Level {
            let outline = Path::new(|path| {
                path.move_to(Point::new(area.x, bottom));
                for piece in &pieces {
                    path.line_to(piece.from);
                    path.line_to(piece.to);
                }
                path.line_to(Point::new(area.x + area.width, bottom));
                path.close();
            });
            frame.fill(&outline, level_gradient(area, look, alpha));
        } else {
            for LinePiece { from, to, color } in &pieces {
                let below = Path::new(|path| {
                    path.move_to(*from);
                    path.line_to(*to);
                    path.line_to(Point::new(to.x, bottom));
                    path.line_to(Point::new(from.x, bottom));
                    path.close();
                });
                frame.fill(&below, color.scale_alpha(alpha));
            }
        }
        for LinePiece { from, to, color } in pieces {
            let style = Stroke::default()
                .with_color(color)
                .with_width(TRACE_THICKNESS)
                .with_line_cap(LineCap::Round);
            frame.stroke(&Path::line(from, to), style);
        }
        renderer.draw_geometry(frame.into_geometry());
    });
}

/// Returns the pieces of the line over the width of an area, without those that stay at the bottom of the range.
fn line_pieces(bins: &[HistogramBin], area: Rectangle, look: &ReadingLook) -> Vec<LinePiece> {
    let bottom = f32::from(look.range.bottom());
    let decibels = |bin: &HistogramBin| (10.0 * bin.power.log10()).max(bottom);
    let width = area.width / bins.len().saturating_sub(1).max(1) as f32;
    let point = |place: usize, bin: &HistogramBin| {
        let x = (place as f32).mul_add(width, area.x);
        Point::new(x, level_y(area, look.range, decibels(bin)))
    };
    bins.array_windows()
        .enumerate()
        .filter(|(_, ends)| ends.iter().any(|bin| decibels(bin) > bottom))
        .map(|(place, [left, right])| {
            let louder = if left.power >= right.power { left } else { right };
            let linear = match look.colors {
                ScopeColors::Level => {
                    let middle = decibels(left).midpoint(decibels(right));
                    level_color(amplitude(middle), look.alert_color)
                }
                ScopeColors::Frequency => frequency_color(louder.frequency),
                ScopeColors::Phase => phase_color(louder.coherence),
            };
            LinePiece {
                from: point(place, left),
                to: point(place + 1, right),
                color: opaque(linear),
            }
        })
        .collect()
}

/// Returns the level colors over the height of an area, from the bottom of the range to its top.
fn level_gradient(area: Rectangle, look: &ReadingLook, alpha: f32) -> gradient::Gradient {
    let [bottom, top] = [look.range.bottom(), look.range.top()].map(f32::from);
    let start = Point::new(area.x, area.y + area.height);
    (0..GRADIENT_STOPS)
        .fold(Linear::new(start, area.position()), |gradient, index| {
            let offset = index as f32 / (GRADIENT_STOPS - 1) as f32;
            let level = amplitude((top - bottom).mul_add(offset, bottom));
            let color = opaque(level_color(level, look.alert_color));
            gradient.add_stop(offset, color.scale_alpha(alpha))
        })
        .into()
}

/// Returns the amplitude of a level in decibels.
fn amplitude(decibels: f32) -> f32 {
    10.0_f32.powf(decibels * 0.05)
}

/// Returns an opaque color from its linear light.
fn opaque([red, green, blue]: [f32; 3]) -> Color {
    Color::from_linear_rgba(red, green, blue, 1.0)
}

#[cfg(test)]
mod tests {
    use plugin_shared_framework::MeterRange;

    use super::super::super::layout::rectangle;
    use super::*;

    /// Area of the tests, in which a decibel of the default range is 2 high and a piece of three places 50 wide.
    const AREA: Rectangle = Rectangle {
        x: 100.0,
        y: 50.0,
        width: 100.0,
        height: 108.0,
    };

    /// Returns the look of the tests, which shows the levels from -48 to 6 dB.
    fn look(colors: ScopeColors) -> ReadingLook {
        ReadingLook {
            span_seconds: 10.0,
            range: MeterRange::default(),
            colors,
            alert_color: [1.0, 0.0, 0.0],
            is_solid: false,
        }
    }

    /// Returns the content of a place at a level.
    fn bin(decibels: f32, frequency: f32, coherence: f32) -> HistogramBin {
        HistogramBin {
            power: 10.0_f32.powf(decibels * 0.1),
            frequency,
            coherence,
        }
    }

    /// The line joins the levels over the whole width, and a level below the range sits at the bottom.
    #[test]
    fn the_line_joins_the_levels() {
        let bins = [bin(-12.0, 100.0, 1.0), bin(-24.0, 1000.0, 0.5), HistogramBin::default()];
        let pieces = line_pieces(&bins, AREA, &look(ScopeColors::Level));
        // 0 dB is 12 below the top edge.
        let expected = [
            [Point::new(100.0, 86.0), Point::new(150.0, 110.0)],
            [Point::new(150.0, 110.0), Point::new(200.0, 158.0)],
        ];
        assert_eq!(pieces.len(), 2);
        for (piece, [from, to]) in pieces.iter().zip(expected) {
            assert!(
                piece.from.distance(from) < 1.0e-3 && piece.to.distance(to) < 1.0e-3,
                "{piece:?}"
            );
            assert!(AREA.expand(1.0e-3).contains(piece.from));
        }
    }

    /// Silence and content below the range draw nothing.
    #[test]
    fn inaudible_content_draws_nothing() {
        let quiet = [HistogramBin::default(), bin(-49.0, 100.0, 1.0), HistogramBin::default()];
        assert_eq!(line_pieces(&quiet, AREA, &look(ScopeColors::Level)), []);
        assert_eq!(
            line_pieces(&[], rectangle(0.0, 0.0, 0.0, 0.0), &look(ScopeColors::Phase)),
            []
        );
    }

    /// The level colors follow the height, and the others the louder end of each piece.
    #[test]
    fn colors_follow_the_content() {
        let bins = [
            bin(-10.0, 100.0, 1.0),
            bin(-30.0, 8000.0, -1.0),
            bin(-20.0, 1000.0, 0.0),
        ];
        let colors = |colors| {
            line_pieces(&bins, AREA, &look(colors))
                .iter()
                .map(|piece| piece.color)
                .collect::<Vec<_>>()
        };
        let level = opaque(level_color(0.1, [1.0, 0.0, 0.0]));
        let first = colors(ScopeColors::Level)[0];
        assert!((first.r - level.r).abs() < 1.0e-4 && (first.g - level.g).abs() < 1.0e-4);
        assert_eq!(
            colors(ScopeColors::Frequency),
            [100.0, 1000.0].map(|frequency| opaque(frequency_color(frequency)))
        );
        assert_eq!(
            colors(ScopeColors::Phase),
            [1.0, 0.0].map(|coherence| opaque(phase_color(coherence)))
        );
    }
}
