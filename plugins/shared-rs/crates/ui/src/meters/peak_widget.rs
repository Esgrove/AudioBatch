//! Peak meters of the Mid and Side output signals with their shared dB scale.
//!
//! The meters share one feed that takes the published peaks once per native frame.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer, text, widget::tree};
use iced::border::Radius;
use iced::{Border, Color, Element, Event, Length, Rectangle, Size, Theme, mouse};
use iced_baseview as iced;

use plugin_shared_framework::MeterRange;

use super::peak::{PeakBallistics, peak_scale_text};
use super::peak_geometry::{BarStart, MeterGeometry, READOUT_WIDTH, TRACK_RADIUS, scale_numbers, scale_ticks};
use crate::drawing::{LineStyle, draw_line, fill, is_visible, mix};
use crate::theme::{self, ColorRole, Palette};

/// Font size of the meter captions.
const CAPTION_SIZE: f32 = 11.0;
/// Font size of the peak readouts.
const READOUT_SIZE: f32 = 11.0;
/// Font size of the scale numbers, which keeps a number such as -48 clear of the ticks on the narrow rail.
const SCALE_SIZE: f32 = 8.0;
/// How far the peak-hold marker moves from the bar's color to the strongest text color.
const HOLD_MARKER_EMPHASIS: f32 = 0.33;

/// Linear peaks of the Mid and Side signals since the previous reading.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MidSidePeaks {
    /// Peak of the half sum of the channels.
    pub mid: f32,
    /// Peak of the half difference of the channels.
    pub side: f32,
}

/// Mid and Side ballistics of the final output, advanced once per native frame by whichever meter redraws first.
pub struct PeakFeed {
    /// Reads and clears the published peaks without locking audio processing.
    take_peaks: Box<dyn Fn() -> MidSidePeaks>,
    /// Mid peak ballistics.
    mid: PeakBallistics,
    /// Side peak ballistics.
    side: PeakBallistics,
    /// Levels at the two ends of the bars.
    range: MeterRange,
    /// Frame time of the latest update, so meters redrawing in the same frame take the peaks once.
    updated: Option<Instant>,
}

/// Read-only peak meter of one signal, horizontal when wider than tall and vertical otherwise.
/// A left click resets the held-peak readout.
pub struct PeakMeterWidget {
    feed: Rc<RefCell<PeakFeed>>,
    signal: PeakSignal,
    readout: bool,
}

/// Decorative dB scale of the peak meters, horizontal under horizontal meters and vertical between vertical ones.
pub struct PeakScale {
    /// Levels at the two ends of the scale.
    range: MeterRange,
}

/// Signal that a peak meter shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeakSignal {
    /// Half sum of the output channels.
    Mid,
    /// Half difference of the output channels.
    Side,
}

impl PeakFeed {
    /// Starts both meters silent.
    pub fn new(range: MeterRange, take_peaks: impl Fn() -> MidSidePeaks + 'static) -> Self {
        Self {
            take_peaks: Box::new(take_peaks),
            mid: PeakBallistics::new(),
            side: PeakBallistics::new(),
            range,
            updated: None,
        }
    }

    /// Takes the peaks measured since the previous frame and advances both meters by the frame's elapsed time.
    pub fn advance(&mut self, now: Instant) {
        if self.updated == Some(now) {
            return;
        }
        let elapsed = self
            .updated
            .map_or(0.0, |updated| now.saturating_duration_since(updated).as_secs_f64());
        self.updated = Some(now);
        let peaks = (self.take_peaks)();
        let _ = self.mid.push(peaks.mid, elapsed, self.range);
        let _ = self.side.push(peaks.side, elapsed, self.range);
    }

    /// Returns one signal's ballistics.
    #[must_use]
    pub const fn meter(&self, signal: PeakSignal) -> &PeakBallistics {
        match signal {
            PeakSignal::Mid => &self.mid,
            PeakSignal::Side => &self.side,
        }
    }

    /// Returns the levels at the two ends of the bars.
    #[must_use]
    pub const fn range(&self) -> MeterRange {
        self.range
    }

    /// Shows the levels between the ends of a range. The measured levels and held peaks stay as they are.
    pub const fn set_range(&mut self, range: MeterRange) {
        self.range = range;
    }

    /// Restarts one signal's held-peak readout from its next peak.
    pub fn reset_hold(&mut self, signal: PeakSignal) {
        let _ = match signal {
            PeakSignal::Mid => self.mid.reset_hold(),
            PeakSignal::Side => self.side.reset_hold(),
        };
    }
}

