//! Correlation and width history lanes, one per band, drawn from the editor's shared stereo history.
//!
//! The feed samples the published meter readings once per native frame, whichever lane redraws first,
//! and the lanes draw retained buckets grouped into bins of at least one pixel,
//! so their cost follows the lane width rather than the span.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer, text, widget::tree};
use iced::widget::canvas::{self, LineCap, LineJoin, Path, Stroke};
use iced::{Border, Color, Element, Event, Length, Point, Rectangle, Size, Theme, mouse};
use iced_baseview as iced;
use image_control_dsp::{CorrelationSnapshot, HistoryTraces, SharedState, StereoReading};

use super::{layout as editor_layout, theme};
use crate::stereo_history::{
    BAND_COUNT, HISTORY_BUCKET_SECONDS, HistoryBin, StereoHistory, StereoHistoryBucket, history_bins,
};

/// Highest measured width the lanes plot. Wider readings sit on the top edge with an over-range marker.
pub(super) const WIDTH_DISPLAY_MAX: f32 = 2.0;
/// Vertical margin around the header and the plot.
const VERTICAL_MARGIN: f32 = 2.0;
/// Height of the readout header above the plot.
const HEADER_HEIGHT: f32 = 15.0;
/// Vertical inset of the traces inside the plot, so the extremes stay visible.
const TRACE_INSET: f32 = 3.0;
/// Height of the over-range marker on the top edge of the plot.
const OVER_RANGE_MARKER_HEIGHT: f32 = 3.0;
/// Font size of the readouts.
const READOUT_SIZE: f32 = 11.0;
/// Stroke width of the traces.
const TRACE_THICKNESS: f32 = 1.5;
/// Opacity of the minimum and maximum envelopes behind the traces.
const ENVELOPE_ALPHA: f32 = 0.28;
/// Corner radius of the plot background.
const PLOT_RADIUS: f32 = 3.0;
/// Shortest time without new audio readings before the lanes treat the meters as unavailable.
const MINIMUM_EXPIRY: Duration = Duration::from_millis(250);

/// Samples the published meter readings into the editor's stereo history once per native frame.
/// The editor owns it and shares it with every lane, which advance it from their redraws.
pub struct HistoryFeed {
    /// Published meter readings, read without locking audio processing.
    shared: Arc<SharedState>,
    /// Recorded readings of every band and the full band.
    history: StereoHistory,
    /// Frame time of the latest push, so lanes redrawing in the same frame push once.
    updated: Option<Instant>,
    /// Monitoring generation of the recorded readings, so a lifecycle change clears them.
    generation: Option<u64>,
    /// Latest audio progress the feed observed.
    revision: Option<u64>,
    /// Frame time at which the audio progress last advanced.
    revised: Option<Instant>,
}

/// Readout strings of a lane's latest bucket, empty when its reading is unavailable or no longer current.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct LaneReadout {
    /// Signed correlation with two decimals, such as "+0.25".
    pub correlation: Option<String>,
    /// Measured width with two decimals, or "Side only" when only Side had power.
    pub width: Option<String>,
}

/// Areas that map readings to positions, the time to x mapping, and the readings a lane plots.
#[derive(Clone, Copy, Debug)]
pub(super) struct LaneGeometry {
    /// Plot area below the readout header.
    pub plot: Rectangle,
    /// Plot area inset vertically, so the extremes of the traces stay visible.
    pub trace: Rectangle,
    /// History clock at the right edge of the plot, in seconds.
    pub now_seconds: f64,
    /// Seconds of history per pixel.
    pub seconds_per_pixel: f64,
    /// Readings the lane plots.
    pub traces: HistoryTraces,
}

/// Envelopes, over-range markers, and trace polylines of one lane frame, in absolute positions.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct LaneShapes {
    /// Correlation minimum to maximum envelopes.
    pub correlation_envelopes: Vec<Rectangle>,
    /// Measured width minimum to maximum envelopes.
    pub width_envelopes: Vec<Rectangle>,
    /// Markers on the top edge where the measured width exceeds the plotted range.
    pub over_range: Vec<Rectangle>,
    /// Connected runs of the latest correlation of each bin.
    pub correlation: Vec<Vec<Point>>,
    /// Connected runs of the latest measured width of each bin.
    pub width: Vec<Vec<Point>>,
}

