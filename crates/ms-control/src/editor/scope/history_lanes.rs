//! The Mid/Side history: the peak level of Mid above that of Side, with the newest reading at the right edge.
//!
//! The shapes of a lane are computed apart from drawing them, so tests can check them without a renderer.

use iced::advanced::graphics::geometry;
use iced::widget::canvas::{Frame, Path, Stroke};
use iced::{Color, Point, Rectangle};
use iced_baseview as iced;
use ms_control_dsp::scope::{
    HistoryBin, HistoryRange, HistoryReadings, ScopeColors, ScopeHistory, frequency_color, level_color, phase_color,
};
use plugin_shared_framework::MeterRange;
use plugin_shared_ui::drawing::{fill, mix};
use plugin_shared_ui::particles::ParticleStyle;
use plugin_shared_ui::theme::PLOT;

use super::geometry::{HistoryLanes, history_lanes, level_y};

/// Stroke width of the traces.
pub const TRACE_THICKNESS: f32 = 1.5;
/// Opacity of the level range behind the traces.
const ENVELOPE_ALPHA: f32 = 0.28;
/// Share of the color of the trace in a filled lane, over the background of the picture.
pub const FILL_SHARE: f32 = 0.7;

/// How the lanes of a history and the line of the position histogram look.
#[derive(Clone, Copy, Debug)]
pub struct ReadingLook {
    /// Seconds between the edges of a lane of the history.
    pub span_seconds: f64,
    /// Levels at the bottom and the top.
    pub range: MeterRange,
    /// What the colors show.
    pub colors: ScopeColors,
    /// Color of levels above full scale in linear light.
    pub alert_color: [f32; 3],
    /// Whether the area below the levels is filled densely.
    pub is_solid: bool,
}

/// One lane at its place and time.
struct Lane<'a> {
    /// Place of the lane.
    area: Rectangle,
    /// Time at the right edge in seconds.
    now_seconds: f64,
    /// Look of the lane.
    look: &'a ReadingLook,
    /// Selects the level that the lane shows.
    level: fn(&HistoryReadings<Option<HistoryRange>>) -> Option<HistoryRange>,
}

/// Everything that a lane draws, from back to front.
#[derive(Clone, Debug, Default, PartialEq)]
struct LaneShapes {
    /// Fills below the peaks, or ranges of the levels.
    fills: Vec<LaneFill>,
    /// Pieces of the trace.
    segments: Vec<LaneSegment>,
}

/// Area of one color.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LaneFill {
    /// Place of the area.
    bounds: Rectangle,
    /// Color of the area.
    color: Color,
}

/// Piece of a trace in one color.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LaneSegment {
    /// Older end.
    from: Point,
    /// Newer end.
    to: Point,
    /// Color of the piece.
    color: Color,
}

