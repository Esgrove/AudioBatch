//! Everything over the picture of the scope as one widget:
//! the guides and labels of the displays, the grid, and the pointer that selects and expands a quadrant.
//! It also runs the analysis once for every frame, whether or not a display draws particles.

use std::cell::RefCell;
use std::rc::Rc;

use iced::advanced::graphics::geometry;
use iced::advanced::widget::tree;
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse::Click, mouse::click, renderer, text};
use iced::{Border, Color, Element, Event, Length, Rectangle, Size, Theme, mouse};
use iced_baseview as iced;
use ms_control_dsp::scope::{ScopeDisplay, ScopePane};
use plugin_shared_framework::MeterRange;
use plugin_shared_ui::drawing::{draw_readout, fill};
use plugin_shared_ui::theme::{CONTROL_RADIUS, PLOT};

use super::super::Message;
use super::ScopeMessage;
use super::card_layout::{grid_columns, quadrant_area, quadrant_at};
use super::feed::ScopeFeed;
use super::geometry::{PaneGeometry, SIDE_SOLO_TEXT, frame_rate_area, side_solo_area};
use super::guides::{draw_guides, draw_labels};
use super::histogram_line::draw_histogram;
use super::history_lanes::{ReadingLook, draw_history};
use crate::editor_preferences::SCOPE_QUADRANT_COUNT;

/// Opacity of the lines between the quadrants of the grid, which blend in linear light like the guides.
const SEPARATOR_ALPHA: f32 = 0.16;
/// Opacity of the outline of the selected quadrant.
const SELECTION_ALPHA: f32 = 0.12;
/// Distance of the outline from the edges of the selected quadrant.
const SELECTION_INSET: f32 = 2.0;

/// Draws everything over the picture of the scope, and turns presses into messages.
pub struct ScopePlot {
    /// Analysis of the open scope.
    pub feed: Rc<RefCell<ScopeFeed>>,
    /// Shown displays with their places.
    pub panes: Vec<ScopePane>,
    /// Levels at the ends of the level displays.
    pub range: MeterRange,
    /// Seconds that the history shows.
    pub history_seconds: f64,
    /// Whether the area below the lines is filled densely.
    pub is_solid: bool,
    /// Whether the output has readings to show. A mono output has none.
    pub has_image: bool,
    /// Whether the plot shows the frame rate.
    pub shows_frame_rate: bool,
    /// Whether the output is Side alone, which the plot names.
    pub is_side_soloed: bool,
    /// Selected quadrant of the grid, or nothing for a single display.
    pub selected: Option<usize>,
}

/// Input state of a plot.
#[derive(Default)]
struct PlotState {
    /// Latest press, which tells a double click.
    click: Option<Click>,
}

impl ScopePlot {
    /// Draws the lines of a display without particles, which are empty before the first audio.
    fn draw_readings(&self, renderer: &mut impl geometry::Renderer, pane: &PaneGeometry) {
        let feed = self.feed.borrow();
        let analysis = feed.analysis();
        let settings = analysis.settings();
        let look = ReadingLook {
            span_seconds: self.history_seconds,
            range: self.range,
            colors: settings.colors,
            alert_color: settings.alert_color,
            is_solid: self.is_solid,
        };
        match pane.display {
            ScopeDisplay::MidSideHistory => {
                if let Some(history) = analysis.history() {
                    draw_history(renderer, history, pane.area, &look);
                }
            }
            ScopeDisplay::PositionHistogram => {
                if let Some(histogram) = analysis.histogram() {
                    draw_histogram(renderer, &histogram.bins(), pane.area, &look);
                }
            }
            ScopeDisplay::Lissajous | ScopeDisplay::PolarSample | ScopeDisplay::PolarLevel => {}
        }
    }

    /// Draws the lines between the quadrants and a quiet outline around the selected one.
    fn draw_grid(renderer: &mut impl iced::advanced::Renderer, plot: Rectangle, selected: usize) {
        let color = PLOT.text.scale_alpha(SEPARATOR_ALPHA);
        let columns = grid_columns(plot.size());
        for column in 1..columns {
            let vertical = Rectangle {
                x: quadrant_area(plot, column).x - 0.5,
                width: 1.0,
                ..plot
            };
            fill(renderer, vertical, color);
        }
        for row in 1..SCOPE_QUADRANT_COUNT / columns {
            let horizontal = Rectangle {
                y: quadrant_area(plot, row * columns).y - 0.5,
                height: 1.0,
                ..plot
            };
            fill(renderer, horizontal, color);
        }
        renderer.fill_quad(
            renderer::Quad {
                bounds: quadrant_area(plot, selected).shrink(SELECTION_INSET),
                border: Border {
                    color: PLOT.text_strong.scale_alpha(SELECTION_ALPHA),
                    width: 1.0,
                    radius: CONTROL_RADIUS.into(),
                },
                ..renderer::Quad::default()
            },
            Color::TRANSPARENT,
        );
    }
}

