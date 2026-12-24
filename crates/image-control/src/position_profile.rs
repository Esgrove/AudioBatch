//! Curve over the left end of the spectrogram that shows how the energy spreads between left and right.
//!
//! The analysis worker averages the profile. The widget reads the newest one on each native redraw,
//! and builds its curve again only when the drawn shape changed.

use std::cell::Cell;

use iced::advanced::widget::tree;
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer};
use iced::widget::canvas::{self, Path, Stroke};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, mouse};
use iced_baseview as iced;
use image_control_dsp::{FrequencyScale, POSITION_PROFILE_BINS, PositionProfile};

use super::plot_layout::PlotLayout;
use super::plot_overlay::{self, PlotRenderer};
use super::theme;

/// Opacity of the area under the curve.
const FILL_ALPHA: f32 = 0.3;
/// Opacity of the curve.
const LINE_ALPHA: f32 = 0.8;
/// Opacity of the level lines.
const TICK_ALPHA: f32 = 0.35;
/// Distance between two level ticks, in decibels.
const TICK_STEP: f32 = 12.0;
/// Distance between two level ticks where the smaller step would crowd them, in decibels.
const WIDE_TICK_STEP: f32 = 24.0;
/// Largest range that uses the smaller tick step, in decibels.
const MAX_FINE_TICK_RANGE: f32 = 48.0;
/// Smallest distance between two ticks.
const MIN_TICK_DISTANCE: f32 = 8.0;
/// Smallest distance between two labelled ticks.
const MIN_LABEL_DISTANCE: f32 = 22.0;
/// Space between the level labels and the bottom of the plot.
const LABEL_INSET: f32 = 4.0;

/// Reach of each bin across the profile's place, from zero to one.
pub(super) type Shares = [f32; POSITION_PROFILE_BINS];

/// Position profile in its place in the spectrogram section.
struct ProfileCurve<Read> {
    /// Places the plot in the section.
    layout: PlotLayout,
    /// Frequency axis, which decides how much of the plot the profile covers.
    scale: FrequencyScale,
    /// Level range in decibels below the peak, which places the ticks.
    range_decibels: f32,
    /// Reads the reach of each bin in the newest profile.
    read: Read,
}

/// Drawn profile and its retained curve.
struct CurveState<Renderer: PlotRenderer> {
    /// Reach of each bin in the retained curve.
    shares: Shares,
    /// Size that the retained curve was built for.
    size: Cell<Size>,
    /// Retained curve.
    curve: canvas::Cache<Renderer>,
}

/// Level below the peak of the profile that a line marks.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tick {
    /// Level relative to the peak in decibels, below zero.
    decibels: f32,
    /// How far the level reaches across the profile, from zero to one.
    share: f32,
    /// Whether the line has room for its label.
    labelled: bool,
}

/// Part of the curve between two neighbouring bins, as a Bézier curve.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CurveSegment {
    /// Point at the first bin.
    start: Point,
    /// Control points after the first and before the second bin.
    controls: [Point; 2],
    /// Point at the second bin.
    end: Point,
}

