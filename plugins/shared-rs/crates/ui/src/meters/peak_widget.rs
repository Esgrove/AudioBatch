//! Peak meters of the Mid and Side output signals with their shared dB scale.
//!
//! The meters share one feed that takes the published peaks once per native frame.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer, text, widget::tree};
use iced::{Border, Color, Element, Event, Length, Rectangle, Size, Theme, mouse};
use iced_baseview as iced;

use super::peak::{
    PEAK_METER_MIN_DB, PeakBallistics, peak_meter_proportion, peak_scale_text, scale_labels, scale_ticks,
};
use crate::drawing::{LineStyle, draw_line, fill, is_visible};
use crate::theme::{self, ColorRole, Palette};

/// Thickness of a peak meter bar.
const TRACK_THICKNESS: f32 = 6.0;
/// Thickness of the peak-hold marker.
const HOLD_MARKER_THICKNESS: f32 = 2.0;
/// Width of the caption before a horizontal meter's bar.
const CAPTION_WIDTH: f32 = 12.0;
/// Height of the caption above a vertical meter's bar.
const CAPTION_HEIGHT: f32 = 13.0;
/// Gap between a caption and its bar.
const CAPTION_GAP: f32 = 4.0;
/// Width of the readout beside a horizontal peak meter.
const READOUT_WIDTH: f32 = 58.0;
/// Gap between a horizontal meter and its readout.
const READOUT_GAP: f32 = 4.0;
/// Length of a scale tick.
const SCALE_TICK_LENGTH: f32 = 3.0;
/// Font size of the meter captions.
const CAPTION_SIZE: f32 = 11.0;
/// Font size of the peak readouts.
const READOUT_SIZE: f32 = 11.0;
/// Font size of the scale numbers.
const SCALE_SIZE: f32 = 9.0;
/// Corner radius of a meter track.
const TRACK_RADIUS: f32 = 3.0;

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
pub struct PeakScale;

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
    pub fn new(take_peaks: impl Fn() -> MidSidePeaks + 'static) -> Self {
        Self {
            take_peaks: Box::new(take_peaks),
            mid: PeakBallistics::new(),
            side: PeakBallistics::new(),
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
        let _ = self.mid.push(peaks.mid, elapsed);
        let _ = self.side.push(peaks.side, elapsed);
    }

    /// Returns one signal's ballistics.
    #[must_use]
    pub const fn meter(&self, signal: PeakSignal) -> &PeakBallistics {
        match signal {
            PeakSignal::Mid => &self.mid,
            PeakSignal::Side => &self.side,
        }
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

    /// Draws the caption, the track, the bar in the signal's color with its part above 0 dBFS in orange,
    /// the peak-hold marker, the 0 dBFS tick, and the readout.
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
        let vertical = bounds.height > bounds.width;
        let color = colors.color(self.signal.role());
        let caption = if vertical {
            Rectangle {
                height: CAPTION_HEIGHT,
                ..bounds
            }
        } else {
            Rectangle {
                width: CAPTION_WIDTH,
                ..bounds
            }
        };
        draw_line(
            renderer,
            self.signal.caption().into(),
            caption,
            LineStyle {
                font: theme::SEMIBOLD,
                size: CAPTION_SIZE,
                color,
                alignment: if vertical {
                    text::Alignment::Center
                } else {
                    text::Alignment::Left
                },
            },
            &clip,
        );
        if self.readout {
            draw_line(
                renderer,
                format!("{} dB", meter.readout_text()),
                Rectangle {
                    x: bounds.x + bounds.width - READOUT_WIDTH,
                    width: READOUT_WIDTH,
                    ..bounds
                },
                LineStyle {
                    font: theme::MONO,
                    size: READOUT_SIZE,
                    color: if meter.over() {
                        colors.alert
                    } else {
                        colors.text_secondary
                    },
                    alignment: text::Alignment::Right,
                },
                &clip,
            );
        }
        draw_bar(renderer, peak_track(bounds, self.readout), meter, color, colors);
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

    /// Draws a tick every 6 dB along the long axis, and the numbers that fit.
    /// Horizontal ticks hang from the top edge with the numbers below them.
    /// Vertical ticks point in from both edges toward the meters on each side, with the numbers between them.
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
        let vertical = bounds.height > bounds.width;
        for decibels in scale_ticks() {
            let proportion = peak_meter_proportion(decibels);
            if vertical {
                let y = (bounds.y + bounds.height - 1.0).min(bounds.height.mul_add(1.0 - proportion, bounds.y));
                for x in [bounds.x, bounds.x + bounds.width - SCALE_TICK_LENGTH] {
                    fill(
                        renderer,
                        Rectangle::new(iced::Point::new(x, y), Size::new(SCALE_TICK_LENGTH, 1.0)),
                        colors.muted,
                    );
                }
            } else {
                let x = (bounds.x + bounds.width - 1.0).min(bounds.width.mul_add(proportion, bounds.x));
                fill(
                    renderer,
                    Rectangle::new(iced::Point::new(x, bounds.y), Size::new(1.0, SCALE_TICK_LENGTH)),
                    colors.muted,
                );
            }
        }
        let length = if vertical { bounds.height } else { bounds.width };
        for decibels in scale_labels(length, vertical, |content| scale_label_size(content, vertical)) {
            let content = peak_scale_text(decibels);
            let size = scale_label_size(&content, vertical);
            let proportion = peak_meter_proportion(decibels);
            let area = if vertical {
                let centre = bounds.height.mul_add(1.0 - proportion, bounds.y);
                Rectangle {
                    y: size
                        .mul_add(-0.5, centre)
                        .clamp(bounds.y, bounds.y + bounds.height - size),
                    height: size,
                    ..bounds
                }
            } else {
                let centre = bounds.width.mul_add(proportion, bounds.x);
                Rectangle {
                    x: size
                        .mul_add(-0.5, centre)
                        .clamp(bounds.x, bounds.x + bounds.width - size),
                    y: bounds.y + SCALE_TICK_LENGTH,
                    width: size,
                    height: bounds.height - SCALE_TICK_LENGTH,
                }
            };
            draw_line(
                renderer,
                content,
                area,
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

/// Returns a meter's bar track: below the caption of a vertical meter,
/// and after the caption and before the readout of a horizontal one. The scales line up with it.
#[must_use]
pub fn peak_track(bounds: Rectangle, readout: bool) -> Rectangle {
    if bounds.height > bounds.width {
        let top = bounds.y + CAPTION_HEIGHT + CAPTION_GAP;
        let width = bounds.width.min(TRACK_THICKNESS);
        return Rectangle {
            x: (bounds.width - width).mul_add(0.5, bounds.x),
            y: top,
            width,
            height: (bounds.y + bounds.height - top).max(0.0),
        };
    }
    let left = bounds.x + CAPTION_WIDTH + CAPTION_GAP;
    let right = bounds.x + bounds.width - if readout { READOUT_WIDTH + READOUT_GAP } else { 0.0 };
    let height = bounds.height.min(TRACK_THICKNESS);
    Rectangle {
        x: left,
        y: (bounds.height - height).mul_add(0.5, bounds.y),
        width: (right - left).max(0.0),
        height,
    }
}

/// Draws a meter's track, the bar in the signal's color with its part above 0 dBFS in orange,
/// the peak-hold marker, and the 0 dBFS tick, along the track's long axis.
fn draw_bar(
    renderer: &mut impl iced::advanced::Renderer,
    track: Rectangle,
    meter: &PeakBallistics,
    color: Color,
    colors: &Palette,
) {
    let vertical = track.height > track.width;
    renderer.fill_quad(
        renderer::Quad {
            bounds: track,
            border: Border::default().rounded(TRACK_RADIUS),
            ..renderer::Quad::default()
        },
        colors.control,
    );
    let span = |start: f32, end: f32| {
        if vertical {
            Rectangle {
                y: track.height.mul_add(1.0 - end, track.y),
                height: track.height * (end - start),
                ..track
            }
        } else {
            Rectangle {
                x: track.width.mul_add(start, track.x),
                width: track.width * (end - start),
                ..track
            }
        }
    };
    let zero = peak_meter_proportion(0.0);
    let filled = if meter.level().is_finite() {
        peak_meter_proportion(meter.level())
    } else {
        0.0
    };
    if filled > 0.0 {
        fill(renderer, span(0.0, filled.min(zero)), color);
        if filled > zero {
            fill(renderer, span(zero, filled), colors.alert);
        }
    }
    if meter.hold().is_finite() && meter.hold() >= PEAK_METER_MIN_DB {
        let held = peak_meter_proportion(meter.hold());
        let marker = if meter.hold() > 0.0 {
            colors.alert
        } else {
            brighter(color)
        };
        let bounds = if vertical {
            Rectangle {
                y: track
                    .height
                    .mul_add(1.0 - held, track.y)
                    .min(track.y + track.height - HOLD_MARKER_THICKNESS),
                height: HOLD_MARKER_THICKNESS,
                ..track
            }
        } else {
            Rectangle {
                x: track
                    .width
                    .mul_add(held, track.x)
                    .min(track.x + track.width - HOLD_MARKER_THICKNESS),
                width: HOLD_MARKER_THICKNESS,
                ..track
            }
        };
        fill(renderer, bounds, marker);
    }
    let tick = if vertical {
        Rectangle {
            y: track.height.mul_add(1.0 - zero, track.y),
            height: 1.0,
            ..track
        }
    } else {
        Rectangle {
            x: track.width.mul_add(zero, track.x),
            width: 1.0,
            ..track
        }
    };
    fill(renderer, tick, colors.text_secondary);
}

/// Returns a scale number's extent along the scale: its width on a horizontal scale, its font size on a vertical one.
fn scale_label_size(content: &str, vertical: bool) -> f32 {
    if vertical {
        SCALE_SIZE
    } else {
        theme::text_width(content, theme::MONO, SCALE_SIZE)
    }
}

/// Lightens a color a third of the way to white, for the peak-hold marker below 0 dBFS.
fn brighter(color: Color) -> Color {
    let lift = |channel: f32| (1.0 - channel).mul_add(1.0 / 3.0, channel);
    Color {
        r: lift(color.r),
        g: lift(color.g),
        b: lift(color.b),
        ..color
    }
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
        let mut feed = PeakFeed::new(move || source.take());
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

    #[test]
    fn tracks_leave_room_for_the_caption_and_the_readout() {
        let horizontal = Rectangle::new(iced::Point::new(10.0, 20.0), Size::new(240.0, 14.0));
        let track = peak_track(horizontal, true);
        assert_eq!(track.height, TRACK_THICKNESS);
        assert_eq!(track.x, horizontal.x + CAPTION_WIDTH + CAPTION_GAP);
        assert_eq!(
            track.x + track.width,
            horizontal.x + horizontal.width - READOUT_WIDTH - READOUT_GAP
        );
        assert_eq!(
            peak_track(horizontal, false).width,
            track.width + READOUT_WIDTH + READOUT_GAP
        );
        let vertical = Rectangle::new(iced::Point::new(4.0, 30.0), Size::new(10.0, 300.0));
        let track = peak_track(vertical, false);
        assert_eq!(track.width, TRACK_THICKNESS);
        assert_eq!(track.y, vertical.y + CAPTION_HEIGHT + CAPTION_GAP);
        assert_eq!(track.y + track.height, vertical.y + vertical.height);
    }
}
