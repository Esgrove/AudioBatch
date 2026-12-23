//! Retained correlation meters sample atomic audio publications on native redraws without editor messages.

use std::time::{Duration, Instant};

use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer, text, widget::tree};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, mouse};
use iced_baseview as iced;

use super::correlation_display::{MeterHistory, RANGE_INTENSITY_SAMPLES};
use crate::drawing::{fill, is_visible};
use crate::theme;

/// Height of a correlation meter with its caption and scale, in logical pixels.
pub const CORRELATION_HEIGHT: f32 = 48.0;
/// Shortest time a reading stays shown after the last publication.
const MINIMUM_EXPIRY: Duration = Duration::from_millis(250);
/// Space above the caption row.
const VERTICAL_PADDING: f32 = 2.0;
/// Height of the caption row.
const LABEL_HEIGHT: f32 = 17.0;
/// Height of the meter track.
const TRACK_HEIGHT: f32 = 5.0;
/// Gap between the track and its scale.
const SCALE_GAP: f32 = 2.0;
/// Font size of the caption, the reading, and the scale.
const TEXT_SIZE: f32 = 11.0;
/// Line height of the text, relative to its size.
const TEXT_LINE_HEIGHT: f32 = 1.3;

/// Latest correlation that the audio thread published for one meter.
#[derive(Clone, Copy, Debug)]
pub struct CorrelationPublication {
    /// Correlation from -1 to 1, or not a number while it is unavailable.
    pub correlation: f32,
    /// Generation of the measurement. A change discards the shown history.
    pub generation: u64,
    /// Revision of the publication, which advances only when audio was measured.
    pub revision: u64,
}

/// Where one meter reads its correlation and its display settings from.
///
/// Two equal sources describe the same meter, so a rebuilt view keeps its history.
pub trait CorrelationSource: PartialEq + Clone + 'static {
    /// Reads the latest publication without locking audio processing.
    fn publication(&self) -> CorrelationPublication;

    /// Returns how long a reading stays shown without a new publication. The meter shows it for at least 250 ms.
    fn expiry(&self) -> Duration;

    /// Returns the time constant of the trend and the length of the range trail, in seconds.
    fn persistence_seconds(&self) -> f32;

    /// Reports whether the number shows the trend instead of the live value.
    fn shows_smoothed_number(&self) -> bool;
}

/// Immutable view description. Presence in the retained tree controls the meter's visible lifetime.
pub struct CorrelationMeter<Source> {
    source: Source,
}

/// UI-owned, bounded presentation state survives ordinary view rebuilding and never touches audio history.
struct MeterState<Source> {
    source: Source,
    observation: CorrelationObservation,
    history: MeterHistory,
    updated: Option<Instant>,
    generation: Option<u64>,
}

/// Tracks the last observed publication on the UI thread, without audio-thread clock calls.
struct CorrelationObservation {
    /// Last accepted correlation.
    correlation: f32,
    /// Generation of the last accepted publication.
    generation: u64,
    /// Publication revision last read, which advances once per audio partition.
    revision: u64,
    /// UI time of the last advancing revision, which expires stale readings.
    updated: Option<Instant>,
}

impl<Source: CorrelationSource> CorrelationMeter<Source> {
    /// Retains only the source, without reading or locking mutable audio processing.
    pub const fn new(source: Source) -> Self {
        Self { source }
    }
}

