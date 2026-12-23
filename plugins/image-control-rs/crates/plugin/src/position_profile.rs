//! Strip beside the spectrogram that shows how the energy spreads between left and right.
//!
//! The analysis worker averages the profile. The strip reads the newest one on each native redraw,
//! and builds its curve again only when the drawn shape changed.

use std::cell::Cell;

use iced::advanced::widget::tree;
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer};
use iced::widget::canvas::{self, Path, Stroke};
use iced::{Border, Element, Event, Length, Point, Rectangle, Size, Theme, mouse};
use iced_baseview as iced;
use image_control_dsp::{POSITION_PROFILE_BINS, PositionProfile};

use super::plot_layout::PlotLayout;
use super::plot_overlay::PlotRenderer;
use super::theme;

/// Opacity of the area under the curve.
const FILL_ALPHA: f32 = 0.45;
/// Corner radius of the strip.
const STRIP_RADIUS: f32 = 6.0;

/// Reach of each bin across the strip, from zero to one.
pub(super) type Shares = [f32; POSITION_PROFILE_BINS];

/// Position profile in its strip of the spectrogram section.
struct ProfileStrip<Read> {
    /// Places the strip in the section.
    layout: PlotLayout,
    /// Reads the reach of each bin in the newest profile.
    read: Read,
}

/// Drawn profile and its retained curve.
struct StripState<Renderer: PlotRenderer> {
    /// Reach of each bin in the retained curve.
    shares: Shares,
    /// Size that the retained curve was built for.
    size: Cell<Size>,
    /// Retained curve.
    curve: canvas::Cache<Renderer>,
}

impl<Message, Renderer, Read> Widget<Message, Theme, Renderer> for ProfileStrip<Read>
where
    Renderer: PlotRenderer + 'static,
    Read: Fn() -> Shares,
{
    /// Identifies the retained curve.
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<StripState<Renderer>>()
    }

    /// Starts without a curve.
    fn state(&self) -> tree::State {
        tree::State::new(StripState::<Renderer>::default())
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
        let state = tree.state.downcast_mut::<StripState<Renderer>>();
        let shares = (self.read)();
        if shares.iter().ne(&state.shares) {
            state.shares = shares;
            state.curve.clear();
        }
    }

    /// Draws a filled curve on the dark background of the plot in every theme.
    fn draw(
        &self,
        tree: &tree::Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let Some(strip) = self.layout.profile(layout.bounds()) else {
            return;
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds: strip,
                border: Border::default().rounded(STRIP_RADIUS),
                ..renderer::Quad::default()
            },
            theme::PLOT.window,
        );
        let state = tree.state.downcast_ref::<StripState<Renderer>>();
        if state.shares.iter().all(|share| *share <= 0.0) {
            return;
        }
        if state.size.replace(strip.size()) != strip.size() {
            state.curve.clear();
        }
        let geometry = state.curve.draw(renderer, strip.size(), |frame| {
            let outline = Path::new(|path| {
                path.move_to(Point::ORIGIN);
                for point in curve_points(&state.shares, strip.size()) {
                    path.line_to(point);
                }
                path.line_to(Point::new(0.0, strip.height));
                path.close();
            });
            frame.fill(&outline, theme::PLOT.accent.scale_alpha(FILL_ALPHA));
            frame.stroke(
                &outline,
                Stroke::default().with_color(theme::PLOT.accent).with_width(1.0),
            );
        });
        renderer.with_translation(iced::Vector::new(strip.x, strip.y), |renderer| {
            renderer.draw_geometry(geometry);
        });
    }
}

impl<Renderer: PlotRenderer> Default for StripState<Renderer> {
    /// Starts without a curve.
    fn default() -> Self {
        Self {
            shares: [0.0; POSITION_PROFILE_BINS],
            size: Cell::new(Size::ZERO),
            curve: canvas::Cache::new(),
        }
    }
}

/// Shows the profile that a function reads in the strip that a plot layout reserves.
pub(super) fn position_profile<'a, Message: 'a, Renderer>(
    layout: PlotLayout,
    read: impl Fn() -> Shares + 'a,
) -> Element<'a, Message, Theme, Renderer>
where
    Renderer: PlotRenderer + 'static,
{
    Element::new(ProfileStrip { layout, read })
}

/// Returns the curve in a strip of a size, from full left at the top to full right at the bottom.
/// It starts at the side next to the plot, and reaches further where more energy sits.
fn curve_points(shares: &Shares, size: Size) -> impl Iterator<Item = Point> {
    shares
        .iter()
        .enumerate()
        .map(move |(bin, share)| Point::new(share * size.width, PositionProfile::bin_position(bin) * size.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The curve spans the strip from the left channel at the top to the right channel at the bottom.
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
    }
}
