//! Places of the panes in the plot, and of the guides and labels of each display, without any widget.

use std::f32::consts::FRAC_1_SQRT_2;

use iced::{Point, Rectangle, Size, Vector};
use iced_baseview as iced;
use ms_control_dsp::scope::{ScopeDisplay, ScopePane, ScopeViewport, fit_scope_display};
use plugin_shared_framework::MeterRange;
use plugin_shared_ui::drawing::readout_bounds;

use super::super::layout::rectangle;
use super::card_layout::quadrant_share;
use crate::editor_preferences::{ScopeLayout, ScopePreferences};

/// Size of the box that a label is centered in.
const LABEL_SIZE: Size = Size::new(36.0, 14.0);
/// Distance of a label from the edge of its area.
const LABEL_INSET: f32 = 4.0;
/// Smallest number of labels that a small pane shows.
const LEAST_LABELS: usize = 3;
/// Distance from a guide line to the center of the label beside it.
const LABEL_BESIDE: f32 = 14.0;
/// Distance from a level guide to the center of the label below it.
const LABEL_BELOW: f32 = 8.0;
/// Distance from a point of a half disc to the center of the label outside it, along each axis.
const LABEL_OUTSIDE: f32 = 10.0;
/// Distance between the level guides in decibels.
const LEVEL_GUIDE_DECIBELS: i16 = 12;
/// Smallest distance between two labelled level guides.
const MINIMUM_LEVEL_DISTANCE: f32 = 24.0;
/// Width of the frame rate, which fits "240 FPS".
const FRAME_RATE_WIDTH: f32 = 52.0;
/// Gap between the two lanes of the history.
const LANE_GAP: f32 = 2.0;
/// Readout that explains why the plot shows Side while both channels play the same.
pub const SIDE_SOLO_TEXT: &str = "Side solo";

/// One pane at its place in the window.
#[derive(Clone, Copy, Debug)]
pub struct PaneGeometry {
    /// What the pane shows.
    pub display: ScopeDisplay,
    /// The whole pane.
    pub area: Rectangle,
    /// Origin of a sample or polar display.
    pub origin: Point,
    /// Distance from the origin to the edge of the display.
    pub radius: f32,
}

/// Text inside a plot, centered in its box.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeLabel {
    /// Text of the label.
    pub text: String,
    /// Box of the label.
    pub bounds: Rectangle,
}

/// The two lanes of a history.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HistoryLanes {
    /// Upper lane.
    pub mid: Rectangle,
    /// Lower lane.
    pub side: Rectangle,
}

impl PaneGeometry {
    /// Places a pane in a plot.
    #[must_use]
    pub fn new(pane: &ScopePane, plot: Rectangle) -> Self {
        let ScopeViewport {
            x, y, width, height, ..
        } = pane.viewport;
        let fit = fit_scope_display(&pane.viewport, pane.display);
        Self {
            display: pane.display,
            area: rectangle(
                x.mul_add(plot.width, plot.x),
                y.mul_add(plot.height, plot.y),
                width * plot.width,
                height * plot.height,
            ),
            origin: Point::new(
                fit.origin_x.mul_add(plot.width, plot.x),
                fit.origin_y.mul_add(plot.height, plot.y),
            ),
            radius: fit.radius as f32 * plot.height,
        }
    }

    /// Returns the square of the Lissajous display.
    #[must_use]
    pub fn square(&self) -> Rectangle {
        let side = self.radius * 2.0;
        rectangle(self.origin.x - self.radius, self.origin.y - self.radius, side, side)
    }

    /// Returns the ends of the lines of the left channel, Mid, and the right channel on the half disc.
    #[must_use]
    pub fn channel_ends(&self) -> [Point; 3] {
        let diagonal = self.radius * FRAC_1_SQRT_2;
        [
            self.origin + Vector::new(-diagonal, -diagonal),
            self.origin + Vector::new(0.0, -self.radius),
            self.origin + Vector::new(diagonal, -diagonal),
        ]
    }