/// Read-only lane of one band's correlation and width history, scrolling with the newest reading on the right.
pub(super) struct HistoryLane {
    feed: Rc<RefCell<HistoryFeed>>,
    meter: usize,
    traces: HistoryTraces,
    span_seconds: f64,
}

/// One frame's readings of every meter.
struct Readings {
    bands: [StereoReading; BAND_COUNT],
    full_band: StereoReading,
}

impl HistoryFeed {
    /// Starts an empty history that reads the given publications.
    pub fn new(shared: Arc<SharedState>) -> Self {
        Self {
            shared,
            history: StereoHistory::new(),
            updated: None,
            generation: None,
            revision: None,
            revised: None,
        }
    }

    /// Pushes the current readings once per frame time, clearing the history when the monitoring generation changes.
    /// Readings that audio has not refreshed within the meter expiry, with a 250 ms minimum, count as unavailable,
    /// so stopped audio leaves a gap rather than repeating its last values.
    pub fn advance(&mut self, now: Instant) {
        if self.updated == Some(now) {
            return;
        }
        let snapshot = self.shared.correlation_snapshot();
        if self.generation != Some(snapshot.generation) {
            self.clear();
            self.generation = Some(snapshot.generation);
        }
        if self.revision != Some(snapshot.revision) {
            self.revision = Some(snapshot.revision);
            self.revised = Some(now);
        }
        let expiry = Duration::from_secs_f32(self.shared.correlation_expiry_seconds()).max(MINIMUM_EXPIRY);
        let current = self
            .revised
            .is_some_and(|revised| now.saturating_duration_since(revised) < expiry);
        let elapsed = self
            .updated
            .map_or(0.0, |updated| now.saturating_duration_since(updated).as_secs_f64());
        self.updated = Some(now);
        let readings = if current {
            Readings::of(&snapshot)
        } else {
            Readings::UNAVAILABLE
        };
        self.history.push(readings.bands, readings.full_band, elapsed);
    }

    /// Forgets the recorded readings and the frame clock, as when the lanes are hidden.
    pub fn clear(&mut self) {
        self.history.clear();
        self.updated = None;
        self.generation = None;
        self.revision = None;
        self.revised = None;
    }

    /// Returns the recorded readings.
    pub const fn history(&self) -> &StereoHistory {
        &self.history
    }
}

impl LaneReadout {
    /// Reads the newest bucket while it still contains recent time, so readouts go blank after the readings stop.
    pub fn latest(history: &StereoHistory, meter: usize) -> Self {
        let Some(bucket) = history
            .series(meter)
            .and_then(|series| series.latest())
            .filter(|bucket| current(bucket, history.now_seconds()))
        else {
            return Self::default();
        };
        Self {
            correlation: bucket.correlation.map(|extent| format!("{:+.2}", extent.last)),
            width: bucket.width.map(|extent| {
                if extent.last.is_infinite() {
                    "Side only".into()
                } else {
                    format!("{:.2}", extent.last)
                }
            }),
        }
    }
}

impl LaneGeometry {
    /// Maps the lane bounds and the shown span to plot positions with the current time at the right edge.
    pub fn new(bounds: Rectangle, now_seconds: f64, span_seconds: f64, traces: HistoryTraces) -> Self {
        let plot = plot_bounds(bounds);
        Self {
            plot,
            trace: Rectangle {
                y: plot.y + TRACE_INSET,
                height: TRACE_INSET.mul_add(-2.0, plot.height).max(0.0),
                ..plot
            },
            now_seconds,
            seconds_per_pixel: span_seconds / f64::from(plot.width.max(1.0)),
            traces,
        }
    }

    /// Returns the x position of a time on the history clock.
    /// Fractional positions let the traces scroll smoothly between pixels.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "Pixel offsets within a lane are far inside the f32 range"
    )]
    fn x(&self, seconds: f64) -> f32 {
        self.plot.x + self.plot.width - ((self.now_seconds - seconds) / self.seconds_per_pixel) as f32
    }

    /// Returns the vertical position of a correlation, from -1 at the bottom to +1 at the top of the trace area.
    fn correlation_y(&self, value: f32) -> f32 {
        (-value * 0.5).mul_add(self.trace.height, self.trace.center_y())
    }

    /// Returns the vertical position of a width, from mono at the bottom to the display maximum at the top.
    fn width_y(&self, value: f32) -> f32 {
        (value.min(WIDTH_DISPLAY_MAX) / WIDTH_DISPLAY_MAX).mul_add(-self.trace.height, self.trace.y + self.trace.height)
    }
}