impl<Message, Renderer, Read> Widget<Message, Theme, Renderer> for ProfileCurve<Read>
where
    Renderer: PlotRenderer + 'static,
    Read: Fn() -> Shares,
{
    /// Identifies the retained curve.
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<CurveState<Renderer>>()
    }

    /// Starts without a curve.
    fn state(&self) -> tree::State {
        tree::State::new(CurveState::<Renderer>::default())
    }

    /// Fills the section, like the plot guides.
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    /// Fills the section, like the plot guides.
    fn layout(&mut self, _: &mut tree::Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    /// Takes the newest profile on a native redraw. The spectrogram schedules the redraws.
    /// A decaying profile keeps its shape, so its curve stays until it fades out.
    fn update(
        &mut self,
        tree: &mut tree::Tree,
        event: &Event,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        _: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        if !matches!(event, Event::Window(iced::window::Event::RedrawRequested(_))) {
            return;
        }
        let state = tree.state.downcast_mut::<CurveState<Renderer>>();
        let shares = (self.read)();
        if shares.iter().ne(&state.shares) {
            state.shares = shares;
            state.curve.clear();
        }
    }

    /// Draws a translucent filled curve, so what lies under it stays visible.
    fn draw(
        &self,
        tree: &tree::Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(area) = self.layout.profile(layout.bounds(), self.scale) else {
            return;
        };
        self.draw_ticks(renderer, layout.bounds(), area, viewport);
        let state = tree.state.downcast_ref::<CurveState<Renderer>>();
        if state.shares.iter().all(|share| *share <= 0.0) {
            return;
        }
        if state.size.replace(area.size()) != area.size() {
            state.curve.clear();
        }
        let geometry = state.curve.draw(renderer, area.size(), |frame| {
            let segments = curve_segments(&state.shares, area.size());
            let outline = Path::new(|path| {
                path.move_to(Point::ORIGIN);
                for segment in &segments {
                    path.line_to(segment.start);
                    path.bezier_curve_to(segment.controls[0], segment.controls[1], segment.end);
                }
                path.line_to(Point::new(0.0, area.height));
                path.close();
            });
            // Without energy the curve lies on the left edge of the plot, which a line would trace.
            let line = Path::new(|path| {
                for segment in segments
                    .iter()
                    .filter(|segment| segment.start.x > 0.0 || segment.end.x > 0.0)
                {
                    path.move_to(segment.start);
                    path.bezier_curve_to(segment.controls[0], segment.controls[1], segment.end);
                }
            });
            frame.fill(&outline, theme::PLOT.accent.scale_alpha(FILL_ALPHA));
            frame.stroke(
                &line,
                Stroke::default()
                    .with_color(theme::PLOT.accent.scale_alpha(LINE_ALPHA))
                    .with_width(1.0),
            );
        });
        renderer.with_translation(iced::Vector::new(area.x, area.y), |renderer| {
            renderer.draw_geometry(geometry);
        });
    }
}

impl<Read> ProfileCurve<Read> {
    /// Draws the levels as faint lines in the colour of the profile, which tells them from the grid,
    /// with their distance from the peak in decibels at the bottom.
    fn draw_ticks(&self, renderer: &mut impl PlotRenderer, section: Rectangle, area: Rectangle, viewport: &Rectangle) {
        let bottom = self.layout.profile_label_bottom(section) - LABEL_INSET;
        for tick in ticks(self.range_decibels, area.width) {
            let x = tick.share.mul_add(area.width, area.x);
            let line = Rectangle::new(Point::new(x.round(), area.y), Size::new(1.0, area.height));
            plot_overlay::line(renderer, line, area, theme::PLOT.accent.scale_alpha(TICK_ALPHA));
            if tick.labelled {
                let label = format!("{:.0}", tick.decibels);
                let size = plot_overlay::label_size(&label);
                let place = Point::new((x - size.width - 1.0).max(area.x + 1.0), bottom - size.height);
                let color = theme::PLOT.accent.scale_alpha(LINE_ALPHA);
                plot_overlay::label_at(renderer, label, Rectangle::new(place, size), color, viewport);
            }
        }
    }
}

impl<Renderer: PlotRenderer> Default for CurveState<Renderer> {
    /// Starts without a curve.
    fn default() -> Self {
        Self {
            shares: [0.0; POSITION_PROFILE_BINS],
            size: Cell::new(Size::ZERO),
            curve: canvas::Cache::new(),
        }
    }
}

/// Shows the profile that a function reads over the left end of the plot.
pub(super) fn position_profile<'a, Message: 'a, Renderer>(
    layout: PlotLayout,
    scale: FrequencyScale,
    range_decibels: f32,
    read: impl Fn() -> Shares + 'a,
) -> Element<'a, Message, Theme, Renderer>
where
    Renderer: PlotRenderer + 'static,
{
    Element::new(ProfileCurve {
        layout,
        scale,
        range_decibels,
        read,
    })
}