impl Lane<'_> {
    /// Returns the shapes of the lane. A time without a reading leaves a gap.
    fn shapes(&self, bins: &[HistoryBin]) -> LaneShapes {
        let bottom = self.area.y + self.area.height;
        let mut shapes = LaneShapes::default();
        let mut previous = None;
        for bin in bins {
            let Some(level) = (self.level)(&bin.readings) else {
                previous = None;
                continue;
            };
            let color = self.color(bin, level);
            let left = self.time_x(bin.start_seconds);
            let right = self.time_x(bin.end_seconds.min(self.now_seconds));
            let top = level_y(self.area, self.look.range, level.maximum);
            let bounds = Rectangle {
                x: left,
                y: top,
                width: (right - left).max(1.0),
                height: 0.0,
            };
            if self.look.is_solid {
                // Opaque and one unit wider, so the edges between two stretches show no seam.
                shapes.fills.push(LaneFill {
                    bounds: Rectangle {
                        width: bounds.width + 1.0,
                        height: bottom - top,
                        ..bounds
                    },
                    color: mix(ParticleStyle::DEFAULT.background, color, FILL_SHARE),
                });
            } else if level.maximum > level.minimum {
                shapes.fills.push(LaneFill {
                    bounds: Rectangle {
                        height: level_y(self.area, self.look.range, level.minimum) - top,
                        ..bounds
                    },
                    color: color.scale_alpha(ENVELOPE_ALPHA),
                });
            }
            let to = Point::new(left.midpoint(right), top);
            if let Some(from) = previous.filter(|_| !bin.after_gap) {
                shapes.segments.push(LaneSegment { from, to, color });
            }
            previous = Some(to);
        }
        shapes
    }

    /// Returns the horizontal place of a time.
    fn time_x(&self, seconds: f64) -> f32 {
        let age = ((self.now_seconds - seconds) / self.look.span_seconds) as f32;
        age.mul_add(-self.area.width, self.area.x + self.area.width)
    }

    /// Returns the color of a stretch: by the level of the lane, or by the spectral center or the correlation then.
    /// A stretch whose color is unknown is gray.
    fn color(&self, bin: &HistoryBin, level: HistoryRange) -> Color {
        let linear = match self.look.colors {
            ScopeColors::Level => {
                let amplitude = 10.0_f32.powf(level.maximum * 0.05);
                Some(level_color(amplitude, self.look.alert_color))
            }
            ScopeColors::Frequency => bin
                .readings
                .center_frequency
                .map(|frequency| frequency_color(frequency.last)),
            ScopeColors::Phase => bin
                .readings
                .correlation
                .map(|correlation| phase_color(correlation.last)),
        };
        linear.map_or(PLOT.text_secondary, |[red, green, blue]| {
            Color::from_linear_rgba(red, green, blue, 1.0)
        })
    }
}