impl LaneShapes {
    /// Lays out every bin's envelopes and over-range mark across its time,
    /// and extends the traces through its last readings at its centre,
    /// or at the current time for the newest bin that is still filling.
    /// A bin without a reading ends that trace, and a bin after a time gap starts a new run.
    pub fn new(bins: &[HistoryBin], geometry: &LaneGeometry) -> Self {
        let mut shapes = Self::default();
        let mut correlation_open = false;
        let mut width_open = false;
        for bin in bins {
            let left = geometry.x(bin.start_seconds);
            let right = geometry.x(bin.end_seconds.min(geometry.now_seconds));
            let width = (right - left).max(1.0);
            let x = geometry.x(f64::midpoint(bin.start_seconds, bin.end_seconds).min(geometry.now_seconds));
            match bin.width.filter(|_| geometry.traces.shows_width()) {
                Some(extent) => {
                    if extent.maximum > extent.minimum {
                        let top = geometry.width_y(extent.maximum);
                        shapes.width_envelopes.push(Rectangle {
                            x: left,
                            y: top,
                            width,
                            height: geometry.width_y(extent.minimum) - top,
                        });
                    }
                    if extent.maximum > WIDTH_DISPLAY_MAX {
                        shapes.over_range.push(Rectangle {
                            x: left,
                            y: geometry.plot.y,
                            width,
                            height: OVER_RANGE_MARKER_HEIGHT,
                        });
                    }
                    extend(
                        &mut shapes.width,
                        &mut width_open,
                        Point::new(x, geometry.width_y(extent.last)),
                        bin.after_gap,
                    );
                }
                None => width_open = false,
            }
            match bin.correlation.filter(|_| geometry.traces.shows_correlation()) {
                Some(extent) => {
                    if extent.maximum > extent.minimum {
                        let top = geometry.correlation_y(extent.maximum);
                        shapes.correlation_envelopes.push(Rectangle {
                            x: left,
                            y: top,
                            width,
                            height: geometry.correlation_y(extent.minimum) - top,
                        });
                    }
                    extend(
                        &mut shapes.correlation,
                        &mut correlation_open,
                        Point::new(x, geometry.correlation_y(extent.last)),
                        bin.after_gap,
                    );
                }
                None => correlation_open = false,
            }
        }
        shapes
    }
}

impl HistoryLane {
    /// Describes one band's lane. The feed outlives the view that holds the lane.
    pub(super) const fn new(
        feed: Rc<RefCell<HistoryFeed>>,
        meter: usize,
        traces: HistoryTraces,
        span_seconds: f64,
    ) -> Self {
        Self {
            feed,
            meter,
            traces,
            span_seconds,
        }
    }

    /// Draws the readouts above the plot, in yellow and blue, or grey while unavailable.
    fn draw_header<Renderer>(&self, renderer: &mut Renderer, readout: &LaneReadout, bounds: Rectangle, clip: &Rectangle)
    where
        Renderer: text::Renderer<Font = iced::Font>,
    {
        let header = Rectangle {
            y: bounds.y + VERTICAL_MARGIN,
            height: HEADER_HEIGHT,
            ..bounds
        };
        if self.traces.shows_correlation() {
            label(
                renderer,
                format!("Correlation {}", readout.correlation.as_deref().unwrap_or_default()),
                header,
                if readout.correlation.is_some() {
                    theme::YELLOW
                } else {
                    theme::GREY_MIDDLE
                },
                text::Alignment::Left,
                clip,
            );
        }
        if self.traces.shows_width() {
            label(
                renderer,
                format!("Width {}", readout.width.as_deref().unwrap_or_default()),
                header,
                if readout.width.is_some() {
                    theme::BLUE
                } else {
                    theme::GREY_MIDDLE
                },
                if self.traces.shows_correlation() {
                    text::Alignment::Right
                } else {
                    text::Alignment::Left
                },
                clip,
            );
        }
    }
}

