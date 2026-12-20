//! Full-band inspector at the right of the editor: open, a panel of the full-band Mid, Side, and Width sliders,
//! Mid and Side peak meters of the final output, the full-band correlation, and its history lane,
//! and collapsed, a narrow rail with the chevron and live Mid and Side peak meters around a vertical scale.
//!
//! The geometry is computed by pure layouts, so tests check alignment without drawing.
//! The peak meters share one feed that takes the published peaks once per native frame.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer, text, widget::tree};
use iced::{Border, Color, Element, Event, Length, Point, Rectangle, Size, Theme, mouse};
use iced_baseview as iced;
use image_control_dsp::SharedState;

use super::{layout as editor_layout, theme};
use crate::peak_meter::{
    PEAK_METER_MIN_DB, PeakBallistics, peak_meter_proportion, peak_scale_text, scale_labels, scale_ticks,
};

/// Inner margin of the panel.
const MARGIN: f32 = 10.0;
/// Height of the title row and the chevron cell.
pub(super) const TITLE_HEIGHT: f32 = 22.0;
/// Number of slider rows in the open panel.
const SLIDER_ROWS: usize = 3;
/// Height of a horizontal peak meter row.
const METER_ROW_HEIGHT: f32 = 14.0;
/// Gap between the two peak meter rows.
const METER_GAP: f32 = 2.0;
/// Height of the horizontal scale under the peak meters.
const SCALE_HEIGHT: f32 = 14.0;
/// Gap between sections.
const ROW_GAP: f32 = 6.0;
/// Width of a rail meter column, which fits its caption above the bar.
const RAIL_METER_WIDTH: f32 = 10.0;
/// Width of the rail's scale column between the meters, which fits a number such as -48.
const RAIL_SCALE_WIDTH: f32 = 16.0;
/// Gap above the rail's meters, below the chevron.
const RAIL_METER_TOP_GAP: f32 = 4.0;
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

/// Mid and Side ballistics of the final output, advanced once per native frame by whichever meter redraws first.
pub(super) struct PeakFeed {
    /// Published peaks, read and cleared without locking audio processing.
    shared: Arc<SharedState>,
    /// Mid peak ballistics.
    mid: PeakBallistics,
    /// Side peak ballistics.
    side: PeakBallistics,
    /// Frame time of the latest update, so meters redrawing in the same frame take the peaks once.
    updated: Option<Instant>,
}

/// One captioned slider row of the open panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SliderRow {
    /// Caption above the slider.
    pub label: Rectangle,
    /// Slider with its value box.
    pub slider: Rectangle,
}

/// Areas of the open panel, relative to the panel, from the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PanelLayout {
    /// Title text.
    pub title: Rectangle,
    /// Chevron cell at the right of the title.
    pub chevron: Rectangle,
    /// Mid, Side, and Width rows.
    pub sliders: [SliderRow; SLIDER_ROWS],
    /// Mid peak meter row.
    pub mid_meter: Rectangle,
    /// Side peak meter row.
    pub side_meter: Rectangle,
    /// Horizontal scale under the meters, spanning exactly their tracks.
    pub scale: Rectangle,
    /// Full-band correlation meter, when the remaining height fits it.
    pub correlation: Option<Rectangle>,
    /// Full-band history lane, when the height after the correlation meter fits it.
    pub history: Option<Rectangle>,
}

/// Areas of the collapsed rail, relative to the rail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RailLayout {
    /// Chevron cell at the top.
    pub chevron: Rectangle,
    /// Vertical Mid peak meter on the left.
    pub mid_meter: Rectangle,
    /// Vertical Side peak meter on the right.
    pub side_meter: Rectangle,
    /// Vertical scale between the meters, spanning exactly their tracks.
    pub scale: Rectangle,
}

/// Read-only peak meter of one signal, horizontal when wider than tall and vertical otherwise.
/// A left click resets the held-peak readout.
pub(super) struct PeakMeterWidget {
    feed: Rc<RefCell<PeakFeed>>,
    signal: PeakSignal,
    readout: bool,
}

/// Decorative dB scale of the peak meters, horizontal under the open panel's meters and vertical in the rail.
pub(super) struct PeakScale;

/// Signal that a peak meter shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PeakSignal {
    /// Half sum of the output channels.
    Mid,
    /// Half difference of the output channels.
    Side,
}

