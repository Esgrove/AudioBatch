//! Guide lines and labels over the picture of each display, in the colors of the plot, which are dark in every theme.

use std::f32::consts::{PI, TAU};

use iced::advanced::{graphics::geometry, text};
use iced::widget::canvas::{Frame, Path, Stroke, path};
use iced::{Color, Point, Rectangle};
use iced_baseview as iced;
use ms_control_dsp::scope::ScopeDisplay;
use plugin_shared_framework::MeterRange;
use plugin_shared_ui::drawing::{LineStyle, draw_line, fill};
use plugin_shared_ui::theme::{ANNOTATION_SIZE, MONO, PLOT};

use super::geometry::{PaneGeometry, guide_levels, history_lanes, level_y};

/// Opacity of the guide lines, which blend in linear light and so look brighter than their number.
const GUIDE_ALPHA: f32 = 0.07;
/// Opacity of the labels.
const LABEL_ALPHA: f32 = 0.6;
/// Places of the vertical guides of the position histogram as shares of its width.
const POSITION_GUIDES: [f32; 3] = [0.25, 0.5, 0.75];

/// Draws the guide lines of a pane.
pub fn draw_guides<Renderer: geometry::Renderer>(
    renderer: &mut Renderer,
    pane: &PaneGeometry,
    plot: Rectangle,
    range: MeterRange,
) {
    match pane.display {
        ScopeDisplay::Lissajous => {
            let square = pane.square();
            let (right, bottom) = (square.x + square.width, square.y + square.height);
            let lines = [
                (square.position(), Point::new(right, bottom)),
                (Point::new(right, square.y), Point::new(square.x, bottom)),
                (Point::new(pane.origin.x, square.y), Point::new(pane.origin.x, bottom)),
                (Point::new(square.x, pane.origin.y), Point::new(right, pane.origin.y)),
            ];
            let lines = lines.map(|(from, to)| Path::line(from, to));
            stroke(renderer, plot, lines);
        }
        ScopeDisplay::PolarSample | ScopeDisplay::PolarLevel => {
            let mut disc = path::Builder::new();
            disc.arc(half_circle(pane.origin, pane.radius));
            disc.close();
            let channels = pane.channel_ends().map(|end| Path::line(pane.origin, end));
            let levels = (pane.display == ScopeDisplay::PolarLevel).then(|| guide_levels(range));
            let rings = levels.into_iter().flatten().map(|decibels| {
                let radius = pane.radius * range.proportion(f32::from(decibels));
                Path::new(|ring| ring.arc(half_circle(pane.origin, radius)))
            });
            stroke(
                renderer,
                plot,
                std::iter::once(disc.build()).chain(channels).chain(rings),
            );
        }
        ScopeDisplay::MidSideHistory => {
            let lanes = history_lanes(pane.area);
            let between = (lanes.mid.y + lanes.mid.height).midpoint(lanes.side.y);
            fill(renderer, row(pane.area, between - 0.5), guide_color());
            // Full scale is the one level that every meter range is read against.
            for lane in [lanes.mid, lanes.side] {
                if range.bottom() < 0 && range.top() > 0 {
                    fill(renderer, row(lane, level_y(lane, range, 0.0)), guide_color());
                }
            }
        }
        ScopeDisplay::PositionHistogram => {
            for share in POSITION_GUIDES {
                let line = Rectangle {
                    x: share.mul_add(pane.area.width, pane.area.x),
                    width: 1.0,
                    ..pane.area
                };
                fill(renderer, line, guide_color());
            }
            for decibels in guide_levels(range) {
                let y = level_y(pane.area, range, f32::from(decibels));
                fill(renderer, row(pane.area, y), guide_color());
            }
        }
    }
}

/// Draws the labels of a pane.
pub fn draw_labels<Renderer: text::Renderer<Font = iced::Font>>(
    renderer: &mut Renderer,
    pane: &PaneGeometry,
    range: MeterRange,
    history_seconds: f64,
    clip: &Rectangle,
) {
    let style = LineStyle {
        font: MONO,
        size: ANNOTATION_SIZE,
        color: PLOT.text.scale_alpha(LABEL_ALPHA),
        alignment: text::Alignment::Center,
    };
    for label in pane.labels(range, history_seconds) {
        draw_line(renderer, label.text, label.bounds, style, clip);
    }
}

/// Strokes guide lines in the coordinates of the window.
fn stroke<Renderer: geometry::Renderer>(
    renderer: &mut Renderer,
    plot: Rectangle,
    lines: impl IntoIterator<Item = Path>,
) {
    let mut frame = Frame::with_bounds(renderer, plot);
    let style = Stroke::default().with_color(guide_color()).with_width(1.0);
    for line in lines {
        frame.stroke(&line, style);
    }
    renderer.draw_geometry(frame.into_geometry());
}

/// Returns the upper half of a circle, from its left end to its right end.
fn half_circle(center: Point, radius: f32) -> path::Arc {
    path::Arc {
        center,
        radius,
        start_angle: PI.into(),
        end_angle: TAU.into(),
    }
}

/// Returns a line of one unit across an area.
const fn row(area: Rectangle, y: f32) -> Rectangle {
    Rectangle { y, height: 1.0, ..area }
}

/// Returns the color of the guide lines.
fn guide_color() -> Color {
    PLOT.text.scale_alpha(GUIDE_ALPHA)
}