impl<Message, Renderer> Widget<Message, Theme, Renderer> for HistoryLane
where
    Renderer: text::Renderer<Font = iced::Font> + iced_widget::graphics::geometry::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(editor_layout::HISTORY_HEIGHT))
    }

    fn layout(&mut self, _: &mut tree::Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.resolve(Length::Fill, editor_layout::HISTORY_HEIGHT, Size::ZERO))
    }

    /// Advances the shared history on every native frame while the lane is visible, and requests the next frame,
    /// so the traces scroll at the display rate.
    fn update(
        &mut self,
        _: &mut tree::Tree,
        event: &Event,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if !visible(layout.bounds(), viewport) {
            return;
        }
        if let Event::Window(iced::window::Event::RedrawRequested(now)) = event {
            self.feed.borrow_mut().advance(*now);
            shell.request_redraw();
        }
    }

    /// Draws the readouts, the plot background with its centre line, the envelopes, the over-range marks,
    /// and the traces. Correlation 0 and width 1 share the centre line, and bins at the left edge are clipped.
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
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport).filter(|_| visible(bounds, viewport)) else {
            return;
        };
        let feed = self.feed.borrow();
        let history = feed.history();
        self.draw_header(renderer, &LaneReadout::latest(history, self.meter), bounds, &clip);
        let geometry = LaneGeometry::new(bounds, history.now_seconds(), self.span_seconds, self.traces);
        let plot = geometry.plot;
        renderer.fill_quad(
            renderer::Quad {
                bounds: plot,
                border: Border::default().rounded(PLOT_RADIUS),
                ..renderer::Quad::default()
            },
            theme::GREY_MEDIUM_DARK,
        );
        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle {
                    y: plot.center_y().round(),
                    height: 1.0,
                    ..plot
                },
                ..renderer::Quad::default()
            },
            theme::GREY_MEDIUM,
        );
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "Lane widths are small positive pixel counts"
        )]
        let columns = plot.width.max(0.0) as usize;
        let Some(series) = history.series(self.meter) else {
            return;
        };
        let bins = history_bins(series, history.now_seconds(), self.span_seconds, columns);
        if bins.is_empty() {
            return;
        }
        let shapes = LaneShapes::new(&bins, &geometry);
        let Some(plot_clip) = plot.intersection(&clip) else {
            return;
        };
        renderer.with_layer(plot_clip, |renderer| {
            let mut frame = canvas::Frame::with_bounds(renderer, plot);
            for envelope in &shapes.width_envelopes {
                frame.fill_rectangle(
                    envelope.position(),
                    envelope.size(),
                    theme::BLUE.scale_alpha(ENVELOPE_ALPHA),
                );
            }
            for marker in &shapes.over_range {
                frame.fill_rectangle(marker.position(), marker.size(), theme::BLUE);
            }
            for envelope in &shapes.correlation_envelopes {
                frame.fill_rectangle(
                    envelope.position(),
                    envelope.size(),
                    theme::YELLOW.scale_alpha(ENVELOPE_ALPHA),
                );
            }
            frame.stroke(&polylines(&shapes.width), trace_stroke(theme::BLUE));
            frame.stroke(&polylines(&shapes.correlation), trace_stroke(theme::YELLOW));
            renderer.draw_geometry(frame.into_geometry());
        });
    }
}

impl Readings {
    /// Readings of a frame without current audio.
    const UNAVAILABLE: Self = Self {
        bands: [StereoReading::UNAVAILABLE; BAND_COUNT],
        full_band: StereoReading::UNAVAILABLE,
    };

    /// Pairs each band's correlation with its width.
    fn of(snapshot: &CorrelationSnapshot) -> Self {
        Self {
            bands: std::array::from_fn(|band| StereoReading {
                correlation: snapshot.readings.get(band).copied().unwrap_or(f32::NAN),
                width: snapshot.widths.get(band).copied().unwrap_or(f32::NAN),
            }),
            full_band: snapshot.full_band,
        }
    }
}

impl<'a, Message: 'a, Renderer> From<HistoryLane> for Element<'a, Message, Theme, Renderer>
where
    Renderer: text::Renderer<Font = iced::Font> + iced_widget::graphics::geometry::Renderer + 'a,
{
    fn from(lane: HistoryLane) -> Self {
        Self::new(lane)
    }
}