impl<Renderer> Widget<Message, Theme, Renderer> for ScopePlot
where
    Renderer: geometry::Renderer + text::Renderer<Font = iced::Font>,
{
    /// Identifies the input state of a plot.
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<PlotState>()
    }

    /// Starts without a press.
    fn state(&self) -> tree::State {
        tree::State::new(PlotState::default())
    }

    /// Fills the place of the plot.
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    /// Takes all the space that the card gives.
    fn layout(&mut self, _: &mut tree::Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    /// Analyzes the audio of a frame, and requests the next frame only while the picture moves.
    /// Selects the quadrant below a press, and shows the display below a double click alone, or the grid again.
    /// The press stays free, so the card around the plot takes the focus.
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
        match event {
            Event::Window(iced::window::Event::RedrawRequested(now)) => {
                let mut feed = self.feed.borrow_mut();
                feed.advance(*now);
                if feed.is_running() {
                    shell.request_redraw();
                }
                return;
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {}
            _ => return,
        }
        let state = tree.state.downcast_mut::<PlotState>();
        let Some(position) = cursor.position_over(layout.bounds()) else {
            state.click = None;
            return;
        };
        let click = Click::new(position, mouse::Button::Left, state.click);
        state.click = Some(click);
        let quadrant = quadrant_at(layout.bounds(), position);
        if self.selected.is_some_and(|selected| selected != quadrant) {
            shell.publish(Message::Scope(ScopeMessage::Select(quadrant)));
        }
        if click.kind() == click::Kind::Double {
            shell.publish(Message::Scope(ScopeMessage::Expand(quadrant)));
        }
    }

    /// Draws over the picture in the colors of the plot, which are dark in every theme.
    fn draw(
        &self,
        _: &tree::Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let plot = layout.bounds();
        let Some(clip) = plot.intersection(viewport) else {
            return;
        };
        let panes: Vec<_> = self.panes.iter().map(|pane| PaneGeometry::new(pane, plot)).collect();
        for pane in &panes {
            draw_guides(renderer, pane, plot, self.range);
            if self.has_image {
                self.draw_readings(renderer, pane);
            }
        }
        let rate = self.feed.borrow().frames_per_second().filter(|_| self.shows_frame_rate);
        let mut covered = Vec::new();
        covered.extend(rate.map(|_| frame_rate_area(plot)));
        covered.extend(self.is_side_soloed.then(|| side_solo_area(plot)));
        // The lines of the readings have layers of their own, which the labels have to cover.
        renderer.with_layer(clip, |renderer| {
            for pane in &panes {
                let labels = pane.labels(self.range, self.history_seconds, &covered);
                draw_labels(renderer, labels, &clip);
            }
            if let Some(selected) = self.selected {
                Self::draw_grid(renderer, plot, selected);
            }
            if let Some(rate) = rate {
                draw_readout(renderer, format!("{rate:.0} FPS"), frame_rate_area(plot), &clip);
            }
            if self.is_side_soloed {
                draw_readout(renderer, SIDE_SOLO_TEXT.into(), side_solo_area(plot), &clip);
            }
        });
    }
}

impl<'a, Renderer> From<ScopePlot> for Element<'a, Message, Theme, Renderer>
where
    Renderer: geometry::Renderer + text::Renderer<Font = iced::Font> + 'a,
{
    /// Converts for any renderer, including the event-only one of the tests.
    fn from(plot: ScopePlot) -> Self {
        Self::new(plot)
    }
}

#[cfg(test)]
mod tests {
    use iced::Point;
    use ms_control_dsp::StripProcessor;
    use ms_control_dsp::scope::ScopeSettings;
    use plugin_shared_ui::particles::ParticleAppearance;
    use plugin_shared_ui::test_support::Driver;

    use super::*;

    /// Returns a plot of a stopped scope with a selected quadrant.
    fn plot(selected: Option<usize>) -> ScopePlot {
        let appearance = ParticleAppearance {
            persistence_seconds: 0.3,
            solid_rendering: false,
        };
        let feed = ScopeFeed::new(StripProcessor::new().shared(), ScopeSettings::default(), appearance);
        ScopePlot {
            feed: Rc::new(RefCell::new(feed)),
            panes: Vec::new(),
            range: MeterRange::default(),
            history_seconds: 10.0,
            is_solid: false,
            has_image: true,
            shows_frame_rate: false,
            is_side_soloed: false,
            selected,
        }
    }

    /// Returns the quadrant of every selection and expansion among messages.
    fn quadrants(messages: &[Message]) -> Vec<(&'static str, usize)> {
        messages
            .iter()
            .map(|message| match message {
                Message::Scope(ScopeMessage::Select(quadrant)) => ("select", *quadrant),
                Message::Scope(ScopeMessage::Expand(quadrant)) => ("expand", *quadrant),
                _ => unreachable!("a plot only selects and expands"),
            })
            .collect()
    }

    /// A press selects another quadrant once, and a second one at the same place expands it.
    #[test]
    fn presses_select_and_double_clicks_expand() {
        // The test window of 400 by 160 has the grid in one row.
        let mut driver = Driver::new(plot(Some(0)).into());
        assert!(driver.click(Point::new(50.0, 40.0)).is_empty());
        assert_eq!(quadrants(&driver.click(Point::new(350.0, 120.0))), [("select", 3)]);
        driver.rebuild(plot(Some(3)).into());
        assert_eq!(quadrants(&driver.click(Point::new(350.0, 120.0))), [("expand", 3)]);
    }

    /// A single display has no quadrant to select, and a double click returns to the grid.
    #[test]
    fn a_single_display_only_expands() {
        let mut driver = Driver::new(plot(None).into());
        assert!(driver.click(Point::new(150.0, 40.0)).is_empty());
        assert_eq!(quadrants(&driver.click(Point::new(150.0, 40.0))), [("expand", 1)]);
    }
}
