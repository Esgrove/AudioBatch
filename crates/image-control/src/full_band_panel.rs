//! Full-band inspector at the right of the editor: open, a panel of the full-band Mid, Side, and Width sliders,
//! Mid and Side peak meters of the final output, the full-band correlation, and its history lane,
//! and collapsed, a narrow rail with the chevron and live Mid and Side peak meters around a vertical scale.
//!
//! The geometry is computed by pure layouts, so tests check alignment without drawing.

use std::sync::Arc;

use iced_baseview::{Rectangle, Size};
use image_control_dsp::SharedState;
use plugin_shared_framework::MeterRange;
use plugin_shared_ui::meters::{MeterGeometry, MidSidePeaks, PeakFeed, peak_scale_bounds};

use super::layout as editor_layout;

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
/// Height of the horizontal peak meters with their scale.
const HORIZONTAL_METERS_HEIGHT: f32 = METER_ROW_HEIGHT.mul_add(2.0, METER_GAP) + SCALE_HEIGHT;
/// Smallest height of the peak meters that turns them into vertical bars around the scale.
const VERTICAL_METERS_MIN_HEIGHT: f32 = 140.0;
/// Width of a vertical peak meter of the open panel, which fits its readout.
/// The two stand side by side, so the scale between their bars is as wide as one of them without its bar.
const VERTICAL_METER_WIDTH: f32 = 64.0;
/// Gap between the title, the sliders, and the meters.
const SECTION_GAP: f32 = 10.0;
/// Gap between the meters, the correlation meter, and the history.
const ROW_GAP: f32 = 6.0;
/// Height of the row above the history lane that holds its handle.
const HISTORY_HANDLE_HEIGHT: f32 = 12.0;
/// Width of the handle above the history lane.
const HISTORY_HANDLE_WIDTH: f32 = 48.0;
/// Height of the labelled row at the bottom of the panel that restores a hidden history lane.
const HISTORY_RESTORE_HEIGHT: f32 = 18.0;
/// Largest height of the history lane while the peak meters are vertical.
const HISTORY_MAX_HEIGHT: f32 = 140.0;
/// Width of a rail meter column, which fits its caption above the bar.
const RAIL_METER_WIDTH: f32 = 10.0;
/// Width of the rail's scale column between the meters,
/// which fits a number such as -48 clear of the ticks on both sides.
const RAIL_SCALE_WIDTH: f32 = 24.0;
/// Gap above the rail's meters, below the chevron.
const RAIL_METER_TOP_GAP: f32 = 4.0;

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
    /// Mid peak meter, a row or the left one of two vertical bars.
    pub mid_meter: Rectangle,
    /// Side peak meter, a row or the right one of two vertical bars.
    pub side_meter: Rectangle,
    /// Scale of the meters, under two rows or between two vertical bars.
    pub scale: Rectangle,
    /// Full-band correlation meter, when the remaining height fits it.
    pub correlation: Option<Rectangle>,
    /// Handle above a shown history lane, or the row that restores a hidden one, when the lane would fit.
    pub history_handle: Option<Rectangle>,
    /// Full-band history lane, when it is shown and the height after the correlation meter fits it.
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
    /// Vertical scale between the meters, reaching from one bar to the other.
    pub scale: Rectangle,
}

/// Peak meters with their scale, inside a panel or a rail.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Meters {
    /// Mid peak meter.
    mid: Rectangle,
    /// Side peak meter.
    side: Rectangle,
    /// Scale whose levels line up with both.
    scale: Rectangle,
}

/// Heights of the rows below the sliders of the open panel.
#[derive(Clone, Copy, Debug, PartialEq)]
struct MeterRows {
    /// Height of the peak meters.
    meters: f32,
    /// Height of the history lane, or zero while it is hidden.
    history: f32,
    /// Whether the peak meters are vertical bars around the scale.
    vertical: bool,
    /// Whether the correlation meter fits.
    correlation: bool,
    /// Whether the row that restores a hidden history lane shows.
    restore: bool,
}