/// Returns the plot area below the readout header, across the full width of the lane,
/// so the plot lines up with the band strip below it.
pub(super) fn plot_bounds(bounds: Rectangle) -> Rectangle {
    Rectangle {
        y: bounds.y + VERTICAL_MARGIN + HEADER_HEIGHT,
        height: (VERTICAL_MARGIN.mul_add(-2.0, bounds.height) - HEADER_HEIGHT).max(0.0),
        ..bounds
    }
}

/// Reports whether a bucket still contains recent time on the history clock.
fn current(bucket: &StereoHistoryBucket, now_seconds: f64) -> bool {
    HISTORY_BUCKET_SECONDS.mul_add(2.0, bucket.start_seconds) > now_seconds
}

/// Continues a trace run to a point, or starts a new run after a gap or a bin without that reading.
fn extend(runs: &mut Vec<Vec<Point>>, open: &mut bool, point: Point, after_gap: bool) {
    match runs.last_mut() {
        Some(run) if *open && !after_gap => run.push(point),
        _ => runs.push(vec![point]),
    }
    *open = true;
}

/// Draws one readout in the header with the lane's monospaced font.
fn label(
    renderer: &mut impl text::Renderer<Font = iced::Font>,
    content: String,
    bounds: Rectangle,
    color: Color,
    alignment: text::Alignment,
    clip: &Rectangle,
) {
    let x = match alignment {
        text::Alignment::Right => bounds.x + bounds.width,
        text::Alignment::Center => bounds.center_x(),
        text::Alignment::Left | text::Alignment::Default | text::Alignment::Justified => bounds.x,
    };
    renderer.fill_text(
        text::Text {
            content,
            bounds: bounds.size(),
            size: READOUT_SIZE.into(),
            line_height: text::LineHeight::Relative(1.3),
            font: theme::MONO,
            align_x: alignment,
            align_y: iced::alignment::Vertical::Center,
            shaping: text::Shaping::Basic,
            wrapping: text::Wrapping::None,
        },
        Point::new(x, bounds.center_y()),
        color,
        *clip,
    );
}

/// Builds one path of every connected run, each starting a new subpath.
fn polylines(runs: &[Vec<Point>]) -> Path {
    Path::new(|builder| {
        for run in runs {
            let mut points = run.iter();
            if let Some(first) = points.next() {
                builder.move_to(*first);
                for point in points {
                    builder.line_to(*point);
                }
            }
        }
    })
}

/// Strokes a trace with rounded caps and joins.
fn trace_stroke(color: Color) -> Stroke<'static> {
    Stroke::default()
        .with_color(color)
        .with_width(TRACE_THICKNESS)
        .with_line_cap(LineCap::Round)
        .with_line_join(LineJoin::Round)
}

