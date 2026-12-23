//! Geometry of the Mid and Side peak meters and the numbered scale beside them, without drawing.
//!
//! A meter is vertical when it is taller than wide.
//! Its track has rounded ends, and only the straight part between them spans the meter range,
//! so the first and the last tick of the scale meet a straight edge of the bar.

use iced::Rectangle;
use iced_baseview as iced;
use plugin_shared_framework::{METER_STEP_DB, MeterRange};

use super::peak::{peak_scale_label_priority, peak_scale_text};

/// Thickness of the hold marker, along the long axis of the meter.
const HOLD_MARKER_THICKNESS: f32 = 2.0;
/// Width of the caption before a horizontal meter's bar.
const CAPTION_WIDTH: f32 = 12.0;
/// Height of the caption above a vertical meter's bar.
const CAPTION_HEIGHT: f32 = 13.0;
/// Gap between a caption and its bar.
const CAPTION_GAP: f32 = 4.0;
/// Width of the readout beside a horizontal meter.
pub(super) const READOUT_WIDTH: f32 = 58.0;
/// Height of the readout below a vertical meter.
const READOUT_HEIGHT: f32 = 13.0;
/// Gap between a bar and its readout.
const READOUT_GAP: f32 = 4.0;
/// Room that a horizontal scale keeps past each end of the levels for its first and last number.
const HORIZONTAL_SCALE_END_ROOM: f32 = 9.0;
/// Room that a vertical scale keeps past each end of the levels for its first and last number.
const VERTICAL_SCALE_END_ROOM: f32 = 5.0;
/// Space kept between two scale numbers.
const SCALE_LABEL_SPACING: f32 = 3.0;
/// Space kept between a scale number and the ticks.
const SCALE_NUMBER_CLEARANCE: f32 = 1.0;
/// Length of a scale tick.
const SCALE_TICK_LENGTH: f32 = 3.0;
/// Thickness of a scale tick and of the 0 dBFS line that it continues.
const SCALE_TICK_THICKNESS: f32 = 1.0;
/// Thickness of a bar.
const TRACK_THICKNESS: f32 = 6.0;
/// Thickness of the bar of a vertical meter with a readout, which is as wide as its number.
const READOUT_TRACK_THICKNESS: f32 = 12.0;

/// Corner radius of a track, half of the corner radius of the other controls.
pub(super) const TRACK_RADIUS: f32 = 3.0;

/// Areas of one meter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeterGeometry {
    /// Short name of the signal, before a horizontal bar and above a vertical one.
    pub caption: Rectangle,
    /// Held-peak readout, after a horizontal bar and below a vertical one.
    pub readout: Option<Rectangle>,
    /// Whole bar with its rounded ends.
    pub track: Rectangle,
    /// Straight part of the bar, which spans exactly the meter range.
    pub levels: Rectangle,
    /// Whether the bar rises from the bottom.
    pub vertical: bool,
}

/// One number of a scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ScaleNumber {
    /// Where the number is drawn.
    pub bounds: Rectangle,
    /// Level in dBFS.
    pub decibels: i16,
}

/// One tick of a scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ScaleTick {
    /// Where the tick is drawn.
    pub bounds: Rectangle,
    /// Level in dBFS.
    pub decibels: i16,
}

/// Where a part of a bar starts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum BarStart {
    /// Rounded start of the track.
    Track,
    /// 0 dBFS, or the top of a range below it.
    Zero,
}

impl MeterGeometry {
    /// Divides the bounds of a meter between its caption, its bar, and an optional readout.
    #[must_use]
    pub fn new(bounds: Rectangle, readout: bool) -> Self {
        if bounds.height > bounds.width {
            Self::vertical(bounds, readout)
        } else {
            Self::horizontal(bounds, readout)
        }
    }

    /// Lays out a meter whose bar rises between the caption and the readout.
    fn vertical(bounds: Rectangle, readout: bool) -> Self {
        let bottom = bounds.y + bounds.height;
        let top = bounds.y + CAPTION_HEIGHT + CAPTION_GAP;
        let track_bottom = bottom - if readout { READOUT_HEIGHT + READOUT_GAP } else { 0.0 };
        let thickness = if readout {
            READOUT_TRACK_THICKNESS
        } else {
            TRACK_THICKNESS
        };
        let width = bounds.width.min(thickness);
        let track = Rectangle {
            x: (bounds.width - width).mul_add(0.5, bounds.x),
            y: top,
            width,
            height: (track_bottom - top).max(0.0),
        };
        Self {
            caption: Rectangle {
                height: CAPTION_HEIGHT,
                ..bounds
            },
            readout: readout.then_some(Rectangle {
                y: bottom - READOUT_HEIGHT,
                height: READOUT_HEIGHT,
                ..bounds
            }),
            track,
            levels: Rectangle {
                y: track.y + TRACK_RADIUS,
                height: TRACK_RADIUS.mul_add(-2.0, track.height).max(0.0),
                ..track
            },
            vertical: true,
        }
    }