impl PeakMeterWidget {
    /// Describes one signal's meter, with or without the held-peak readout.
    pub const fn new(feed: Rc<RefCell<PeakFeed>>, signal: PeakSignal, readout: bool) -> Self {
        Self { feed, signal, readout }
    }
}

impl<Message, Renderer> Widget<Message, Theme, Renderer> for PeakMeterWidget
where
    Renderer: text::Renderer<Font = iced::Font>,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut tree::Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    /// Advances the shared ballistics on every native frame while visible,
    /// and resets the held peak on a left click.
    fn update(
        &mut self,
        _: &mut tree::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if !is_visible(bounds, viewport) {
            return;
        }
        match event {
            Event::Window(iced::window::Event::RedrawRequested(now)) => {
                self.feed.borrow_mut().advance(*now);
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(bounds) => {
                self.feed.borrow_mut().reset_hold(self.signal);
                shell.capture_event();
                shell.request_redraw();
            }
            _ => {}
        }
    }

    /// Draws the caption, the bar with its marks, and the readout, which names its unit where it fits.
    fn draw(
        &self,
        _: &tree::Tree,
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
        let feed = self.feed.borrow();
        let meter = feed.meter(self.signal);
        let colors = theme::palette(theme);
        let color = colors.color(self.signal.role());
        let geometry = MeterGeometry::new(bounds, self.readout);
        let alignment = if geometry.vertical {
            text::Alignment::Center
        } else {
            text::Alignment::Left
        };
        draw_line(
            renderer,
            self.signal.caption().into(),
            geometry.caption,
            LineStyle {
                font: theme::SEMIBOLD,
                size: CAPTION_SIZE,
                color,
                alignment,
            },
            &clip,
        );
        if let Some(readout) = geometry.readout {
            let unit = if readout.width < READOUT_WIDTH { "" } else { " dB" };
            draw_line(
                renderer,
                format!("{}{unit}", meter.readout_text()),
                readout,
                LineStyle {
                    font: theme::MONO,
                    size: READOUT_SIZE,
                    color: if meter.over() {
                        colors.alert
                    } else {
                        colors.text_secondary
                    },
                    alignment,
                },
                &clip,
            );
        }
        draw_bar(renderer, &geometry, feed.range, meter, color, colors);
    }
}

impl PeakScale {
    /// Describes the scale of a range, inside the bounds of [`peak_scale_bounds`](super::peak_scale_bounds).
    #[must_use]
    pub const fn new(range: MeterRange) -> Self {
        Self { range }
    }
}

impl<Message, Renderer> Widget<Message, Theme, Renderer> for PeakScale
where
    Renderer: text::Renderer<Font = iced::Font>,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut tree::Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    /// Draws the numbers that fit and the ticks between them. The 0 dBFS tick continues the line of the meters.
    fn draw(
        &self,
        _: &tree::Tree,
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
        let numbers = scale_numbers(bounds, self.range, SCALE_SIZE, |content| {
            theme::text_width(content, theme::MONO, SCALE_SIZE)
        });
        for tick in scale_ticks(bounds, self.range, &numbers) {
            let color = if tick.decibels == 0 {
                colors.text_secondary
            } else {
                colors.muted
            };
            fill(renderer, tick.bounds, color);
        }
        for number in numbers {
            draw_line(
                renderer,
                peak_scale_text(number.decibels),
                number.bounds,
                LineStyle {
                    font: theme::MONO,
                    size: SCALE_SIZE,
                    color: colors.text_secondary,
                    alignment: text::Alignment::Center,
                },
                &clip,
            );
        }
    }
}

impl PeakSignal {
    /// Returns the caption before the bar.
    #[must_use]
    pub const fn caption(self) -> &'static str {
        match self {
            Self::Mid => "M",
            Self::Side => "S",
        }
    }

    /// Explains the meter.
    #[must_use]
    pub fn hint(self) -> String {
        format!(
            "{} peak of the final output, after Mono. The bar follows the peaks and falls at 24 dB per second. \
             The marker holds the recent peak for 1 second, then falls at 12 dB per second. \
             The number is the highest peak since it was last clicked, highlighted above 0 dBFS",
            match self {
                Self::Mid => "Mid",
                Self::Side => "Side",
            }
        )
    }

    /// Returns the color role of the bar and its caption.
    #[must_use]
    pub const fn role(self) -> ColorRole {
        match self {
            Self::Mid => ColorRole::Accent,
            Self::Side => ColorRole::Side,
        }
    }
}