impl<Message, Renderer, Source> Widget<Message, Theme, Renderer> for CorrelationMeter<Source>
where
    Source: CorrelationSource,
    Renderer: text::Renderer<Font = iced::Font>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<MeterState<Source>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(MeterState::new(self.source.clone()))
    }

    /// An equal source preserves history across view rebuilds.
    fn diff(&self, tree: &mut tree::Tree) {
        let state = tree.state.downcast_mut::<MeterState<Source>>();
        if state.source != self.source {
            *state = MeterState::new(self.source.clone());
        }
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(CORRELATION_HEIGHT))
    }

    fn layout(&mut self, _: &mut tree::Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.resolve(Length::Fill, CORRELATION_HEIGHT, Size::ZERO))
    }

    /// Requests the next native frame while visible, independently of plot visibility and application refreshes.
    fn update(
        &mut self,
        tree: &mut tree::Tree,
        event: &Event,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<MeterState<Source>>();
        if !is_visible(layout.bounds(), viewport) {
            state.hide();
            return;
        }
        if let Event::Window(iced::window::Event::RedrawRequested(now)) = event {
            state.redraw(*now);
            shell.request_redraw();
        }
    }

    /// Draws the same track, bounded range cells, markers, and labels directly, with no per-cell widget tree.
    fn draw(
        &self,
        tree: &tree::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport).filter(|_| is_visible(bounds, viewport)) else {
            return;
        };
        let colors = theme::palette(theme);
        let state = tree.state.downcast_ref::<MeterState<Source>>();
        let reading = state.history.snapshot();
        let content = Rectangle {
            y: bounds.y + VERTICAL_PADDING,
            ..bounds
        };
        let label = Rectangle {
            height: LABEL_HEIGHT,
            ..content
        };
        let number = reading.value(self.source.shows_smoothed_number());
        label_at(
            renderer,
            "Correlation".into(),
            label,
            theme::TEXT,
            colors.text_secondary,
            text::Alignment::Left,
            &clip,
        );
        label_at(
            renderer,
            number.map_or_else(String::new, |value| format!("{value:+.2}")),
            label,
            theme::MONO,
            colors.text_secondary,
            text::Alignment::Right,
            &clip,
        );
        let track = track_bounds(bounds);
        renderer.with_layer(clip, |renderer| {
            fill(renderer, track, colors.control);
            for (sample, intensity) in reading.range_intensity.into_iter().enumerate() {
                let left = sample as f32 / RANGE_INTENSITY_SAMPLES as f32;
                let right = (sample + 1) as f32 / RANGE_INTENSITY_SAMPLES as f32;
                fill(
                    renderer,
                    Rectangle {
                        x: left.mul_add(track.width, track.x),
                        width: (right - left) * track.width,
                        ..track
                    },
                    colors.accent.scale_alpha(intensity * 0.35),
                );
            }
            if let Some(value) = reading.trend {
                fill(renderer, marker(track, value, 9.0), colors.caution.scale_alpha(0.6));
            }
            if let Some(value) = reading.live {
                fill(
                    renderer,
                    marker(track, value, 3.0),
                    if value < 0.0 { colors.alert } else { colors.accent },
                );
            }
        });
        let scale = Rectangle {
            y: track.y + TRACK_HEIGHT + SCALE_GAP,
            height: TEXT_SIZE * TEXT_LINE_HEIGHT,
            ..content
        };
        for (label, alignment) in [
            ("-1", text::Alignment::Left),
            ("0", text::Alignment::Center),
            ("+1", text::Alignment::Right),
        ] {
            label_at(
                renderer,
                label.into(),
                scale,
                theme::TEXT,
                colors.text_secondary,
                alignment,
                &clip,
            );
        }
    }
}

impl<Source: CorrelationSource> MeterState<Source> {
    /// Starts unavailable so a new or reinserted meter must observe actual publication progress.
    fn new(source: Source) -> Self {
        Self {
            source,
            observation: CorrelationObservation::default(),
            history: MeterHistory::default(),
            updated: None,
            generation: None,
        }
    }

    /// Drops transient display data when clipped out, without changing optional audio measurement enablement.
    fn hide(&mut self) {
        self.observation = CorrelationObservation::default();
        self.history.clear();
        self.updated = None;
        self.generation = None;
    }

    /// Samples partition-rate atomics on a native frame and advances display history using its actual timestamp.
    fn redraw(&mut self, now: Instant) {
        let publication = self.source.publication();
        if self.generation != Some(publication.generation) {
            self.history.clear();
            self.updated = None;
            self.generation = Some(publication.generation);
        }
        self.observation.observe(publication, now);
        let reading = self.observation.reading(now, self.source.expiry());
        let elapsed = self
            .updated
            .map_or(0.0, |updated| now.saturating_duration_since(updated).as_secs_f64());
        self.updated = Some(now);
        self.history
            .update(reading, elapsed, f64::from(self.source.persistence_seconds()));
    }
}