    /// Returns the labels of the pane, which all lie inside it:
    /// the names of the channels, of Mid and Side, and of the ends of the axes,
    /// and the levels of the guides that have room for them.
    /// A label that touches another one or a shown readout is left out.
    #[must_use]
    pub fn labels(&self, range: MeterRange, history_seconds: f64, covered: &[Rectangle]) -> Vec<ScopeLabel> {
        let mut labels = match self.display {
            ScopeDisplay::Lissajous => self.lissajous_labels(),
            ScopeDisplay::PolarSample => self.channel_labels(),
            ScopeDisplay::PolarLevel => {
                let mut labels = self.channel_labels();
                labels.extend(self.ring_labels(range));
                labels
            }
            ScopeDisplay::MidSideHistory => {
                let HistoryLanes { mid, side } = history_lanes(self.area);
                vec![
                    ScopeLabel::new("Mid", bottom_left(mid), mid),
                    ScopeLabel::new("Side", bottom_left(side), side),
                    ScopeLabel::new(format!("{history_seconds:.0} s"), bottom_right(side), side),
                ]
            }
            ScopeDisplay::PositionHistogram => self.position_labels(range),
        };
        leave_out_touching(&mut labels);
        labels.retain(|label| covered.iter().all(|area| label.bounds.intersection(area).is_none()));
        labels
    }

    /// Labels the lines of the Lissajous display beside them.
    fn lissajous_labels(&self) -> Vec<ScopeLabel> {
        let square = self.square();
        let (top, right) = (square.y, square.x + square.width);
        let beside_corner = LABEL_BESIDE * 2.0;
        [
            ("L", Point::new(square.x + beside_corner, top)),
            ("R", Point::new(right - beside_corner, top)),
            ("M", Point::new(self.origin.x + LABEL_BESIDE, top)),
            ("S", Point::new(right, self.origin.y - LABEL_BESIDE)),
        ]
        .into_iter()
        .map(|(text, center)| ScopeLabel::new(text, center, square))
        .collect()
    }

    /// Labels the lines of a half disc outside their ends.
    fn channel_labels(&self) -> Vec<ScopeLabel> {
        let diagonal = self.radius.mul_add(FRAC_1_SQRT_2, LABEL_OUTSIDE);
        let side = self.radius - LABEL_OUTSIDE;
        [
            ("L", Vector::new(-diagonal, -diagonal)),
            ("M", Vector::new(0.0, -self.radius - LABEL_OUTSIDE)),
            ("R", Vector::new(diagonal, -diagonal)),
            ("S", Vector::new(-side, LABEL_OUTSIDE)),
            ("S", Vector::new(side, LABEL_OUTSIDE)),
        ]
        .into_iter()
        .map(|(text, offset)| ScopeLabel::new(text, self.origin + offset, self.area))
        .collect()
    }

    /// Labels the level rings beside Mid. The innermost rings leave no room above the origin.
    fn ring_labels(&self, range: MeterRange) -> impl Iterator<Item = ScopeLabel> {
        labelled_levels(range, self.radius).filter_map(move |decibels| {
            let ring = self.radius * range.proportion(f32::from(decibels));
            (ring >= LABEL_SIZE.height).then(|| {
                let center = self.origin + Vector::new(LABEL_BESIDE, LABEL_BELOW - ring);
                ScopeLabel::new(decibels.to_string(), center, self.area)
            })
        })
    }

    /// Labels the positions in the bottom row and the levels above it.
    fn position_labels(&self, range: MeterRange) -> Vec<ScopeLabel> {
        let area = self.area;
        let bottom = area.y + area.height;
        let names_top = bottom - LABEL_SIZE.height - LABEL_INSET;
        let has_room = |y: f32| LABEL_SIZE.height.mul_add(0.5, y + LABEL_BELOW) <= names_top;
        labelled_levels(range, area.height)
            .filter_map(|decibels| {
                let y = level_y(area, range, f32::from(decibels));
                has_room(y).then(|| ScopeLabel::new(decibels.to_string(), Point::new(area.x, y + LABEL_BELOW), area))
            })
            .chain([
                ScopeLabel::new("L", bottom_left(area), area),
                ScopeLabel::new("C", Point::new(area.center_x(), bottom), area),
                ScopeLabel::new("R", bottom_right(area), area),
            ])
            .collect()
    }
}