impl PanelLayout {
    /// Lays out the open panel from the top: the title with the chevron, each slider below its caption,
    /// the Mid and Side meters with their scale, then the correlation meter and the history lane while they fit.
    pub fn new(size: Size, history_shown: bool) -> Self {
        let left = MARGIN;
        let width = MARGIN.mul_add(-2.0, size.width).max(0.0);
        let bottom = size.height - MARGIN;
        let row = |y: f32, height: f32| editor_layout::rect(left, y, width, height);
        let mut y = MARGIN + TITLE_HEIGHT + SECTION_GAP;
        let sliders = std::array::from_fn(|_| {
            let slider_row = SliderRow {
                label: row(y, editor_layout::SLIDER_LABEL_HEIGHT),
                slider: row(y + editor_layout::SLIDER_LABEL_HEIGHT, editor_layout::SLIDER_HEIGHT),
            };
            y += editor_layout::SLIDER_LABEL_HEIGHT + editor_layout::SLIDER_HEIGHT;
            slider_row
        });
        y += SECTION_GAP;
        let rows = MeterRows::new(bottom - y, history_shown);
        let area = row(y, rows.meters);
        let meters = if rows.vertical {
            Meters::vertical(area, VERTICAL_METER_WIDTH, 0.0, true)
        } else {
            Meters::horizontal(area)
        };
        y += rows.meters;
        let correlation = rows.correlation.then(|| {
            let bounds = row(y + ROW_GAP, editor_layout::CORRELATION_HEIGHT);
            y += ROW_GAP + editor_layout::CORRELATION_HEIGHT;
            bounds
        });
        let lane_shown = rows.history > 0.0;
        let history_handle = if lane_shown {
            Some(editor_layout::rect(
                (width - HISTORY_HANDLE_WIDTH).mul_add(0.5, left),
                y,
                HISTORY_HANDLE_WIDTH,
                HISTORY_HANDLE_HEIGHT,
            ))
        } else {
            rows.restore
                .then(|| row(bottom - HISTORY_RESTORE_HEIGHT, HISTORY_RESTORE_HEIGHT))
        };
        Self {
            title: editor_layout::rect(left, MARGIN, width - TITLE_HEIGHT, TITLE_HEIGHT),
            chevron: editor_layout::rect(left + width - TITLE_HEIGHT, MARGIN, TITLE_HEIGHT, TITLE_HEIGHT),
            sliders,
            mid_meter: meters.mid,
            side_meter: meters.side,
            scale: meters.scale,
            correlation,
            history_handle,
            history: lane_shown.then(|| row(y + HISTORY_HANDLE_HEIGHT, rows.history)),
        }
    }
}

impl RailLayout {
    /// Lays out the rail: the chevron at the top,
    /// then the captioned Mid and Side meters with the numbered scale between them.
    pub fn new(size: Size) -> Self {
        let inset = MARGIN * 0.5;
        let top = inset + TITLE_HEIGHT + RAIL_METER_TOP_GAP;
        let area = editor_layout::rect(0.0, top, size.width, (size.height - MARGIN - top).max(0.0));
        let meters = Meters::vertical(area, RAIL_METER_WIDTH, RAIL_SCALE_WIDTH, false);
        Self {
            chevron: editor_layout::rect((size.width - TITLE_HEIGHT) * 0.5, inset, TITLE_HEIGHT, TITLE_HEIGHT),
            mid_meter: meters.mid,
            side_meter: meters.side,
            scale: meters.scale,
        }
    }
}

impl Meters {
    /// Stacks the meters as two rows with the scale under their bars.
    fn horizontal(area: Rectangle) -> Self {
        let mid = Rectangle {
            height: METER_ROW_HEIGHT,
            ..area
        };
        let side = Rectangle {
            y: mid.y + METER_ROW_HEIGHT + METER_GAP,
            ..mid
        };
        let levels = MeterGeometry::new(side, true).levels;
        Self {
            mid,
            side,
            scale: peak_scale_bounds(Rectangle {
                y: side.y + METER_ROW_HEIGHT,
                height: SCALE_HEIGHT,
                ..levels
            }),
        }
    }

    /// Stands two vertical meters of the given width in the middle of an area, with a gap between them,
    /// and the scale from one bar to the other, so its ticks touch both.
    fn vertical(area: Rectangle, meter_width: f32, gap: f32, readout: bool) -> Self {
        let width = meter_width.mul_add(2.0, gap);
        let mid = Rectangle {
            x: (area.width - width).mul_add(0.5, area.x),
            width: meter_width,
            ..area
        };
        let side = Rectangle {
            x: mid.x + meter_width + gap,
            ..mid
        };
        let mid_bar = MeterGeometry::new(mid, readout);
        let left = mid_bar.track.x + mid_bar.track.width;
        let right = MeterGeometry::new(side, readout).track.x;
        Self {
            mid,
            side,
            scale: peak_scale_bounds(Rectangle {
                x: left,
                width: right - left,
                ..mid_bar.levels
            }),
        }
    }
}