impl PeakFeed {
    /// Starts both meters silent.
    pub const fn new(shared: Arc<SharedState>) -> Self {
        Self {
            shared,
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
        let peaks = self.shared.take_mid_side_peaks();
        let _ = self.mid.push(peaks.mid, elapsed);
        let _ = self.side.push(peaks.side, elapsed);
    }

    /// Returns one signal's ballistics.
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

impl PanelLayout {
    /// Lays out the open panel from the top: the title with the chevron, each slider below its caption,
    /// the Mid and Side meters with the scale under their tracks,
    /// then the correlation meter and the history lane only while they fit.
    pub fn new(size: Size) -> Self {
        let left = MARGIN;
        let width = MARGIN.mul_add(-2.0, size.width).max(0.0);
        let bottom = size.height - MARGIN;
        let row = |y: f32, height: f32| editor_layout::rect(left, y, width, height);
        let title_row = row(MARGIN, TITLE_HEIGHT);
        let mut y = MARGIN + TITLE_HEIGHT + ROW_GAP;
        let sliders = std::array::from_fn(|_| {
            let slider_row = SliderRow {
                label: row(y, editor_layout::SLIDER_LABEL_HEIGHT),
                slider: row(y + editor_layout::SLIDER_LABEL_HEIGHT, editor_layout::SLIDER_HEIGHT),
            };
            y += editor_layout::SLIDER_LABEL_HEIGHT + editor_layout::SLIDER_HEIGHT;
            slider_row
        });
        y += ROW_GAP;
        let mid_meter = row(y, METER_ROW_HEIGHT);
        y += METER_ROW_HEIGHT + METER_GAP;
        let side_meter = row(y, METER_ROW_HEIGHT);
        y += METER_ROW_HEIGHT;
        let track = track_bounds(side_meter, true);
        let scale = editor_layout::rect(track.x, y, track.width, SCALE_HEIGHT);
        y += SCALE_HEIGHT + ROW_GAP;
        let correlation =
            (bottom - y >= editor_layout::CORRELATION_HEIGHT).then(|| row(y, editor_layout::CORRELATION_HEIGHT));
        let history_y = y + editor_layout::CORRELATION_HEIGHT;
        let history = correlation
            .filter(|_| bottom - history_y >= editor_layout::HISTORY_HEIGHT)
            .map(|_| row(history_y, bottom - history_y));
        Self {
            title: Rectangle {
                width: width - TITLE_HEIGHT,
                ..title_row
            },
            chevron: editor_layout::rect(left + width - TITLE_HEIGHT, MARGIN, TITLE_HEIGHT, TITLE_HEIGHT),
            sliders,
            mid_meter,
            side_meter,
            scale,
            correlation,
            history,
        }
    }
}

impl RailLayout {
    /// Lays out the rail: the chevron at the top,
    /// then the captioned Mid and Side meters with the numbered scale between them, spanning exactly their tracks.
    pub fn new(size: Size) -> Self {
        let inset = MARGIN * 0.5;
        let chevron = editor_layout::rect((size.width - TITLE_HEIGHT) * 0.5, inset, TITLE_HEIGHT, TITLE_HEIGHT);
        let top = inset + TITLE_HEIGHT + RAIL_METER_TOP_GAP;
        let height = (size.height - inset - top).max(0.0);
        let meters_width = RAIL_METER_WIDTH.mul_add(2.0, RAIL_SCALE_WIDTH);
        let left = (size.width - meters_width) * 0.5;
        let mid_meter = editor_layout::rect(left, top, RAIL_METER_WIDTH, height);
        let side_meter = editor_layout::rect(left + meters_width - RAIL_METER_WIDTH, top, RAIL_METER_WIDTH, height);
        let track = track_bounds(mid_meter, false);
        Self {
            chevron,
            mid_meter,
            side_meter,
            scale: editor_layout::rect(left + RAIL_METER_WIDTH, track.y, RAIL_SCALE_WIDTH, track.height),
        }
    }
}

impl PeakMeterWidget {
    /// Describes one signal's meter, with the held-peak readout in the open panel and without it in the rail.
    pub(super) const fn new(feed: Rc<RefCell<PeakFeed>>, signal: PeakSignal, readout: bool) -> Self {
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
        if !visible(bounds, viewport) {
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

    /// Draws the caption, the track, the bar in the signal's colour with its part above 0 dBFS in orange,
    /// the peak-hold marker, the 0 dBFS tick, and the readout.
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
        let meter = feed.meter(self.signal);
        let vertical = bounds.height > bounds.width;
        let colour = self.signal.colour();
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
        label(
            renderer,
            self.signal.caption().into(),
            caption,
            theme::SEMIBOLD,
            CAPTION_SIZE,
            colour,
            if vertical {
                text::Alignment::Center
            } else {
                text::Alignment::Left
            },
            &clip,
        );
        if self.readout {
            label(
                renderer,
                format!("{} dB", meter.readout_text()),
                Rectangle {
                    x: bounds.x + bounds.width - READOUT_WIDTH,
                    width: READOUT_WIDTH,
                    ..bounds
                },
                theme::MONO,
                READOUT_SIZE,
                if meter.over() {
                    theme::ORANGE
                } else {
                    theme::GREY_MIDDLE_LIGHT
                },
                text::Alignment::Right,
                &clip,
            );
        }
        draw_bar(renderer, track_bounds(bounds, self.readout), meter, colour);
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
        let vertical = bounds.height > bounds.width;
        for decibels in scale_ticks() {
            let proportion = peak_meter_proportion(decibels);
            if vertical {
                let y = (bounds.y + bounds.height - 1.0).min(bounds.height.mul_add(1.0 - proportion, bounds.y));
                for x in [bounds.x, bounds.x + bounds.width - SCALE_TICK_LENGTH] {
                    quad(
                        renderer,
                        editor_layout::rect(x, y, SCALE_TICK_LENGTH, 1.0),
                        theme::GREY_MIDDLE,
                    );
                }
            } else {
                let x = (bounds.x + bounds.width - 1.0).min(bounds.width.mul_add(proportion, bounds.x));
                quad(
                    renderer,
                    editor_layout::rect(x, bounds.y, 1.0, SCALE_TICK_LENGTH),
                    theme::GREY_MIDDLE,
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
            label(
                renderer,
                content,
                area,
                theme::MONO,
                SCALE_SIZE,
                theme::GREY_MIDDLE_LIGHT,
                text::Alignment::Center,
                &clip,
            );
        }
    }
}

impl PeakSignal {
    /// Returns the caption before the bar.
    pub const fn caption(self) -> &'static str {
        match self {
            Self::Mid => "M",
            Self::Side => "S",
        }
    }

    /// Explains the meter with the C++ wording.
    pub fn hint(self) -> String {
        format!(
            "{} peak of the final output, after Mono. The bar follows the peaks and falls at 24 dB per second.              The marker holds the recent peak for 1 second, then falls at 12 dB per second.              The number is the highest peak since it was last clicked, highlighted above 0 dBFS",
            match self {
                Self::Mid => "Mid",
                Self::Side => "Side",
            }
        )
    }

    /// Returns the colour of the bar and its caption.
    pub const fn colour(self) -> Color {
        match self {
            Self::Mid => theme::BLUE,
            Self::Side => theme::GREEN,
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
pub(super) fn track_bounds(bounds: Rectangle, readout: bool) -> Rectangle {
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

/// Draws a meter's track, the bar in the signal's colour with its part above 0 dBFS in orange,
/// the peak-hold marker, and the 0 dBFS tick, along the track's long axis.
fn draw_bar(renderer: &mut impl iced::advanced::Renderer, track: Rectangle, meter: &PeakBallistics, colour: Color) {
    let vertical = track.height > track.width;
    renderer.fill_quad(
        renderer::Quad {
            bounds: track,
            border: Border::default().rounded(TRACK_RADIUS),
            ..renderer::Quad::default()
        },
        theme::GREY_MEDIUM,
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
        quad(renderer, span(0.0, filled.min(zero)), colour);
        if filled > zero {
            quad(renderer, span(zero, filled), theme::ORANGE);
        }
    }
    if meter.hold().is_finite() && meter.hold() >= PEAK_METER_MIN_DB {
        let held = peak_meter_proportion(meter.hold());
        let marker = if meter.hold() > 0.0 {
            theme::ORANGE
        } else {
            brighter(colour)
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
        quad(renderer, bounds, marker);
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
    quad(renderer, tick, theme::GREY_MIDDLE_LIGHT);
}

/// Returns a scale number's extent along the scale: its width on a horizontal scale, its font size on a vertical one.
fn scale_label_size(content: &str, vertical: bool) -> f32 {
    if vertical {
        SCALE_SIZE
    } else {
        theme::text_width(content, theme::MONO, SCALE_SIZE)
    }
}

/// Lightens a colour a third of the way to white, for the peak-hold marker below 0 dBFS.
fn brighter(colour: Color) -> Color {
    let lift = |channel: f32| (1.0 - channel).mul_add(1.0 / 3.0, channel);
    Color {
        r: lift(colour.r),
        g: lift(colour.g),
        b: lift(colour.b),
        ..colour
    }
}

/// Draws one line of text centred vertically in an area.
#[expect(
    clippy::too_many_arguments,
    reason = "Each argument is an independent text attribute"
)]
fn label(
    renderer: &mut impl text::Renderer<Font = iced::Font>,
    content: String,
    bounds: Rectangle,
    font: iced::Font,
    size: f32,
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
            size: size.into(),
            line_height: text::LineHeight::Relative(1.0),
            font,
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

/// Fills a rectangle without a border.
fn quad(renderer: &mut impl iced::advanced::Renderer, bounds: Rectangle, color: Color) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            ..renderer::Quad::default()
        },
        color,
    );
}

/// Reports whether an area is drawable inside the viewport.
fn visible(bounds: Rectangle, viewport: &Rectangle) -> bool {
    bounds.width > 0.0
        && bounds.height > 0.0
        && bounds
            .intersection(viewport)
            .is_some_and(|clip| clip.width > 0.0 && clip.height > 0.0)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_minimum_height_and_rail_width_fit_their_contents_exactly() {
        let rows = SLIDER_ROWS as f32 * (editor_layout::SLIDER_LABEL_HEIGHT + editor_layout::SLIDER_HEIGHT);
        let meters = METER_ROW_HEIGHT.mul_add(2.0, METER_GAP) + SCALE_HEIGHT;
        assert_eq!(
            ROW_GAP.mul_add(2.0, MARGIN.mul_add(2.0, TITLE_HEIGHT)) + rows + meters,
            editor_layout::FULL_BAND_PANEL_MIN_HEIGHT
        );
        assert!(editor_layout::FULL_BAND_RAIL_WIDTH >= RAIL_METER_WIDTH.mul_add(2.0, RAIL_SCALE_WIDTH));
    }

    #[test]
    fn the_minimum_panel_fits_the_sliders_and_meters_but_not_the_correlation() {
        let layout = PanelLayout::new(Size::new(
            editor_layout::FULL_BAND_PANEL_WIDTH,
            editor_layout::FULL_BAND_PANEL_MIN_HEIGHT,
        ));
        assert_eq!(
            layout.scale.y + layout.scale.height,
            editor_layout::FULL_BAND_PANEL_MIN_HEIGHT - MARGIN
        );
        assert_eq!(layout.correlation, None);
        assert_eq!(layout.history, None);
        assert_eq!(
            layout.chevron.x + layout.chevron.width,
            editor_layout::FULL_BAND_PANEL_WIDTH - MARGIN
        );
        assert_eq!(layout.title.width + layout.chevron.width, layout.mid_meter.width);
        for (index, row) in layout.sliders.iter().enumerate() {
            assert_eq!(row.label.height, editor_layout::SLIDER_LABEL_HEIGHT);
            assert_eq!(row.label.y + row.label.height, row.slider.y);
            assert_eq!(
                row.slider.width,
                2.0f32.mul_add(-MARGIN, editor_layout::FULL_BAND_PANEL_WIDTH)
            );
            if let Some(next) = layout.sliders.get(index + 1) {
                assert_eq!(row.slider.y + row.slider.height, next.label.y);
            }
        }
    }

    #[test]
    fn the_correlation_and_history_lane_appear_only_when_they_fit() {
        let width = editor_layout::FULL_BAND_PANEL_WIDTH;
        let base = editor_layout::FULL_BAND_PANEL_MIN_HEIGHT + ROW_GAP;
        let correlation_only = PanelLayout::new(Size::new(width, base + editor_layout::CORRELATION_HEIGHT));
        let correlation = correlation_only.correlation.expect("the correlation fits");
        assert_eq!(correlation.width, 2.0f32.mul_add(-MARGIN, width));
        assert_eq!(correlation_only.history, None);
        let both = PanelLayout::new(Size::new(
            width,
            base + editor_layout::CORRELATION_HEIGHT + editor_layout::HISTORY_HEIGHT,
        ));
        let history = both.history.expect("the history lane fits");
        assert_eq!(history.height, editor_layout::HISTORY_HEIGHT);
        assert_eq!(history.width, 2.0f32.mul_add(-MARGIN, width));
        // A taller panel gives the lane the rest of the height.
        let tall = PanelLayout::new(Size::new(width, 900.0));
        assert_eq!(tall.history.map(|lane| lane.y + lane.height), Some(900.0 - MARGIN));
    }

    #[test]
    fn scales_span_exactly_the_meter_tracks() {
        let panel = PanelLayout::new(Size::new(editor_layout::FULL_BAND_PANEL_WIDTH, 500.0));
        for meter in [panel.mid_meter, panel.side_meter] {
            let track = track_bounds(meter, true);
            assert_eq!(track.x, panel.scale.x);
            assert_eq!(track.width, panel.scale.width);
            assert_eq!(track.height, TRACK_THICKNESS);
            assert_eq!(
                track.x + track.width,
                meter.x + meter.width - READOUT_WIDTH - READOUT_GAP
            );
        }
        let rail = RailLayout::new(Size::new(editor_layout::FULL_BAND_RAIL_WIDTH, 600.0));
        for meter in [rail.mid_meter, rail.side_meter] {
            let track = track_bounds(meter, false);
            assert_eq!(track.y, rail.scale.y);
            assert_eq!(track.height, rail.scale.height);
            assert_eq!(track.width, TRACK_THICKNESS);
        }
        assert_eq!(rail.mid_meter.x + rail.mid_meter.width, rail.scale.x);
        assert_eq!(rail.scale.x + rail.scale.width, rail.side_meter.x);
        assert_eq!(
            rail.mid_meter.x - 0.0,
            editor_layout::FULL_BAND_RAIL_WIDTH - (rail.side_meter.x + rail.side_meter.width)
        );
        assert_eq!(
            rail.chevron.y + rail.chevron.height + RAIL_METER_TOP_GAP,
            rail.mid_meter.y
        );
        assert_eq!(rail.mid_meter.y + rail.mid_meter.height, MARGIN.mul_add(-0.5, 600.0));
    }

    #[test]
    fn the_feed_takes_published_peaks_once_per_frame_and_resets_one_hold() {
        let mut imager = image_control_dsp::Imager::new();
        assert!(imager.prepare(48_000.0));
        let shared = imager.shared();
        shared.set_peak_metering_enabled(true);
        let mut process = |frames: usize, frame: [f32; 2]| {
            imager.begin_block();
            for _ in 0..frames {
                let _ = imager.process_frame(frame);
            }
            // The next block raises the shared peaks of this one.
            imager.begin_block();
        };
        // Wait for the latency to pass, so the processed frames reach the output.
        process(8192, [0.5, 0.25]);
        let mut feed = PeakFeed::new(Arc::clone(&shared));
        let start = Instant::now();
        feed.advance(start);
        let mid = feed.meter(PeakSignal::Mid).held_peak().expect("mid peak");
        let side = feed.meter(PeakSignal::Side).held_peak().expect("side peak");
        assert!(20.0f32.mul_add(-0.375_f32.log10(), mid).abs() < 0.01, "{mid}");
        assert!(20.0f32.mul_add(-0.125_f32.log10(), side).abs() < 0.01, "{side}");
        // A second meter redrawing in the same frame takes nothing.
        feed.advance(start);
        assert_eq!(feed.meter(PeakSignal::Mid).held_peak(), Some(mid));
        feed.reset_hold(PeakSignal::Mid);
        assert_eq!(feed.meter(PeakSignal::Mid).held_peak(), None);
        assert_eq!(feed.meter(PeakSignal::Side).held_peak(), Some(side));
        feed.advance(start + Duration::from_millis(500));
        assert_eq!(feed.meter(PeakSignal::Mid).held_peak(), None);
        assert!(feed.meter(PeakSignal::Mid).level() < mid);
        assert_eq!(PeakSignal::Mid.caption(), "M");
        assert_eq!(PeakSignal::Side.caption(), "S");
        assert_eq!(PeakSignal::Side.colour(), theme::GREEN);
    }
}