impl ScopeLabel {
    /// Centers a label on a point, and moves it inside an area that it would leave.
    fn new(text: impl Into<String>, center: Point, area: Rectangle) -> Self {
        let inside = |center: f32, size: f32, start: f32, length: f32| {
            let lowest = start + LABEL_INSET;
            size.mul_add(-0.5, center)
                .min(start + length - LABEL_INSET - size)
                .max(lowest)
        };
        Self {
            text: text.into(),
            bounds: Rectangle::new(
                Point::new(
                    inside(center.x, LABEL_SIZE.width, area.x, area.width),
                    inside(center.y, LABEL_SIZE.height, area.y, area.height),
                ),
                LABEL_SIZE,
            ),
        }
    }
}

/// Returns the shown displays with their place in a plot of a size:
/// one over the whole plot, or the quadrants of the grid in their order.
#[must_use]
pub fn panes(preferences: &ScopePreferences, plot: Size) -> Vec<ScopePane> {
    let plot_aspect = if plot.width > 0.0 && plot.height > 0.0 {
        plot.width / plot.height
    } else {
        1.0
    };
    let whole = ScopeViewport {
        plot_aspect,
        plot_height: plot.height,
        ..ScopeViewport::default()
    };
    match preferences.layout {
        ScopeLayout::Single => vec![ScopePane {
            display: preferences.display,
            viewport: whole,
        }],
        ScopeLayout::Grid => preferences
            .grid_displays
            .into_iter()
            .enumerate()
            .map(|(quadrant, display)| {
                let Rectangle { x, y, width, height } = quadrant_share(plot, quadrant);
                ScopePane {
                    display,
                    viewport: ScopeViewport {
                        x,
                        y,
                        width,
                        height,
                        plot_aspect,
                        plot_height: plot.height,
                    },
                }
            })
            .collect(),
    }
}

/// Returns the levels of the guides in decibels, the multiples of 12 inside a range.
pub fn guide_levels(range: MeterRange) -> impl Iterator<Item = i16> {
    (range.bottom() + 1..range.top()).filter(|decibels| decibels % LEVEL_GUIDE_DECIBELS == 0)
}

/// Returns the vertical place of a level in an area whose edges are the ends of a range.
#[must_use]
pub fn level_y(area: Rectangle, range: MeterRange, decibels: f32) -> f32 {
    range.proportion(decibels).mul_add(-area.height, area.y + area.height)
}

/// Splits a pane into the lanes of the history.
#[must_use]
pub fn history_lanes(area: Rectangle) -> HistoryLanes {
    let height = (area.height - LANE_GAP) * 0.5;
    HistoryLanes {
        mid: Rectangle { height, ..area },
        side: Rectangle {
            y: area.y + height + LANE_GAP,
            height,
            ..area
        },
    }
}

/// Returns the place of the frame rate in the top right corner of a plot, below the row of the labels there.
#[must_use]
pub fn frame_rate_area(plot: Rectangle) -> Rectangle {
    rectangle(
        plot.x + plot.width - LABEL_INSET - FRAME_RATE_WIDTH,
        plot.y + LABEL_INSET + LABEL_SIZE.height,
        FRAME_RATE_WIDTH,
        LABEL_SIZE.height,
    )
}

/// Returns the place of the readout of a soloed Side at the left edge of a plot, across from the frame rate.
#[must_use]
pub fn side_solo_area(plot: Rectangle) -> Rectangle {
    let row = rectangle(
        plot.x + LABEL_INSET,
        plot.y + LABEL_INSET + LABEL_SIZE.height,
        2.0f32.mul_add(-LABEL_INSET, plot.width).max(0.0),
        LABEL_SIZE.height,
    );
    Rectangle {
        x: row.x,
        ..readout_bounds(SIDE_SOLO_TEXT, row)
    }
}

/// Returns the levels of the guides that have room for a label when a range covers a length.
fn labelled_levels(range: MeterRange, length: f32) -> impl Iterator<Item = i16> {
    let decibel_length = length / f32::from(range.top() - range.bottom());
    let step = (MINIMUM_LEVEL_DISTANCE / (f32::from(LEVEL_GUIDE_DECIBELS) * decibel_length))
        .ceil()
        .max(1.0);
    guide_levels(range).filter(move |decibels| f32::from(decibels / LEVEL_GUIDE_DECIBELS) % step == 0.0)
}

/// Leaves out the labels that touch an earlier one, which happens in a small pane.
/// A pane with room for only one or two has none, because they would explain nothing without the others.
fn leave_out_touching(labels: &mut Vec<ScopeLabel>) {
    let mut kept: Vec<Rectangle> = Vec::with_capacity(labels.len());
    labels.retain(|label| {
        let has_room = kept.iter().all(|other| other.intersection(&label.bounds).is_none());
        if has_room {
            kept.push(label.bounds);
        }
        has_room
    });
    if labels.len() < LEAST_LABELS {
        labels.clear();
    }
}

