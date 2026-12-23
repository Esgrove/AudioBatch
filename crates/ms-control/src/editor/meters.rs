//! Output readings of the meters: Mid and Side peaks, correlation, and the measured width.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use iced::advanced::widget::tree::Tree;
use iced::advanced::{Layout, Widget, layout, renderer, text};
use iced::{Element, Length, Rectangle, Size, Theme, mouse};
use iced_baseview as iced;
use ms_control_dsp::{OutputMeters, SharedState};
use plugin_shared_framework::MeterRange;
use plugin_shared_ui::drawing::{LineStyle, draw_line, is_visible};
use plugin_shared_ui::meters::{
    CorrelationMeter, CorrelationPublication, CorrelationSource, MidSidePeaks, PeakFeed, PeakMeterWidget, PeakSignal,
};
use plugin_shared_ui::theme;

/// Font size of the measured width.
const WIDTH_SIZE: f32 = 14.0;
/// Font size of the measured width when it is a word instead of a number.
const WIDTH_WORD_SIZE: f32 = theme::VALUE_SIZE;
/// Time constant of the correlation trend and length of its range trail in seconds.
const CORRELATION_PERSISTENCE_SECONDS: f32 = 0.3;
/// How long the correlation stays shown without a new reading.
const CORRELATION_EXPIRY: Duration = Duration::from_millis(250);

/// Feeds the meters with one set of readings per frame.
///
/// The processor hands out its peaks and the stereo image together and starts the next peak interval,
/// so the first meter of a frame takes them for all.
pub struct OutputMeterFeed {
    /// Peak meters, whose first redraw in a frame takes the readings.
    peaks: Rc<RefCell<PeakFeed>>,
    /// Stereo image of the latest readings.
    image: Rc<StereoImage>,
}

/// Latest readings of the stereo image.
#[derive(Default)]
struct StereoImage {
    /// Correlation of the output channels, or nothing for a silent or mono output.
    correlation: Cell<Option<f32>>,
    /// Side to Mid ratio of the output, or nothing for a silent or mono output.
    width: Cell<Option<f32>>,
    /// Number of times that the correlation went away, which clears the history of its meter.
    generation: Cell<u64>,
    /// Number of readings with a correlation.
    revision: Cell<u64>,
}

/// Reads the correlation of the latest readings.
#[derive(Clone)]
struct OutputCorrelation(Rc<StereoImage>);

/// Text of the measured width.
struct WidthReadout(Rc<StereoImage>);

impl OutputMeterFeed {
    /// Starts without readings.
    pub fn new(range: MeterRange, shared: Arc<SharedState>) -> Self {
        let image = Rc::new(StereoImage::default());
        let latest = Rc::clone(&image);
        let peaks = PeakFeed::new(range, move || latest.take(&shared.take_output_meters()));
        Self {
            peaks: Rc::new(RefCell::new(peaks)),
            image,
        }
    }

    /// Shows the levels between the ends of a range.
    pub fn set_range(&self, range: MeterRange) {
        self.peaks.borrow_mut().set_range(range);
    }

    /// Restarts the held peaks of both meters from their next peaks.
    pub fn reset_hold(&self) {
        let mut peaks = self.peaks.borrow_mut();
        peaks.reset_hold(PeakSignal::Mid);
        peaks.reset_hold(PeakSignal::Side);
    }

    /// Takes new readings as the first meter of a frame does.
    #[cfg(test)]
    pub fn advance(&self, now: std::time::Instant) {
        self.peaks.borrow_mut().advance(now);
    }

    /// Returns the held peaks of Mid and Side.
    #[cfg(test)]
    pub fn held_peaks(&self) -> [Option<f32>; 2] {
        let peaks = self.peaks.borrow();
        [PeakSignal::Mid, PeakSignal::Side].map(|signal| peaks.meter(signal).held_peak())
    }

    /// Returns the levels at the two ends of the peak meters.
    #[cfg(test)]
    pub fn range(&self) -> MeterRange {
        self.peaks.borrow().range()
    }

    /// Builds the peak meter of a signal.
    pub fn peak_meter<Message: 'static>(&self, signal: PeakSignal) -> Element<'static, Message> {
        Element::new(PeakMeterWidget::new(Rc::clone(&self.peaks), signal, true))
    }

    /// Builds the correlation meter.
    pub fn correlation_meter<Message: 'static>(&self) -> Element<'static, Message> {
        CorrelationMeter::new(OutputCorrelation(Rc::clone(&self.image))).into()
    }