    /// Lays out a meter whose bar runs from the caption to the readout.
    fn horizontal(bounds: Rectangle, readout: bool) -> Self {
        let right = bounds.x + bounds.width;
        let left = bounds.x + CAPTION_WIDTH + CAPTION_GAP;
        let track_right = right - if readout { READOUT_WIDTH + READOUT_GAP } else { 0.0 };
        let height = bounds.height.min(TRACK_THICKNESS);
        let track = Rectangle {
            x: left,
            y: (bounds.height - height).mul_add(0.5, bounds.y),
            width: (track_right - left).max(0.0),
            height,
        };
        Self {
            caption: Rectangle {
                width: CAPTION_WIDTH,
                ..bounds
            },
            readout: readout.then_some(Rectangle {
                x: right - READOUT_WIDTH,
                width: READOUT_WIDTH,
                ..bounds
            }),
            track,
            levels: Rectangle {
                x: track.x + TRACK_RADIUS,
                width: TRACK_RADIUS.mul_add(-2.0, track.width).max(0.0),
                ..track
            },
            vertical: false,
        }
    }

    /// Returns the part of the bar between its start and a level, up to its far rounded end above the range.
    pub(super) fn filled(&self, range: MeterRange, start: BarStart, decibels: f32) -> Rectangle {
        let start = match start {
            BarStart::Track if self.vertical => self.track.y + self.track.height,
            BarStart::Track => self.track.x,
            BarStart::Zero => self.position(range.proportion(0.0)),
        };
        let end = if decibels <= f32::from(range.top()) {
            self.position(range.proportion(decibels))
        } else if self.vertical {
            self.track.y
        } else {
            self.track.x + self.track.width
        };
        self.span(start.min(end), start.max(end))
    }

    /// Returns the part of the bar from its start to 0 dBFS, or to the top of a range below it.
    pub(super) fn track_below_zero(&self, range: MeterRange) -> Rectangle {
        self.filled(range, BarStart::Track, f32::from(range.top().min(0)))
    }

    /// Returns the marker of a held level across the bar, inside the levels.
    pub(super) fn hold_marker(&self, range: MeterRange, decibels: f32) -> Rectangle {
        self.across(range.proportion(decibels), HOLD_MARKER_THICKNESS)
    }

    /// Returns the 0 dBFS line across the bar while the range holds it.
    pub(super) fn zero_line(&self, range: MeterRange) -> Option<Rectangle> {
        (range.top() >= 0).then(|| self.across(range.proportion(0.0), SCALE_TICK_THICKNESS))
    }

    /// Returns the coordinate of a proportion of the range along the bar.
    fn position(&self, proportion: f32) -> f32 {
        if self.vertical {
            self.levels.height.mul_add(1.0 - proportion, self.levels.y)
        } else {
            self.levels.width.mul_add(proportion, self.levels.x)
        }
    }

    /// Returns the bar between two coordinates along it.
    fn span(&self, start: f32, end: f32) -> Rectangle {
        if self.vertical {
            Rectangle {
                y: start,
                height: end - start,
                ..self.track
            }
        } else {
            Rectangle {
                x: start,
                width: end - start,
                ..self.track
            }
        }
    }

    /// Returns a mark across the bar at a proportion of the range, moved inside the levels at their end.
    fn across(&self, proportion: f32, thickness: f32) -> Rectangle {
        let start = mark_start(self.levels, self.vertical, proportion, thickness);
        self.span(start, start + thickness)
    }
}

/// Returns the bounds of a scale whose levels are the given ones,
/// with its room past both ends along the long axis.
#[must_use]
pub fn peak_scale_bounds(levels: Rectangle) -> Rectangle {
    if levels.height > levels.width {
        Rectangle {
            y: levels.y - VERTICAL_SCALE_END_ROOM,
            height: VERTICAL_SCALE_END_ROOM.mul_add(2.0, levels.height),
            ..levels
        }
    } else {
        Rectangle {
            x: levels.x - HORIZONTAL_SCALE_END_ROOM,
            width: HORIZONTAL_SCALE_END_ROOM.mul_add(2.0, levels.width),
            ..levels
        }
    }
}