/// Returns the bottom left corner of an area.
const fn bottom_left(area: Rectangle) -> Point {
    Point::new(area.x, area.y + area.height)
}

/// Returns the bottom right corner of an area.
const fn bottom_right(area: Rectangle) -> Point {
    Point::new(area.x + area.width, area.y + area.height)
}

#[cfg(test)]
mod tests {
    use super::super::super::layout::CHOSEN_SCOPE_MIN_SIZE;
    use super::super::card_layout::{ScopeCardLayout, quadrant_area};
    use super::*;
    use crate::editor_preferences::SCOPE_QUADRANT_COUNT;

    /// Meter range of a new instance.
    fn range() -> MeterRange {
        MeterRange::default()
    }

    /// Preferences that show one display.
    fn single(display: ScopeDisplay) -> ScopePreferences {
        ScopePreferences {
            display,
            ..ScopePreferences::default()
        }
    }

    /// Returns a pane that fills a plot.
    fn pane(display: ScopeDisplay, plot: Rectangle) -> PaneGeometry {
        let panes = panes(&single(display), plot.size());
        PaneGeometry::new(panes.first().expect("one pane"), plot)
    }

    /// Checks that every label of a display stays inside its pane without touching another one,
    /// alone and in the grid, whose quadrants show at least a number of them.
    fn check_labels(display: ScopeDisplay, plot: Rectangle, least_in_grid: usize) {
        for (layout, least) in [(ScopeLayout::Single, 3), (ScopeLayout::Grid, least_in_grid)] {
            let preferences = ScopePreferences {
                layout,
                grid_displays: [display; SCOPE_QUADRANT_COUNT],
                ..single(display)
            };
            for range in [range(), range().with_bottom(-24).with_top(0)] {
                for pane in panes(&preferences, plot.size()) {
                    let geometry = PaneGeometry::new(&pane, plot);
                    let labels = geometry.labels(range, 10.0, &[]);
                    assert!(labels.len() >= least, "{display:?} {layout:?}");
                    for (index, label) in labels.iter().enumerate() {
                        for other in labels.iter().skip(index + 1) {
                            assert!(
                                label.bounds.intersection(&other.bounds).is_none(),
                                "{label:?} {other:?}"
                            );
                        }
                    }
                    for label in labels {
                        assert!(
                            label.bounds.is_within(&geometry.area),
                            "{display:?} {layout:?} {label:?}"
                        );
                    }
                }
            }
        }
    }

    /// Every label of every display stays inside its pane, even in the quadrants of the smallest cards.
    #[test]
    fn labels_stay_inside_their_panes() {
        for (width, height) in [(358.0, 414.0), (720.0, 334.0), (720.0, 240.0), (2020.0, 240.0)] {
            let plot = ScopeCardLayout::new(rectangle(0.0, 0.0, width, height)).plot;
            for display in ScopeDisplay::ALL {
                check_labels(display, plot, 3);
            }
        }
        // A quadrant of the smallest scope at a chosen side has no room for the labels of some displays.
        let smallest = ScopeCardLayout::new(Rectangle::with_size(CHOSEN_SCOPE_MIN_SIZE)).plot;
        for display in ScopeDisplay::ALL {
            check_labels(display, smallest, 0);
        }
    }

    /// The labels of the levels never overlap, and leave out guides where there is no room.
    #[test]
    fn level_labels_leave_out_guides_without_room() {
        let wide = MeterRange::default().with_bottom(-60).with_top(0);
        assert_eq!(guide_levels(wide).collect::<Vec<_>>(), [-48, -36, -24, -12]);
        // Two pixels per decibel leave 24 pixels between two guides, and one pixel only 12.
        assert_eq!(labelled_levels(wide, 120.0).collect::<Vec<_>>(), [-48, -36, -24, -12]);
        assert_eq!(labelled_levels(wide, 60.0).collect::<Vec<_>>(), [-48, -24]);
        let plot = rectangle(0.0, 0.0, 300.0, 300.0);
        let labels = pane(ScopeDisplay::PositionHistogram, plot).labels(wide, 10.0, &[]);
        let texts: Vec<&str> = labels.iter().map(|label| label.text.as_str()).collect();
        assert_eq!(texts, ["-48", "-36", "-24", "-12", "L", "C", "R"]);
    }