/// Returns the levels to mark across a profile of a width, from the peak down.
/// The peak and the end of the range are the edges of the profile, so they have no tick.
fn ticks(range_decibels: f32, width: f32) -> Vec<Tick> {
    let distance = |decibels: f32| decibels / range_decibels * width;
    let is_fine = range_decibels <= MAX_FINE_TICK_RANGE && distance(TICK_STEP) >= MIN_TICK_DISTANCE;
    let step = if is_fine { TICK_STEP } else { WIDE_TICK_STEP };
    if distance(step) < MIN_TICK_DISTANCE {
        return Vec::new();
    }
    // Crowded labels keep to the round steps, unless the range has none.
    let every_label = distance(step) >= MIN_LABEL_DISTANCE || range_decibels <= WIDE_TICK_STEP;
    (1..=u8::MAX)
        .map(|index| f32::from(index) * step)
        .take_while(|&level| level < range_decibels)
        .map(|level| Tick {
            decibels: -level,
            share: 1.0 - level / range_decibels,
            labelled: every_label || level % WIDE_TICK_STEP == 0.0,
        })
        .collect()
}

/// Returns the curve in a place of a size, from full left at the top to full right at the bottom.
/// It starts at the left edge of the plot, and reaches further where more energy sits.
fn curve_points(shares: &Shares, size: Size) -> impl Iterator<Item = Point> {
    shares
        .iter()
        .enumerate()
        .map(move |(bin, share)| Point::new(share * size.width, PositionProfile::bin_position(bin) * size.height))
}

/// Returns the smooth curve through the points of every bin.
fn curve_segments(shares: &Shares, size: Size) -> Vec<CurveSegment> {
    let slopes = PositionProfile::slopes(shares);
    let points: Vec<Point> = curve_points(shares, size).collect();
    points
        .array_windows()
        .zip(slopes.array_windows())
        .map(|(&[start, end], [first, second])| {
            let third = size.width / 3.0;
            let control = (end.y - start.y) / 3.0;
            CurveSegment {
                start,
                controls: [
                    Point::new(first.mul_add(third, start.x), start.y + control),
                    Point::new(second.mul_add(-third, end.x), end.y - control),
                ],
                end,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ticks stand 12 dB apart, or 24 dB where that crowds them, and labels keep to where they fit.
    #[test]
    fn ticks_divide_the_range_and_label_where_there_is_room() {
        let levels = |range, width| -> Vec<(f32, bool)> {
            ticks(range, width)
                .into_iter()
                .map(|tick| {
                    assert!((tick.share - (1.0 + tick.decibels / range)).abs() < 1.0e-6);
                    (tick.decibels, tick.labelled)
                })
                .collect()
        };
        assert_eq!(levels(24.0, 54.0), [(-12.0, true)]);
        assert_eq!(levels(36.0, 54.0), [(-12.0, false), (-24.0, true)]);
        assert_eq!(levels(36.0, 90.0), [(-12.0, true), (-24.0, true)]);
        assert_eq!(levels(48.0, 54.0), [(-12.0, false), (-24.0, true), (-36.0, false)]);
        assert_eq!(levels(60.0, 54.0), [(-24.0, true), (-48.0, true)]);
        assert_eq!(levels(48.0, 24.0), [(-24.0, true)]);
        assert_eq!(levels(60.0, 12.0), []);
    }

    /// The curve spans its place from the left channel at the top to the right channel at the bottom.
    #[test]
    fn the_curve_runs_from_left_at_the_top_to_right_at_the_bottom() {
        let mut shares = [0.0; POSITION_PROFILE_BINS];
        shares[0] = 1.0;
        shares[POSITION_PROFILE_BINS - 1] = 0.5;
        let points: Vec<Point> = curve_points(&shares, Size::new(46.0, 254.0)).collect();
        assert_eq!(points.len(), POSITION_PROFILE_BINS);
        assert_eq!(points[0], Point::new(46.0, 0.0));
        assert_eq!(points[1], Point::new(0.0, 2.0));
        assert_eq!(points[POSITION_PROFILE_BINS - 1], Point::new(23.0, 254.0));
        let segments = curve_segments(&shares, Size::new(46.0, 254.0));
        assert_eq!(segments.len(), POSITION_PROFILE_BINS - 1);
        assert_eq!((segments[0].start, segments[0].end), (points[0], points[1]));
        assert_eq!(segments[1].controls.map(|control| control.x), [0.0, 0.0]);
    }
}