impl Default for CorrelationObservation {
    /// Starts without an audio publication so inactive meters cannot fabricate a correlation reading.
    fn default() -> Self {
        Self {
            correlation: f32::NAN,
            generation: u64::MAX,
            revision: 0,
            updated: None,
        }
    }
}

impl CorrelationObservation {
    /// Only a fresh audio publication restarts expiry. GUI refreshes never fabricate meter activity.
    const fn observe(&mut self, publication: CorrelationPublication, now: Instant) {
        if publication.generation != self.generation {
            self.correlation = f32::NAN;
            self.updated = None;
            self.generation = publication.generation;
            self.revision = publication.revision;
        } else if publication.revision != self.revision {
            self.correlation = publication.correlation;
            self.revision = publication.revision;
            self.updated = Some(now);
        }
    }

    /// Returns no value once the publication expired, or while it is unavailable.
    fn reading(&self, now: Instant, expiry: Duration) -> Option<f32> {
        let updated = self.updated?;
        (now.saturating_duration_since(updated) < expiry.max(MINIMUM_EXPIRY) && self.correlation.is_finite())
            .then(|| self.correlation.clamp(-1.0, 1.0))
    }
}

impl<'a, Message: 'a, Renderer, Source> From<CorrelationMeter<Source>> for Element<'a, Message, Theme, Renderer>
where
    Source: CorrelationSource,
    Renderer: text::Renderer<Font = iced::Font> + 'a,
{
    fn from(meter: CorrelationMeter<Source>) -> Self {
        Self::new(meter)
    }
}

/// Returns the meter track below the label row, across the full width of the band column,
/// so every meter row leaves the same gap between bands as the band strips and history lanes.
fn track_bounds(bounds: Rectangle) -> Rectangle {
    Rectangle::new(
        Point::new(bounds.x, bounds.y + VERTICAL_PADDING + LABEL_HEIGHT),
        Size::new(bounds.width, TRACK_HEIGHT),
    )
}

/// Preserves the retained row's rounded proportional marker positions, including its one-part endpoint inset.
fn marker(track: Rectangle, value: f32, width: f32) -> Rectangle {
    let position = ((value + 1.0) * 500.0).round();
    let before = position.max(1.0);
    let after = (1000.0 - position).max(1.0);
    Rectangle {
        x: (track.width - width)
            .max(0.0)
            .mul_add(before / (before + after), track.x),
        width: width.min(track.width),
        ..track
    }
}