/// Returns the numbers of a scale and where they are drawn, in the order they claim space.
///
/// A number is left out when it would overlap one already placed or does not fit the scale.
/// A horizontal scale puts each number below its tick, and a vertical one centers it between the meters.
/// `text_width` measures a number, and `font_size` is its height.
pub(super) fn scale_numbers(
    bounds: Rectangle,
    range: MeterRange,
    font_size: f32,
    text_width: impl Fn(&str) -> f32,
) -> Vec<ScaleNumber> {
    let levels = scale_levels(bounds);
    let vertical = bounds.height > bounds.width;
    let (origin, length) = if vertical {
        (bounds.y, bounds.height)
    } else {
        (bounds.x, bounds.width)
    };
    let mut placed: Vec<ScaleNumber> = Vec::new();
    for decibels in peak_scale_label_priority(range) {
        let width = text_width(&peak_scale_text(decibels));
        let size = if vertical { font_size } else { width };
        if size > length {
            continue;
        }
        let tick = mark_start(
            levels,
            vertical,
            range.proportion(f32::from(decibels)),
            SCALE_TICK_THICKNESS,
        );
        let start = (tick + SCALE_TICK_THICKNESS.mul_add(0.5, size * -0.5)).clamp(origin, origin + length - size);
        let number = if vertical {
            Rectangle {
                x: (bounds.width - width).mul_add(0.5, bounds.x),
                y: start,
                width,
                height: size,
            }
        } else {
            let top = SCALE_TICK_LENGTH + SCALE_NUMBER_CLEARANCE;
            Rectangle {
                x: start,
                y: bounds.y + top,
                width: size,
                height: (bounds.height - top).max(0.0),
            }
        };
        let overlaps = placed.iter().any(|other| {
            let other = if vertical {
                (other.bounds.y, other.bounds.height)
            } else {
                (other.bounds.x, other.bounds.width)
            };
            start < other.0 + other.1 + SCALE_LABEL_SPACING && other.0 < start + size + SCALE_LABEL_SPACING
        });
        if !overlaps {
            placed.push(ScaleNumber {
                bounds: number,
                decibels,
            });
        }
    }
    placed
}

/// Returns the ticks of a scale, except those that would touch one of its numbers.
///
/// Horizontal ticks hang from the top edge above the numbers.
/// Vertical ticks start at both edges, where the bars stand, and point in toward the numbers.
pub(super) fn scale_ticks(bounds: Rectangle, range: MeterRange, numbers: &[ScaleNumber]) -> Vec<ScaleTick> {
    let levels = scale_levels(bounds);
    let vertical = bounds.height > bounds.width;
    let mut ticks = Vec::new();
    let mut decibels = range.bottom();
    while decibels <= range.top() {
        let start = mark_start(
            levels,
            vertical,
            range.proportion(f32::from(decibels)),
            SCALE_TICK_THICKNESS,
        );
        if vertical {
            ticks.extend(
                [bounds.x, bounds.x + bounds.width - SCALE_TICK_LENGTH].map(|x| ScaleTick {
                    bounds: Rectangle {
                        x,
                        y: start,
                        width: SCALE_TICK_LENGTH,
                        height: SCALE_TICK_THICKNESS,
                    },
                    decibels,
                }),
            );
        } else {
            ticks.push(ScaleTick {
                bounds: Rectangle {
                    x: start,
                    y: bounds.y,
                    width: SCALE_TICK_THICKNESS,
                    height: SCALE_TICK_LENGTH,
                },
                decibels,
            });
        }
        decibels += METER_STEP_DB;
    }
    ticks.retain(|tick| {
        !numbers
            .iter()
            .any(|number| number.bounds.expand(SCALE_NUMBER_CLEARANCE).intersects(&tick.bounds))
    });
    ticks
}