    /// The names of the channels stand beside the ends of their lines.
    #[test]
    fn labels_name_the_axes() {
        let plot = rectangle(10.0, 20.0, 400.0, 400.0);
        let lissajous = pane(ScopeDisplay::Lissajous, plot);
        assert_eq!(lissajous.square(), plot);
        let labels = lissajous.labels(range(), 10.0, &[]);
        let bounds = |text: &str| labels.iter().find(|label| label.text == text).expect("label").bounds;
        // Each box is moved by the inset of four from the edge that it would cross.
        assert_eq!(bounds("L"), rectangle(20.0, 24.0, 36.0, 14.0));
        assert_eq!(bounds("R"), rectangle(364.0, 24.0, 36.0, 14.0));
        assert_eq!(bounds("M"), rectangle(206.0, 24.0, 36.0, 14.0));
        assert_eq!(bounds("S"), rectangle(370.0, 199.0, 36.0, 14.0));
        // The half disc of a square plot is as wide as the plot, and half as high in its middle.
        let polar = pane(ScopeDisplay::PolarSample, plot);
        assert_eq!((polar.origin, polar.radius), (Point::new(210.0, 320.0), 200.0));
        let [left, mid, right] = polar.channel_ends();
        assert_eq!(mid, Point::new(210.0, 120.0));
        // A diagonal of 200 reaches 141.421 along each axis.
        assert!(left.distance(Point::new(68.579, 178.579)) < 1.0e-3);
        assert!(right.distance(Point::new(351.421, 178.579)) < 1.0e-3);
    }

    /// The history shows Mid above Side, and names its span.
    #[test]
    fn the_history_has_two_equal_lanes() {
        let lanes = history_lanes(rectangle(5.0, 10.0, 100.0, 202.0));
        assert_eq!(lanes.mid, rectangle(5.0, 10.0, 100.0, 100.0));
        assert_eq!(lanes.side, rectangle(5.0, 112.0, 100.0, 100.0));
        let plot = rectangle(0.0, 0.0, 300.0, 300.0);
        let labels = pane(ScopeDisplay::MidSideHistory, plot).labels(range(), 30.0, &[]);
        let texts: Vec<&str> = labels.iter().map(|label| label.text.as_str()).collect();
        assert_eq!(texts, ["Mid", "Side", "30 s"]);
    }

    /// A label in the place of a readout gives way to it, and the others stay.
    #[test]
    fn labels_leave_the_readouts_free() {
        let plot = rectangle(0.0, 0.0, 300.0, 300.0);
        let pane = pane(ScopeDisplay::Lissajous, plot);
        let labels = pane.labels(range(), 10.0, &[]);
        assert_eq!(
            pane.labels(range(), 10.0, &[frame_rate_area(plot), side_solo_area(plot)]),
            labels
        );
        let right = labels.iter().find(|label| label.text == "R").expect("right channel");
        let free = pane.labels(range(), 10.0, &[right.bounds]);
        assert_eq!(free.len(), labels.len() - 1);
        assert!(!free.contains(right));
    }

    /// The panes of the grid cover the plot in the order of the quadrants, in one row or in two.
    #[test]
    fn panes_cover_the_plot() {
        for plot in [rectangle(10.0, 20.0, 300.0, 200.0), rectangle(10.0, 20.0, 800.0, 200.0)] {
            panes_cover(plot);
        }
    }

    /// Checks the panes of the grid in a plot.
    fn panes_cover(plot: Rectangle) {
        let preferences = ScopePreferences {
            layout: ScopeLayout::Grid,
            ..ScopePreferences::default()
        };
        let panes = panes(&preferences, plot.size());
        assert_eq!(panes.len(), SCOPE_QUADRANT_COUNT);
        for (quadrant, pane) in panes.iter().enumerate() {
            assert_eq!(pane.viewport.plot_aspect, plot.width / plot.height);
            assert_eq!(pane.display, preferences.grid_displays[quadrant]);
            let area = PaneGeometry::new(pane, plot).area;
            assert_eq!(area, quadrant_area(plot, quadrant));
        }
    }
}