impl<'a, Message: 'a, Renderer> From<PeakMeterWidget> for Element<'a, Message, Theme, Renderer>
where
    Renderer: text::Renderer<Font = iced::Font> + 'a,
{
    fn from(meter: PeakMeterWidget) -> Self {
        Self::new(meter)
    }
}

impl<'a, Message: 'a, Renderer> From<PeakScale> for Element<'a, Message, Theme, Renderer>
where
    Renderer: text::Renderer<Font = iced::Font> + 'a,
{
    fn from(scale: PeakScale) -> Self {
        Self::new(scale)
    }
}

/// Draws a meter's track, the bar in the signal's color with its part above 0 dBFS in the alert color,
/// the peak-hold marker, and the 0 dBFS line. A level below the range draws no bar or marker.
fn draw_bar(
    renderer: &mut impl iced::advanced::Renderer,
    geometry: &MeterGeometry,
    range: MeterRange,
    meter: &PeakBallistics,
    color: Color,
    colors: &Palette,
) {
    let all = Radius::new(TRACK_RADIUS);
    fill_rounded(renderer, geometry.track, all, colors.control);
    let bottom = f32::from(range.bottom());
    let (start, end) = if geometry.vertical {
        (
            Radius::default().bottom(TRACK_RADIUS),
            Radius::default().top(TRACK_RADIUS),
        )
    } else {
        (
            Radius::default().left(TRACK_RADIUS),
            Radius::default().right(TRACK_RADIUS),
        )
    };
    let level = meter.level();
    let clipped = level > f32::from(range.top());
    if level > 0.0 {
        // The bar below 0 dBFS never reaches the far end, because the range starts below 0 dBFS.
        fill_rounded(renderer, geometry.track_below_zero(range), start, color);
        let above = geometry.filled(range, BarStart::Zero, level);
        fill_rounded(
            renderer,
            above,
            if clipped { end } else { Radius::default() },
            colors.alert,
        );
    } else if level >= bottom {
        let bar = geometry.filled(range, BarStart::Track, level);
        fill_rounded(renderer, bar, if clipped { all } else { start }, color);
    }
    if meter.hold() >= bottom {
        let marker = if meter.hold() > 0.0 {
            colors.alert
        } else {
            mix(color, colors.text_strong, HOLD_MARKER_EMPHASIS)
        };
        fill(renderer, geometry.hold_marker(range, meter.hold()), marker);
    }
    if let Some(line) = geometry.zero_line(range) {
        fill(renderer, line, colors.text_secondary);
    }
}

/// Fills an area with rounded corners.
fn fill_rounded(renderer: &mut impl iced::advanced::Renderer, bounds: Rectangle, radius: Radius, color: Color) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border: Border::default().rounded(radius),
            ..renderer::Quad::default()
        },
        color,
    );
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_feed_takes_peaks_once_per_frame_and_resets_one_hold() {
        let published = Rc::new(Cell::new(MidSidePeaks { mid: 0.5, side: 0.25 }));
        let source = Rc::clone(&published);
        let mut feed = PeakFeed::new(MeterRange::default(), move || source.take());
        let start = Instant::now();
        feed.advance(start);
        let mid = feed.meter(PeakSignal::Mid).held_peak().expect("mid peak");
        let side = feed.meter(PeakSignal::Side).held_peak().expect("side peak");
        assert!((mid + 6.0206).abs() < 0.001, "{mid}");
        assert!((side + 12.0412).abs() < 0.001, "{side}");
        // A second meter redrawing in the same frame takes nothing.
        published.set(MidSidePeaks { mid: 1.0, side: 1.0 });
        feed.advance(start);
        assert_eq!(feed.meter(PeakSignal::Mid).held_peak(), Some(mid));
        assert_eq!(published.take(), MidSidePeaks { mid: 1.0, side: 1.0 });
        feed.reset_hold(PeakSignal::Mid);
        assert_eq!(feed.meter(PeakSignal::Mid).held_peak(), None);
        assert_eq!(feed.meter(PeakSignal::Side).held_peak(), Some(side));
        feed.advance(start + Duration::from_millis(500));
        assert_eq!(feed.meter(PeakSignal::Mid).held_peak(), None);
        assert!(feed.meter(PeakSignal::Mid).level() < mid);
    }
}