/// Returns the part of a scale that spans the meter range.
fn scale_levels(bounds: Rectangle) -> Rectangle {
    if bounds.height > bounds.width {
        Rectangle {
            y: bounds.y + VERTICAL_SCALE_END_ROOM,
            height: VERTICAL_SCALE_END_ROOM.mul_add(-2.0, bounds.height).max(0.0),
            ..bounds
        }
    } else {
        Rectangle {
            x: bounds.x + HORIZONTAL_SCALE_END_ROOM,
            width: HORIZONTAL_SCALE_END_ROOM.mul_add(-2.0, bounds.width).max(0.0),
            ..bounds
        }
    }
}

/// Returns where a mark at a proportion of the range starts along the levels, with the whole mark inside them.
fn mark_start(levels: Rectangle, vertical: bool, proportion: f32, thickness: f32) -> f32 {
    if vertical {
        levels
            .height
            .mul_add(1.0 - proportion, levels.y)
            .min(levels.y + levels.height - thickness)
    } else {
        levels
            .width
            .mul_add(proportion, levels.x)
            .min(levels.x + levels.width - thickness)
    }
}

#[cfg(test)]
mod tests {
    use iced::{Point, Size};

    use super::*;

    /// Height of the numbers in the tests.
    const FONT_SIZE: f32 = 8.0;