/// Draws both lanes of a history in the area of its pane.
pub fn draw_history<Renderer: geometry::Renderer>(
    renderer: &mut Renderer,
    history: &ScopeHistory,
    area: Rectangle,
    look: &ReadingLook,
) {
    let HistoryLanes { mid, side } = history_lanes(area);
    let bins = history.bins(look.span_seconds, mid.width.round() as usize);
    let lane = |area, level| Lane {
        area,
        now_seconds: history.now_seconds(),
        look,
        level,
    };
    let lanes = [
        lane(mid, |readings| readings.mid_peak),
        lane(side, |readings| readings.side_peak),
    ];
    for lane in lanes {
        let shapes = lane.shapes(&bins);
        renderer.with_layer(lane.area, |renderer| {
            for LaneFill { bounds, color } in shapes.fills {
                fill(renderer, bounds, color);
            }
            let mut frame = Frame::with_bounds(renderer, lane.area);
            for LaneSegment { from, to, color } in shapes.segments {
                let style = Stroke::default().with_color(color).with_width(TRACE_THICKNESS);
                frame.stroke(&Path::line(from, to), style);
            }
            renderer.draw_geometry(frame.into_geometry());
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::layout::rectangle;
    use super::*;

    /// Lane of the tests, in which a second is 10 wide and a decibel is 2 high.
    const AREA: Rectangle = Rectangle {
        x: 100.0,
        y: 50.0,
        width: 100.0,
        height: 108.0,
    };

    /// Returns the look of the tests, which shows ten seconds from -48 to 6 dB.
    fn look(colors: ScopeColors, is_solid: bool) -> ReadingLook {
        ReadingLook {
            span_seconds: 10.0,
            range: MeterRange::default(),
            colors,
            alert_color: [1.0, 0.0, 0.0],
            is_solid,
        }
    }

    /// Returns the shapes of the Mid lane at the time of 20 seconds.
    fn shapes(look: &ReadingLook, bins: &[HistoryBin]) -> LaneShapes {
        let lane = Lane {
            area: AREA,
            now_seconds: 20.0,
            look,
            level: |readings| readings.mid_peak,
        };
        lane.shapes(bins)
    }

    /// Returns a second of Mid levels.
    fn bin(start_seconds: f64, minimum: f32, maximum: f32) -> HistoryBin {
        HistoryBin {
            start_seconds,
            end_seconds: start_seconds + 1.0,
            after_gap: false,
            readings: HistoryReadings {
                mid_peak: Some(HistoryRange {
                    minimum,
                    maximum,
                    last: maximum,
                }),
                ..HistoryReadings::default()
            },
        }
    }

    /// The trace joins the peaks over the range of the levels, and the newest reading ends at the right edge.
    #[test]
    fn the_trace_joins_the_peaks() {
        let shapes = shapes(
            &look(ScopeColors::Level, false),
            &[bin(18.0, -24.0, -12.0), bin(19.0, -6.0, -6.0)],
        );
        // 0 dB is 12 below the top edge, and the second reading has no range to show.
        assert_eq!(shapes.fills.len(), 1);
        assert_eq!(shapes.fills[0].bounds, rectangle(180.0, 86.0, 10.0, 24.0));
        assert_eq!(shapes.fills[0].color.a.to_bits(), ENVELOPE_ALPHA.to_bits());
        assert_eq!(shapes.segments.len(), 1);
        assert_eq!(shapes.segments[0].from, Point::new(185.0, 86.0));
        assert_eq!(shapes.segments[0].to, Point::new(195.0, 74.0));
    }

    /// Filled lanes reach the bottom without seams, and hide the background.
    #[test]
    fn solid_lanes_reach_the_bottom() {
        let shapes = shapes(&look(ScopeColors::Level, true), &[bin(19.0, -6.0, -6.0)]);
        assert_eq!(shapes.fills[0].bounds, rectangle(190.0, 74.0, 11.0, 84.0));
        assert_eq!(shapes.fills[0].color.a.to_bits(), 1.0_f32.to_bits());
    }

    /// Neither a missing reading nor a gap in time is bridged by the trace.
    #[test]
    fn gaps_stay_empty() {
        let silent = HistoryBin {
            readings: HistoryReadings::default(),
            ..bin(16.0, 0.0, 0.0)
        };
        let resumed = HistoryBin {
            after_gap: true,
            ..bin(18.0, -6.0, -6.0)
        };
        let bins = [bin(15.0, -6.0, -6.0), silent, bin(17.0, -6.0, -6.0), resumed];
        assert_eq!(shapes(&look(ScopeColors::Level, false), &bins), LaneShapes::default());
    }

    /// Colors follow the readings at that time, and a stretch without them is gray.
    #[test]
    fn colors_follow_the_readings() {
        let color = |colors, bin| shapes(&look(colors, true), &[bin]).fills[0].color;
        let solid = |[red, green, blue]: [f32; 3]| {
            let color = Color::from_linear_rgba(red, green, blue, 1.0);
            mix(ParticleStyle::DEFAULT.background, color, FILL_SHARE)
        };
        let mut known = bin(19.0, -20.0, -20.0);
        let reading = |last| {
            Some(HistoryRange {
                minimum: last,
                maximum: last,
                last,
            })
        };
        known.readings.center_frequency = reading(440.0);
        known.readings.correlation = reading(-0.5);
        assert_eq!(
            color(ScopeColors::Level, known),
            solid(level_color(0.1, [1.0, 0.0, 0.0]))
        );
        assert_eq!(color(ScopeColors::Frequency, known), solid(frequency_color(440.0)));
        assert_eq!(color(ScopeColors::Phase, known), solid(phase_color(-0.5)));
        let gray = mix(ParticleStyle::DEFAULT.background, PLOT.text_secondary, FILL_SHARE);
        let unknown = bin(19.0, -20.0, -20.0);
        assert_eq!(color(ScopeColors::Frequency, unknown), gray);
        assert_eq!(color(ScopeColors::Phase, unknown), gray);
    }
}