/// Reports whether the lane has a drawable area inside the viewport.
fn visible(bounds: Rectangle, viewport: &Rectangle) -> bool {
    bounds.width > 0.0
        && bounds.height > 0.0
        && bounds
            .intersection(viewport)
            .is_some_and(|clip| clip.width > 0.0 && clip.height > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stereo_history::FULL_BAND_METER;

    /// Refresh step of a 144 Hz display, in seconds.
    const FRAME_SECONDS: f64 = 1.0 / 144.0;

    /// Pushes the same reading to every meter.
    fn push_all(history: &mut StereoHistory, correlation: f32, width: f32, elapsed_seconds: f64) {
        let reading = StereoReading { correlation, width };
        history.push([reading; BAND_COUNT], reading, elapsed_seconds);
    }

    #[test]
    fn plots_span_the_full_lane_width_below_the_header() {
        let bounds = Rectangle::new(Point::new(8.0, 100.0), Size::new(240.0, editor_layout::HISTORY_HEIGHT));
        let plot = plot_bounds(bounds);
        assert_eq!(plot.x, bounds.x);
        assert_eq!(plot.width, bounds.width);
        assert_eq!(plot.y, bounds.y + VERTICAL_MARGIN + HEADER_HEIGHT);
        assert_eq!(plot.y + plot.height, bounds.y + bounds.height - VERTICAL_MARGIN);
    }

    #[test]
    fn readouts_follow_the_newest_current_bucket_and_the_chosen_traces() {
        let mut history = StereoHistory::new();
        assert_eq!(LaneReadout::latest(&history, 0), LaneReadout::default());
        push_all(&mut history, 0.5, 1.0, 0.0);
        let readout = LaneReadout::latest(&history, 0);
        assert_eq!(readout.correlation.as_deref(), Some("+0.50"));
        assert_eq!(readout.width.as_deref(), Some("1.00"));
        // A one-sided band reads out its width and an unavailable correlation.
        let mut bands = [StereoReading::UNAVAILABLE; BAND_COUNT];
        bands[1] = StereoReading {
            correlation: f32::NAN,
            width: f32::INFINITY,
        };
        history.push(bands, StereoReading::UNAVAILABLE, HISTORY_BUCKET_SECONDS);
        let one_sided = LaneReadout::latest(&history, 1);
        assert_eq!(one_sided.correlation, None);
        assert_eq!(one_sided.width.as_deref(), Some("Side only"));
        push_all(&mut history, -0.25, 0.5, 0.01);
        let full_band = LaneReadout::latest(&history, FULL_BAND_METER);
        assert_eq!(full_band.correlation.as_deref(), Some("-0.25"));
        assert_eq!(full_band.width.as_deref(), Some("0.50"));
        // The readouts go blank two buckets after the readings stop.
        push_all(&mut history, f32::NAN, f32::NAN, 2.0 * HISTORY_BUCKET_SECONDS);
        assert_eq!(LaneReadout::latest(&history, 0), LaneReadout::default());
    }

    #[test]
    fn readings_map_to_their_ranges_and_wide_readings_mark_the_top_edge() {
        let bounds = Rectangle::new(Point::new(0.0, 0.0), Size::new(200.0, editor_layout::HISTORY_HEIGHT));
        let mut history = StereoHistory::new();
        push_all(&mut history, 1.0, 0.0, 0.0);
        push_all(&mut history, -1.0, 3.0, 0.01);
        let series = history.series(0).expect("series");
        let bins = history_bins(series, history.now_seconds(), 10.0, 200);
        let geometry = LaneGeometry::new(bounds, history.now_seconds(), 10.0, HistoryTraces::Both);
        let shapes = LaneShapes::new(&bins, &geometry);
        let trace = geometry.trace;
        assert_eq!(shapes.correlation_envelopes.len(), 1);
        let correlation = shapes.correlation_envelopes.first().expect("envelope");
        assert!((correlation.y - trace.y).abs() < 1.0e-4);
        assert!((correlation.y + correlation.height - (trace.y + trace.height)).abs() < 1.0e-4);
        let width = shapes.width_envelopes.first().expect("envelope");
        assert!((width.y - trace.y).abs() < 1.0e-4, "width 3 is clamped to the top");
        assert_eq!(shapes.over_range.len(), 1);
        assert_eq!(shapes.over_range.first().map(|marker| marker.y), Some(geometry.plot.y));
        // The newest bin is still filling, so its readings sit at the current time on the right edge.
        let last = shapes.correlation.last().and_then(|run| run.last()).expect("point");
        assert!((last.x - (geometry.plot.x + geometry.plot.width)).abs() < 1.0e-3);
        assert!((last.y - (trace.y + trace.height)).abs() < 1.0e-4);
    }

    #[test]
    fn traces_choice_selects_the_plotted_shapes() {
        let bounds = Rectangle::new(Point::new(0.0, 0.0), Size::new(300.0, editor_layout::HISTORY_HEIGHT));
        let mut history = StereoHistory::new();
        for frame in 0..(3.0 / FRAME_SECONDS) as usize {
            let phase = frame as f32 * 0.1;
            push_all(
                &mut history,
                phase.sin(),
                0.5f32.mul_add(phase.cos(), 1.0),
                FRAME_SECONDS,
            );
        }
        let series = history.series(2).expect("series");
        let bins = history_bins(series, history.now_seconds(), 5.0, 300);
        for traces in HistoryTraces::ALL {
            let geometry = LaneGeometry::new(bounds, history.now_seconds(), 5.0, traces);
            let shapes = LaneShapes::new(&bins, &geometry);
            assert_eq!(!shapes.correlation.is_empty(), traces.shows_correlation(), "{traces:?}");
            assert_eq!(!shapes.correlation_envelopes.is_empty(), traces.shows_correlation());
            assert_eq!(!shapes.width.is_empty(), traces.shows_width(), "{traces:?}");
            assert_eq!(!shapes.width_envelopes.is_empty(), traces.shows_width());
            // Continuous readings draw one connected run per trace, every point inside the plot's time.
            for runs in [&shapes.correlation, &shapes.width] {
                assert!(runs.len() <= 1);
                for point in runs.iter().flatten() {
                    assert!(point.x <= geometry.plot.x + geometry.plot.width + 1.0e-3);
                }
            }
        }
    }

    #[test]
    fn silence_and_gaps_split_the_traces_into_runs() {
        let bounds = Rectangle::new(Point::new(0.0, 0.0), Size::new(300.0, editor_layout::HISTORY_HEIGHT));
        let mut history = StereoHistory::new();
        for _ in 0..144 {
            push_all(&mut history, 0.5, 1.0, FRAME_SECONDS);
        }
        push_all(&mut history, f32::NAN, f32::NAN, 1.0);
        for _ in 0..144 {
            push_all(&mut history, -0.5, 0.5, FRAME_SECONDS);
        }
        let series = history.series(0).expect("series");
        let bins = history_bins(series, history.now_seconds(), 5.0, 300);
        let geometry = LaneGeometry::new(bounds, history.now_seconds(), 5.0, HistoryTraces::Both);
        let shapes = LaneShapes::new(&bins, &geometry);
        assert_eq!(shapes.correlation.len(), 2);
        assert_eq!(shapes.width.len(), 2);
    }

    #[test]
    fn the_feed_pushes_once_per_frame_and_leaves_gaps_without_audio_progress() {
        let shared = image_control_dsp::Imager::new().shared();
        let mut feed = HistoryFeed::new(Arc::clone(&shared));
        let start = Instant::now();
        feed.advance(start);
        feed.advance(start);
        assert_eq!(feed.history().now_seconds().to_bits(), 0.0_f64.to_bits());
        // Without published readings there is nothing to record, and the clock still advances by frame time.
        feed.advance(start + Duration::from_millis(500));
        assert!((feed.history().now_seconds() - 0.5).abs() < 1.0e-9);
        assert!(feed.history().is_empty());
        feed.clear();
        assert_eq!(feed.history().now_seconds().to_bits(), 0.0_f64.to_bits());
    }

    #[test]
    #[expect(clippy::cast_precision_loss, reason = "Small whole sample indices")]
    fn the_feed_records_published_readings_and_a_gap_once_audio_stops() {
        let mut imager = image_control_dsp::Imager::new();
        assert!(imager.prepare(48_000.0));
        let shared = imager.shared();
        shared.set_correlation_enabled(true);
        let mut process = |begin: usize, frames: usize| {
            imager.begin_block();
            for sample in begin..begin + frames {
                let value = (sample as f32 * 0.13).sin() * 0.25;
                let _ = imager.process_frame([value, value]);
            }
        };
        process(0, 16_384);
        let mut feed = HistoryFeed::new(Arc::clone(&shared));
        let start = Instant::now();
        feed.advance(start);
        process(16_384, 512);
        feed.advance(start + Duration::from_millis(20));
        let readout = LaneReadout::latest(feed.history(), FULL_BAND_METER);
        assert_eq!(readout.correlation.as_deref(), Some("+1.00"));
        assert_eq!(readout.width.as_deref(), Some("0.00"));
        let recorded = feed
            .history()
            .series(FULL_BAND_METER)
            .map(crate::stereo_history::StereoHistorySeries::len);
        // Without audio progress beyond the expiry the feed records nothing more, and the readouts go blank.
        feed.advance(start + Duration::from_secs(2));
        assert_eq!(
            feed.history()
                .series(FULL_BAND_METER)
                .map(crate::stereo_history::StereoHistorySeries::len),
            recorded
        );
        assert_eq!(
            LaneReadout::latest(feed.history(), FULL_BAND_METER),
            LaneReadout::default()
        );
    }
}