    /// Creates bounds from their position and size.
    fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
        Rectangle::new(Point::new(x, y), Size::new(width, height))
    }

    /// Measures a number as if every character were 5 pixels wide.
    fn text_width(text: &str) -> f32 {
        text.chars().map(|_| 5.0).sum()
    }

    /// Returns every selectable range.
    fn ranges() -> impl Iterator<Item = MeterRange> {
        MeterRange::BOTTOM_CHOICES.into_iter().flat_map(|bottom| {
            MeterRange::TOP_CHOICES
                .into_iter()
                .map(move |top| MeterRange::default().with_bottom(bottom).with_top(top))
        })
    }

    #[test]
    fn a_horizontal_meter_has_its_caption_bar_and_readout_side_by_side() {
        let bounds = rect(10.0, 20.0, 240.0, 14.0);
        let meter = MeterGeometry::new(bounds, true);
        assert!(!meter.vertical);
        assert_eq!(meter.track, rect(26.0, 24.0, 162.0, 6.0));
        assert_eq!(meter.levels, rect(29.0, 24.0, 156.0, 6.0));
        assert_eq!(meter.readout, Some(rect(192.0, 20.0, 58.0, 14.0)));
        let plain = MeterGeometry::new(bounds, false);
        assert_eq!(plain.track, rect(26.0, 24.0, 224.0, 6.0));
        assert_eq!(plain.readout, None);
    }

    #[test]
    fn a_vertical_meter_has_its_caption_above_the_bar_and_its_readout_below() {
        let meter = MeterGeometry::new(rect(4.0, 30.0, 64.0, 300.0), true);
        assert!(meter.vertical);
        assert_eq!(meter.caption, rect(4.0, 30.0, 64.0, 13.0));
        assert_eq!(meter.track, rect(30.0, 47.0, 12.0, 266.0));
        assert_eq!(meter.levels, rect(30.0, 50.0, 12.0, 260.0));
        assert_eq!(meter.readout, Some(rect(4.0, 317.0, 64.0, 13.0)));
        let rail = MeterGeometry::new(rect(4.0, 30.0, 10.0, 300.0), false);
        assert_eq!(rail.track, rect(6.0, 47.0, 6.0, 283.0));
    }

    /// The bar covers the start's rounded end at the bottom of the range, and the other end only above its top.
    #[test]
    fn bars_reach_their_level_and_only_pass_the_top_above_the_range() {
        for range in ranges() {
            let bottom = f32::from(range.bottom());
            let top = f32::from(range.top());
            let vertical = MeterGeometry::new(rect(0.0, 0.0, 64.0, 200.0), true);
            let horizontal = MeterGeometry::new(rect(0.0, 0.0, 240.0, 14.0), true);
            for (meter, length) in [(vertical, 160.0), (horizontal, 156.0)] {
                let filled = |level: f32| {
                    let bar = meter.filled(range, BarStart::Track, level);
                    if meter.vertical { bar.height } else { bar.width }
                };
                assert!((filled(bottom) - TRACK_RADIUS).abs() < 1.0e-3);
                assert!(
                    (filled(f32::midpoint(bottom, top)) - f32::midpoint(0.0, length) - TRACK_RADIUS).abs() < 1.0e-3
                );
                assert!((filled(top) - length - TRACK_RADIUS).abs() < 1.0e-3);
                assert!((filled(top + 0.1) - TRACK_RADIUS.mul_add(2.0, length)).abs() < 1.0e-3);
            }
        }
    }

    /// Marks stay inside the levels, and the line of 0 dBFS hides when the range ends below it.
    #[test]
    fn marks_stay_inside_the_levels() {
        for range in ranges() {
            for bounds in [rect(0.0, 0.0, 64.0, 200.0), rect(0.0, 0.0, 240.0, 14.0)] {
                let meter = MeterGeometry::new(bounds, true);
                assert_eq!(meter.zero_line(range).is_some(), range.top() >= 0);
                let ends = [range.bottom(), range.top()].map(|level| meter.hold_marker(range, f32::from(level)));
                for mark in ends.into_iter().chain(meter.zero_line(range)) {
                    if meter.vertical {
                        assert!(mark.y >= meter.levels.y);
                        assert!(mark.y + mark.height <= meter.levels.y + meter.levels.height);
                    } else {
                        assert!(mark.x >= meter.levels.x);
                        assert!(mark.x + mark.width <= meter.levels.x + meter.levels.width);
                    }
                }
            }
        }
    }

    /// Every scale numbers 0 dBFS and both ends when they fit, without overlaps between numbers or with ticks.
    #[test]
    fn scale_numbers_and_ticks_never_touch() {
        for range in ranges() {
            for levels in [rect(20.0, 40.0, 156.0, 14.0), rect(20.0, 40.0, 24.0, 160.0)] {
                let bounds = peak_scale_bounds(levels);
                let numbers = scale_numbers(bounds, range, FONT_SIZE, text_width);
                assert!(numbers.iter().any(|number| number.decibels == range.bottom()));
                assert_eq!(
                    numbers.iter().any(|number| number.decibels == 0),
                    range.top() >= 0,
                    "{range:?}"
                );
                for (index, number) in numbers.iter().enumerate() {
                    assert!(number.bounds.x >= bounds.x && number.bounds.y >= bounds.y);
                    assert!(number.bounds.x + number.bounds.width <= bounds.x + bounds.width);
                    assert!(number.bounds.y + number.bounds.height <= bounds.y + bounds.height);
                    for other in &numbers[index + 1..] {
                        assert!(!number.bounds.intersects(&other.bounds));
                    }
                }
                let ticks = scale_ticks(bounds, range, &numbers);
                assert_ne!(ticks, []);
                for tick in ticks {
                    assert!(numbers.iter().all(|number| !number.bounds.intersects(&tick.bounds)));
                }
            }
        }
    }

    /// The ticks of a scale continue the marks that its meters draw at the same level.
    #[test]
    fn ticks_line_up_with_the_marks_of_the_meters() {
        let range = MeterRange::default();
        for bounds in [rect(0.0, 0.0, 64.0, 200.0), rect(0.0, 0.0, 240.0, 14.0)] {
            let meter = MeterGeometry::new(bounds, true);
            let levels = if meter.vertical {
                rect(64.0, meter.levels.y, 24.0, meter.levels.height)
            } else {
                rect(meter.levels.x, 20.0, meter.levels.width, 14.0)
            };
            let line = meter.zero_line(range).expect("the range holds 0 dBFS");
            let ticks = scale_ticks(peak_scale_bounds(levels), range, &[]);
            let zero = ticks.iter().find(|tick| tick.decibels == 0).expect("0 dBFS tick");
            if meter.vertical {
                assert!((zero.bounds.y - line.y).abs() < 1.0e-3);
            } else {
                assert!((zero.bounds.x - line.x).abs() < 1.0e-3);
            }
        }
    }

    #[test]
    fn a_short_scale_keeps_the_numbers_a_reader_looks_for_first() {
        let decibels = |length: f32| -> Vec<i16> {
            let bounds = peak_scale_bounds(rect(0.0, 0.0, length, 14.0));
            scale_numbers(bounds, MeterRange::default(), FONT_SIZE, text_width)
                .into_iter()
                .map(|number| number.decibels)
                .collect()
        };
        assert_eq!(decibels(540.0).len(), 10);
        assert_eq!(decibels(300.0)[..3], [0, -48, 6]);
        // Too close to 0 at this length, +6 gives way to the next number in priority.
        assert_eq!(decibels(100.0)[..3], [0, -48, -24]);
        let tiny = rect(0.0, 0.0, 3.0, 4.0);
        assert_eq!(scale_numbers(tiny, MeterRange::default(), FONT_SIZE, text_width), []);
    }
}