impl MeterRows {
    /// Divides the height below the sliders between the peak meters, the correlation meter, and the history lane.
    ///
    /// The correlation meter needs room below the horizontal meters, and the history lane room below both.
    /// A hidden lane leaves a row that restores it where the lane would fit.
    /// The meters turn vertical when the rest leaves them enough height with the lane at its largest height.
    /// Otherwise the lane takes all the height left.
    fn new(height: f32, history_shown: bool) -> Self {
        let mut rows = Self {
            meters: HORIZONTAL_METERS_HEIGHT,
            history: 0.0,
            vertical: false,
            correlation: false,
            restore: false,
        };
        let below = height - HORIZONTAL_METERS_HEIGHT - ROW_GAP - editor_layout::CORRELATION_HEIGHT;
        rows.correlation = below >= 0.0;
        if !rows.correlation {
            return rows;
        }
        let lane = below - HISTORY_HANDLE_HEIGHT;
        let lane_fits = lane >= editor_layout::HISTORY_HEIGHT;
        rows.restore = lane_fits && !history_shown;
        let mut spare = below;
        if rows.restore {
            spare -= HISTORY_RESTORE_HEIGHT;
        } else if lane_fits {
            rows.history = lane.min(HISTORY_MAX_HEIGHT);
            spare -= HISTORY_HANDLE_HEIGHT + rows.history;
        }
        rows.vertical = HORIZONTAL_METERS_HEIGHT + spare >= VERTICAL_METERS_MIN_HEIGHT;
        if rows.vertical {
            rows.meters += spare;
        } else if rows.history > 0.0 {
            rows.history = lane;
        }
        rows
    }
}