    /// Builds the text of the measured width.
    pub fn width_readout<Message: 'static>(&self) -> Element<'static, Message> {
        Element::new(WidthReadout(Rc::clone(&self.image)))
    }
}

impl StereoImage {
    /// Keeps the stereo image of new readings, and returns their peaks.
    fn take(&self, meters: &OutputMeters) -> MidSidePeaks {
        match meters.correlation {
            Some(_) => self.revision.set(self.revision.get() + 1),
            None if self.correlation.get().is_some() => self.generation.set(self.generation.get() + 1),
            None => {}
        }
        self.correlation.set(meters.correlation);
        self.width.set(meters.width);
        MidSidePeaks {
            mid: meters.mid_peak,
            side: meters.side_peak,
        }
    }
}

impl PartialEq for OutputCorrelation {
    /// Compares the feed by identity, because its readings change all the time.
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl CorrelationSource for OutputCorrelation {
    fn publication(&self) -> CorrelationPublication {
        CorrelationPublication {
            correlation: self.0.correlation.get().unwrap_or(f32::NAN),
            generation: self.0.generation.get(),
            revision: self.0.revision.get(),
        }
    }

    fn expiry(&self) -> Duration {
        CORRELATION_EXPIRY
    }

    fn persistence_seconds(&self) -> f32 {
        CORRELATION_PERSISTENCE_SECONDS
    }

    fn shows_smoothed_number(&self) -> bool {
        true
    }
}

/// Draws the text from the latest readings. The peak meters request the frames.
impl<Message, Renderer> Widget<Message, Theme, Renderer> for WidthReadout
where
    Renderer: text::Renderer<Font = iced::Font>,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if !is_visible(bounds, viewport) {
            return;
        }
        let width = self.0.width.get();
        let is_word = width.is_some_and(f32::is_infinite);
        let (font, size) = if is_word {
            (theme::TEXT, WIDTH_WORD_SIZE)
        } else {
            (theme::MONO, WIDTH_SIZE)
        };
        let style = LineStyle {
            font,
            size,
            color: theme::palette(theme).text,
            alignment: text::Alignment::Right,
        };
        draw_line(renderer, width_text(width), bounds, style, viewport);
    }
}

/// Returns the text of a measured width: a dash without a reading, and a word for an output without Mid.
fn width_text(width: Option<f32>) -> String {
    match width {
        Some(width) if width.is_infinite() => "Side only".into(),
        Some(width) => format!("{width:.2}"),
        None => "-".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Readings with a correlation and a width.
    fn readings(correlation: Option<f32>, width: Option<f32>) -> OutputMeters {
        OutputMeters {
            mid_peak: 0.5,
            side_peak: 0.25,
            correlation,
            width,
        }
    }

    /// The text has two decimals, a dash without a reading, and a word without Mid.
    #[test]
    fn the_measured_width_reads_as_in_the_other_plugin() {
        assert_eq!(width_text(None), "-");
        assert_eq!(width_text(Some(0.456)), "0.46");
        assert_eq!(width_text(Some(2.0)), "2.00");
        assert_eq!(width_text(Some(f32::INFINITY)), "Side only");
    }

    /// Every reading with a correlation is new to the meter, and one without it clears the history once.
    #[test]
    fn a_missing_correlation_starts_a_new_history() {
        let image = Rc::new(StereoImage::default());
        let source = OutputCorrelation(Rc::clone(&image));
        let state = || {
            let publication = source.publication();
            (publication.generation, publication.revision, publication.correlation)
        };
        assert!(state().2.is_nan());
        let peaks = image.take(&readings(Some(0.5), Some(1.0)));
        assert_eq!(peaks, MidSidePeaks { mid: 0.5, side: 0.25 });
        assert_eq!(state(), (0, 1, 0.5));
        let _ = image.take(&readings(Some(0.5), Some(1.0)));
        assert_eq!(state(), (0, 2, 0.5));
        for _ in 0..2 {
            let _ = image.take(&readings(None, None));
            assert_eq!(source.publication().generation, 1);
            assert!(source.publication().correlation.is_nan());
        }
        assert_eq!(image.width.get(), None);
    }

    /// A rebuilt view of the same feed keeps the history of its meter.
    #[test]
    fn meters_of_one_feed_are_equal() {
        let image = Rc::new(StereoImage::default());
        let other = Rc::new(StereoImage::default());
        assert!(OutputCorrelation(Rc::clone(&image)) == OutputCorrelation(Rc::clone(&image)));
        assert!(OutputCorrelation(image) != OutputCorrelation(other));
    }
}