/// Draws one text line from the top of its area.
fn label_at(
    renderer: &mut impl text::Renderer<Font = iced::Font>,
    content: String,
    bounds: Rectangle,
    font: iced::Font,
    color: iced::Color,
    alignment: text::Alignment,
    clip: &Rectangle,
) {
    let x = match alignment {
        text::Alignment::Left | text::Alignment::Default | text::Alignment::Justified => bounds.x,
        text::Alignment::Center => bounds.center_x(),
        text::Alignment::Right => bounds.x + bounds.width,
    };
    renderer.fill_text(
        text::Text {
            content,
            bounds: bounds.size(),
            size: TEXT_SIZE.into(),
            line_height: text::LineHeight::Relative(TEXT_LINE_HEIGHT),
            font,
            align_x: alignment,
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::Basic,
            wrapping: text::Wrapping::None,
        },
        Point::new(x, bounds.y),
        color,
        *clip,
    );
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use iced::widget::{Space, container, mouse_area, pin, stack};

    use super::super::correlation_display::MeterReading;
    use super::*;

    #[test]
    fn tracks_span_the_full_band_column() {
        let bounds = Rectangle::new(Point::new(256.0, 392.0), Size::new(240.0, CORRELATION_HEIGHT));
        let track = track_bounds(bounds);
        assert_eq!(track.x, bounds.x);
        assert_eq!(track.width, bounds.width);
        assert!(track.y + track.height <= bounds.y + bounds.height);
    }

    /// Publications and settings of one meter, which a test changes as the audio thread and Settings would.
    struct TestPublication {
        latest: Cell<CorrelationPublication>,
        expiry: Cell<Duration>,
        smoothed: Cell<bool>,
    }

    /// Shares one meter's publications with the widget. Only the same publication is equal.
    #[derive(Clone)]
    struct TestSource(Rc<TestPublication>);

    impl TestSource {
        /// Starts with one publication that a new meter has not seen advance.
        fn measured() -> Self {
            let source = Self(Rc::new(TestPublication {
                latest: Cell::new(CorrelationPublication {
                    correlation: f32::NAN,
                    generation: 1,
                    revision: 0,
                }),
                expiry: Cell::new(Duration::ZERO),
                smoothed: Cell::new(true),
            }));
            source.publish();
            source
        }

        /// Publishes full correlation, as one measured audio partition does.
        fn publish(&self) {
            let latest = self.0.latest.get();
            self.0.latest.set(CorrelationPublication {
                correlation: 1.0,
                revision: latest.revision + 1,
                ..latest
            });
        }

        /// Starts another generation, as a reset of the measurement does.
        fn invalidate(&self) {
            let latest = self.0.latest.get();
            self.0.latest.set(CorrelationPublication {
                correlation: f32::NAN,
                generation: latest.generation + 1,
                revision: latest.revision + 1,
            });
        }
    }

    impl PartialEq for TestSource {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }
    }

    impl CorrelationSource for TestSource {
        fn publication(&self) -> CorrelationPublication {
            self.0.latest.get()
        }

        fn expiry(&self) -> Duration {
            self.0.expiry.get()
        }

        fn persistence_seconds(&self) -> f32 {
            0.3
        }

        fn shows_smoothed_number(&self) -> bool {
            self.0.smoothed.get()
        }
    }

    /// Records semantic primitives from the production generic widget without a GPU or pixels.
    #[derive(Default)]
    struct EventRenderer {
        quads: Vec<(Rectangle, iced::Background)>,
        labels: Vec<String>,
    }

    impl iced::advanced::Renderer for EventRenderer {
        fn start_layer(&mut self, _: Rectangle) {}
        fn end_layer(&mut self) {}
        fn start_transformation(&mut self, _: iced::Transformation) {}
        fn end_transformation(&mut self) {}
        fn fill_quad(&mut self, quad: renderer::Quad, background: impl Into<iced::Background>) {
            self.quads.push((quad.bounds, background.into()));
        }
        fn reset(&mut self, _: Rectangle) {}
        fn allocate_image(
            &mut self,
            _: &iced::core::image::Handle,
            callback: impl FnOnce(Result<iced::core::image::Allocation, iced::core::image::Error>) + Send + 'static,
        ) {
            callback(Err(iced::core::image::Error::Unsupported));
        }
    }

    impl text::Renderer for EventRenderer {
        type Font = iced::Font;
        type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;
        type Editor = <iced::Renderer as text::Renderer>::Editor;
        const ICON_FONT: iced::Font = theme::TEXT;
        const CHECKMARK_ICON: char = 'x';
        const ARROW_DOWN_ICON: char = 'v';
        const SCROLL_UP_ICON: char = '^';
        const SCROLL_DOWN_ICON: char = 'v';
        const SCROLL_LEFT_ICON: char = '<';
        const SCROLL_RIGHT_ICON: char = '>';
        const ICED_LOGO: char = 'i';
        fn default_font(&self) -> iced::Font {
            theme::TEXT
        }
        fn default_size(&self) -> iced::Pixels {
            TEXT_SIZE.into()
        }
        fn fill_paragraph(&mut self, _: &Self::Paragraph, _: Point, _: iced::Color, _: Rectangle) {}
        fn fill_editor(&mut self, _: &Self::Editor, _: Point, _: iced::Color, _: Rectangle) {}
        fn fill_text(&mut self, text: text::Text, _: Point, _: iced::Color, _: Rectangle) {
            self.labels.push(text.content);
        }
    }

    /// Owns the actual retained widget and tree, with no application update loop or refresh message.
    struct Driver {
        element: Element<'static, (), Theme, EventRenderer>,
        tree: tree::Tree,
        node: layout::Node,
        viewport: Rectangle,
    }

    impl Driver {
        /// Creates the production generic widget and resolves its fill-width, fixed-height layout.
        fn new(source: &TestSource) -> Self {
            let mut element: Element<'static, (), Theme, EventRenderer> = CorrelationMeter::new(source.clone()).into();
            let mut tree = tree::Tree::new(&element);
            let node = element.as_widget_mut().layout(
                &mut tree,
                &EventRenderer::default(),
                &layout::Limits::new(Size::ZERO, Size::new(240.0, 100.0)),
            );
            let viewport = Rectangle::with_size(node.size());
            Self {
                element,
                tree,
                node,
                viewport,
            }
        }

        /// Dispatches real widget events, checking that they never rebuild the application or publish messages.
        fn dispatch(&mut self, event: &Event) -> iced::window::RedrawRequest {
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            self.element.as_widget_mut().update(
                &mut self.tree,
                event,
                Layout::new(&self.node),
                mouse::Cursor::Unavailable,
                &EventRenderer::default(),
                &mut iced::advanced::clipboard::Null,
                &mut shell,
                &self.viewport,
            );
            assert!(shell.is_empty());
            assert!(!shell.is_layout_invalid());
            assert!(!shell.are_widgets_invalid());
            assert!(!shell.is_event_captured());
            shell.redraw_request()
        }

        /// Sends a native frame timestamp directly, without ordinary editor polling.
        fn redraw(&mut self, now: Instant) -> iced::window::RedrawRequest {
            self.dispatch(&Event::Window(iced::window::Event::RedrawRequested(now)))
        }

        /// Exercises the real primitive path with a CPU recorder instead of rasterizing glyphs or pixels.
        fn draw(&self) -> EventRenderer {
            let mut renderer = EventRenderer::default();
            self.element.as_widget().draw(
                &self.tree,
                &mut renderer,
                &Theme::Dark,
                &renderer::Style {
                    text_color: theme::DARK.text,
                },
                Layout::new(&self.node),
                mouse::Cursor::Unavailable,
                &self.viewport,
            );
            renderer
        }

        /// Rebuilds only the immutable view description, preserving its one retained state node.
        fn rebuild(&mut self, source: &TestSource) {
            self.element = CorrelationMeter::new(source.clone()).into();
            self.tree.diff(self.element.as_widget());
        }

        /// Borrows the widget-owned history used by production drawing.
        fn state(&self) -> &MeterState<TestSource> {
            self.tree.state.downcast_ref::<MeterState<TestSource>>()
        }
    }

    /// Establishes the generation boundary, then delivers a fresh actual publication to seed history.
    fn seed(driver: &mut Driver, source: &TestSource, now: Instant) {
        assert_eq!(driver.redraw(now), iced::window::RedrawRequest::NextFrame);
        assert_eq!(driver.state().history.live(), None);
        source.publish();
        assert_eq!(driver.redraw(now), iced::window::RedrawRequest::NextFrame);
        assert_eq!(driver.state().history.live(), Some(1.0));
    }

    #[test]
    fn native_120_and_144_hz_sample_each_frame_without_refresh_or_plot() {
        for rate in [120, 144] {
            let source = TestSource::measured();
            let mut driver = Driver::new(&source);
            let now = Instant::now();
            seed(&mut driver, &source, now);
            let history = &mut driver.tree.state.downcast_mut::<MeterState<TestSource>>().history;
            history.clear();
            history.update(Some(-1.0), 0.0, 0.3);
            let mut expected = -1.0_f64;
            let mut previous = now;
            for frame in 1..=rate {
                source.publish();
                let time = now + Duration::from_secs_f64(f64::from(frame) / f64::from(rate));
                assert_eq!(driver.redraw(time), iced::window::RedrawRequest::NextFrame);
                let snapshot = driver.state().history.snapshot();
                assert_eq!(snapshot.live, Some(1.0));
                assert_eq!(driver.state().observation.revision, source.publication().revision);
                let elapsed = time.saturating_duration_since(previous).as_secs_f64();
                let weight = -(-elapsed / f64::from(source.persistence_seconds())).exp_m1();
                expected = weight.mul_add(1.0 - expected, expected);
                assert!((f64::from(snapshot.trend.expect("native frame has a trend")) - expected).abs() < 2.0e-6);
                previous = time;
            }
            assert!(driver.tree.children.is_empty());
            assert_eq!(driver.node.size(), Size::new(240.0, CORRELATION_HEIGHT));
        }
    }

    #[test]
    fn repeated_redraws_and_other_events_do_not_keep_stopped_publications_fresh() {
        let source = TestSource::measured();
        let mut driver = Driver::new(&source);
        let now = Instant::now();
        seed(&mut driver, &source, now);
        assert_eq!(
            driver.dispatch(&Event::Window(iced::window::Event::Focused)),
            iced::window::RedrawRequest::Wait
        );
        for milliseconds in [50, 100, 150, 200, 249] {
            driver.redraw(now + Duration::from_millis(milliseconds));
            assert_eq!(driver.state().history.live(), Some(1.0));
        }
        driver.redraw(now + Duration::from_millis(250));
        assert_eq!(driver.state().history.snapshot(), MeterReading::default());
        assert_eq!(driver.draw().labels, ["Correlation", "", "-1", "0", "+1"]);
    }

    /// Builds the production modal barrier beneath the same full-window dismissal shield and foreground callout.
    fn modal_meter(source: &TestSource, blocked: bool) -> Element<'static, (), Theme, EventRenderer> {
        let background: Element<'static, (), Theme, EventRenderer> = CorrelationMeter::new(source.clone()).into();
        let mut content = stack![crate::controls::modal_background(background, blocked)]
            .width(240.0)
            .height(100.0);
        if blocked {
            content = content
                .push(mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill)).on_press(()))
                .push(pin(container(Space::new()).width(80.0).height(30.0)).x(150.0).y(60.0));
        }
        content.into()
    }

    /// Dispatches a native frame through the assembled retained interface without editor refresh messages.
    fn redraw_modal(
        interface: &mut iced::runtime::UserInterface<'_, (), Theme, EventRenderer>,
        now: Instant,
    ) -> EventRenderer {
        let mut renderer = EventRenderer::default();
        let mut messages = Vec::new();
        let (state, _) = interface.update(
            &[Event::Window(iced::window::Event::RedrawRequested(now))],
            mouse::Cursor::Unavailable,
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        assert!(
            messages.is_empty(),
            "monitor frames must not publish application messages"
        );
        assert!(matches!(
            state,
            iced::runtime::user_interface::State::Updated {
                redraw_request: iced::window::RedrawRequest::NextFrame,
                ..
            }
        ));
        interface.draw(
            &mut renderer,
            &Theme::Dark,
            &renderer::Style {
                text_color: theme::DARK.text,
            },
            mouse::Cursor::Unavailable,
        );
        renderer
    }

    #[test]
    fn assembled_modal_keeps_live_meter_generation_and_expiry_advancing_without_refreshes() {
        let source = TestSource::measured();
        let size = Size::new(240.0, 100.0);
        let mut interface = iced::runtime::UserInterface::build(
            modal_meter(&source, false),
            size,
            iced::runtime::user_interface::Cache::new(),
            &mut EventRenderer::default(),
        );
        let now = Instant::now();
        let unavailable = ["Correlation", "", "-1", "0", "+1"];
        let available = ["Correlation", "+1.00", "-1", "0", "+1"];
        assert_eq!(redraw_modal(&mut interface, now).labels, unavailable);
        source.publish();
        assert_eq!(redraw_modal(&mut interface, now).labels, available);

        // Preserve the live native tree when opening the callout, just as the production editor does.
        let cache = interface.into_cache();
        let mut interface =
            iced::runtime::UserInterface::build(modal_meter(&source, true), size, cache, &mut EventRenderer::default());
        assert_eq!(
            redraw_modal(&mut interface, now + Duration::from_millis(10)).labels,
            available
        );
        source.invalidate();
        assert_eq!(
            redraw_modal(&mut interface, now + Duration::from_millis(20)).labels,
            unavailable
        );
        source.publish();
        assert_eq!(
            redraw_modal(&mut interface, now + Duration::from_millis(30)).labels,
            available
        );
        assert_eq!(
            redraw_modal(&mut interface, now + Duration::from_millis(279)).labels,
            available
        );
        assert_eq!(
            redraw_modal(&mut interface, now + Duration::from_millis(280)).labels,
            unavailable
        );
        source.publish();
        assert_eq!(
            redraw_modal(&mut interface, now + Duration::from_millis(290)).labels,
            available
        );
        source.invalidate();
        assert_eq!(
            redraw_modal(&mut interface, now + Duration::from_millis(300)).labels,
            unavailable
        );
    }

    #[test]
    fn prepared_host_block_allowance_controls_expiry() {
        let source = TestSource::measured();
        source.0.expiry.set(Duration::from_secs(1));
        let mut driver = Driver::new(&source);
        let now = Instant::now();
        seed(&mut driver, &source, now);
        driver.redraw(now + Duration::from_millis(999));
        assert_eq!(driver.state().history.live(), Some(1.0));
        driver.redraw(now + Duration::from_secs(1));
        assert_eq!(driver.state().history.snapshot(), MeterReading::default());
    }

    #[test]
    fn generation_changes_clear_history_and_require_fresh_publication() {
        let source = TestSource::measured();
        let mut driver = Driver::new(&source);
        let now = Instant::now();
        seed(&mut driver, &source, now);
        source.invalidate();
        driver.redraw(now + Duration::from_millis(10));
        assert_eq!(driver.state().history.snapshot(), MeterReading::default());
        source.publish();
        driver.redraw(now + Duration::from_millis(20));
        assert_eq!(driver.state().history.range(), Some((1.0, 1.0)));
        source.invalidate();
        driver.redraw(now + Duration::from_millis(30));
        assert_eq!(driver.state().history.snapshot(), MeterReading::default());
    }

    #[test]
    fn clipped_or_removed_widgets_drop_history_and_stop_requesting_frames() {
        let source = TestSource::measured();
        let mut driver = Driver::new(&source);
        let now = Instant::now();
        seed(&mut driver, &source, now);
        driver.viewport = Rectangle::new(Point::new(1000.0, 1000.0), Size::new(240.0, 48.0));
        assert_eq!(driver.redraw(now), iced::window::RedrawRequest::Wait);
        assert_eq!(driver.state().history.snapshot(), MeterReading::default());
        driver.viewport = Rectangle::with_size(driver.node.size());
        driver.redraw(now);
        assert_eq!(driver.state().history.live(), None);
        source.publish();
        driver.redraw(now);
        assert_eq!(driver.state().history.live(), Some(1.0));
        driver.tree = tree::Tree::empty();
        driver.tree.diff(driver.element.as_widget());
        driver.redraw(now);
        assert_eq!(driver.state().history.snapshot(), MeterReading::default());
    }

    #[test]
    fn rebuild_retains_history_only_for_the_same_source() {
        let source = TestSource::measured();
        let mut driver = Driver::new(&source);
        let now = Instant::now();
        seed(&mut driver, &source, now);
        let before = driver.state().history.snapshot();
        driver.rebuild(&source);
        assert_eq!(driver.state().history.snapshot(), before);
        driver.rebuild(&TestSource::measured());
        assert_eq!(driver.state().history.snapshot(), MeterReading::default());
    }

    #[test]
    fn direct_drawing_selects_live_numeric_preference_without_resetting_history() {
        let source = TestSource::measured();
        let mut driver = Driver::new(&source);
        let now = Instant::now();
        seed(&mut driver, &source, now);
        driver
            .tree
            .state
            .downcast_mut::<MeterState<TestSource>>()
            .history
            .update(Some(-1.0), 0.3, 0.3);
        let before = driver.state().history.snapshot();
        for smooth in [false, true, false] {
            source.0.smoothed.set(smooth);
            let output = driver.draw();
            assert_eq!(
                output.labels,
                [
                    "Correlation".to_owned(),
                    format!("{:+.2}", before.value(smooth).expect("seeded number")),
                    "-1".to_owned(),
                    "0".to_owned(),
                    "+1".to_owned(),
                ]
            );
            assert_eq!(output.quads.len(), RANGE_INTENSITY_SAMPLES + 3);
            assert!(output.quads.iter().all(|(quad, _)| {
                quad.x >= 0.0
                    && quad.x + quad.width <= 240.001
                    && (quad.y - 19.0).abs() < f32::EPSILON
                    && (quad.height - 5.0).abs() < f32::EPSILON
            }));
            assert_eq!(driver.state().history.snapshot(), before);
        }
        assert!(driver.tree.children.is_empty());
    }
}