/// Feeds the peak meters from the final output's published peaks, read and cleared without locks.
pub(super) fn peak_feed(range: MeterRange, shared: Arc<SharedState>) -> PeakFeed {
    PeakFeed::new(range, move || {
        let peaks = shared.take_mid_side_peaks();
        MidSidePeaks {
            mid: peaks.mid,
            side: peaks.side,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lays out the open panel at a height with a shown or hidden history lane.
    fn panel(height: f32, history_shown: bool) -> PanelLayout {
        PanelLayout::new(Size::new(editor_layout::FULL_BAND_PANEL_WIDTH, height), history_shown)
    }

    /// Returns the lower edge of an area.
    fn bottom(bounds: Rectangle) -> f32 {
        bounds.y + bounds.height
    }

    #[test]
    fn the_minimum_height_and_rail_width_fit_their_contents_exactly() {
        let rows = SLIDER_ROWS as f32 * (editor_layout::SLIDER_LABEL_HEIGHT + editor_layout::SLIDER_HEIGHT);
        assert_eq!(
            SECTION_GAP.mul_add(2.0, MARGIN.mul_add(2.0, TITLE_HEIGHT)) + rows + HORIZONTAL_METERS_HEIGHT,
            editor_layout::FULL_BAND_PANEL_MIN_HEIGHT
        );
        assert_eq!(
            editor_layout::FULL_BAND_RAIL_WIDTH,
            RAIL_METER_WIDTH.mul_add(2.0, RAIL_SCALE_WIDTH)
        );
    }

    #[test]
    fn the_minimum_panel_fits_the_sliders_and_meters_but_not_the_correlation() {
        let layout = panel(editor_layout::FULL_BAND_PANEL_MIN_HEIGHT, true);
        assert_eq!(bottom(layout.scale), editor_layout::FULL_BAND_PANEL_MIN_HEIGHT - MARGIN);
        assert_eq!(layout.correlation, None);
        assert_eq!(layout.history, None);
        assert_eq!(layout.history_handle, None);
        assert_eq!(
            layout.chevron.x + layout.chevron.width,
            editor_layout::FULL_BAND_PANEL_WIDTH - MARGIN
        );
        assert_eq!(layout.title.width + layout.chevron.width, layout.mid_meter.width);
        for (index, row) in layout.sliders.iter().enumerate() {
            assert_eq!(row.label.height, editor_layout::SLIDER_LABEL_HEIGHT);
            assert_eq!(bottom(row.label), row.slider.y);
            assert_eq!(
                row.slider.width,
                2.0f32.mul_add(-MARGIN, editor_layout::FULL_BAND_PANEL_WIDTH)
            );
            if let Some(next) = layout.sliders.get(index + 1) {
                assert_eq!(bottom(row.slider), next.label.y);
            }
        }
    }

    /// Every height keeps the areas inside the panel, in order, and without overlaps.
    #[test]
    fn rows_fill_every_height_in_order_without_overlapping() {
        for history_shown in [false, true] {
            for step in 0..960_u16 {
                let height = editor_layout::FULL_BAND_PANEL_MIN_HEIGHT + f32::from(step);
                let layout = panel(height, history_shown);
                let meters = bottom(layout.mid_meter)
                    .max(bottom(layout.side_meter))
                    .max(bottom(layout.scale));
                let mut previous = meters;
                for area in [layout.correlation, layout.history_handle, layout.history]
                    .into_iter()
                    .flatten()
                {
                    assert!(area.y >= previous, "{height} {area:?}");
                    previous = bottom(area);
                }
                assert!(previous <= height - MARGIN);
                assert!(layout.history.is_none() || history_shown);
            }
        }
    }

    /// The lane takes the rest of a low panel under horizontal meters,
    /// and stays at its largest height beside vertical ones, which take the rest.
    #[test]
    fn meters_turn_vertical_once_the_lane_has_its_largest_height() {
        let correlation = editor_layout::FULL_BAND_PANEL_MIN_HEIGHT + ROW_GAP + editor_layout::CORRELATION_HEIGHT;
        let lane = correlation + HISTORY_HANDLE_HEIGHT + editor_layout::HISTORY_HEIGHT;
        let is_vertical = |layout: PanelLayout| layout.mid_meter.height > layout.mid_meter.width;
        assert!(panel(correlation, true).correlation.is_some());
        assert_eq!(panel(lane - 1.0, true).history, None);
        let shown = panel(lane, true);
        assert_eq!(
            shown.history.map(|bounds| bounds.height),
            Some(editor_layout::HISTORY_HEIGHT)
        );
        assert!(!is_vertical(shown));
        let vertical = correlation + HISTORY_HANDLE_HEIGHT + HISTORY_MAX_HEIGHT + VERTICAL_METERS_MIN_HEIGHT
            - HORIZONTAL_METERS_HEIGHT;
        let low = panel(vertical - 1.0, true);
        assert!(!is_vertical(low));
        assert_eq!(low.history.map(bottom), Some(vertical - 1.0 - MARGIN));
        for height in [vertical, vertical + 200.0] {
            let tall = panel(height, true);
            assert!(is_vertical(tall));
            assert_eq!(tall.mid_meter.height, VERTICAL_METERS_MIN_HEIGHT + height - vertical);
            assert_eq!(tall.history.map(|bounds| bounds.height), Some(HISTORY_MAX_HEIGHT));
            assert_eq!(tall.history.map(bottom), Some(height - MARGIN));
        }
    }

    /// A hidden lane gives its height to the meters and leaves a full-width row at the bottom that restores it.
    #[test]
    fn a_hidden_lane_leaves_a_row_that_restores_it() {
        let shown = panel(560.0, true);
        let hidden = panel(560.0, false);
        assert_eq!(hidden.history, None);
        let restore = hidden.history_handle.expect("restore row");
        assert_eq!(
            restore,
            editor_layout::rect(MARGIN, 532.0, 240.0, HISTORY_RESTORE_HEIGHT)
        );
        assert!(hidden.mid_meter.height > shown.mid_meter.height);
        assert_eq!(
            shown.history_handle.map(|handle| handle.width),
            Some(HISTORY_HANDLE_WIDTH)
        );
        // Without room for the lane there is nothing to restore.
        assert_eq!(panel(300.0, false).history_handle, None);
    }

    /// The levels of a scale are the straight parts of the bars that it stands beside.
    #[test]
    fn scales_line_up_with_the_bars_of_both_meters() {
        let low = panel(400.0, true);
        let side = MeterGeometry::new(low.side_meter, true).levels;
        assert_eq!(MeterGeometry::new(low.mid_meter, true).levels.x, side.x);
        assert_eq!(
            low.scale,
            peak_scale_bounds(Rectangle {
                y: bottom(low.side_meter),
                height: SCALE_HEIGHT,
                ..side
            })
        );
        let tall = panel(700.0, true);
        let rail = RailLayout::new(Size::new(editor_layout::FULL_BAND_RAIL_WIDTH, 600.0));
        for (mid, side, scale, readout) in [
            (tall.mid_meter, tall.side_meter, tall.scale, true),
            (rail.mid_meter, rail.side_meter, rail.scale, false),
        ] {
            let [mid, side] = [mid, side].map(|bounds| MeterGeometry::new(bounds, readout));
            assert_eq!(scale.x, mid.track.x + mid.track.width);
            assert_eq!(scale.x + scale.width, side.track.x);
            assert_eq!(scale.y, peak_scale_bounds(mid.levels).y);
            assert_eq!(scale.height, peak_scale_bounds(mid.levels).height);
            assert_eq!(mid.levels.y, side.levels.y);
        }
        assert_eq!(
            rail.mid_meter.x,
            editor_layout::FULL_BAND_RAIL_WIDTH - (rail.side_meter.x + rail.side_meter.width)
        );
        assert_eq!(bottom(rail.chevron) + RAIL_METER_TOP_GAP, rail.mid_meter.y);
        assert_eq!(bottom(rail.mid_meter), 600.0 - MARGIN);
    }
}
