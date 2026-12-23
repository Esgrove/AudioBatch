//! Full-band inspector at the right of the editor: open, a panel of the full-band Mid, Side, and Width sliders,
//! Mid and Side peak meters of the final output, the full-band correlation, and its history lane,
//! and collapsed, a narrow rail with the chevron and live Mid and Side peak meters around a vertical scale.
//!
//! The geometry is computed by pure layouts, so tests check alignment without drawing.

use std::sync::Arc;

use iced_baseview::{Rectangle, Size};
use image_control_dsp::SharedState;
use plugin_shared_ui::meters::{MidSidePeaks, PeakFeed, peak_track};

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
/// Gap between sections.
const ROW_GAP: f32 = 6.0;
/// Width of a rail meter column, which fits its caption above the bar.
const RAIL_METER_WIDTH: f32 = 10.0;
/// Width of the rail's scale column between the meters, which fits a number such as -48.
const RAIL_SCALE_WIDTH: f32 = 16.0;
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
        let track = peak_track(side_meter, true);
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
        let track = peak_track(mid_meter, false);
        Self {
            chevron,
            mid_meter,
            side_meter,
            scale: editor_layout::rect(left + RAIL_METER_WIDTH, track.y, RAIL_SCALE_WIDTH, track.height),
        }
    }
}

/// Feeds the peak meters from the final output's published peaks, read and cleared without locks.
pub(super) fn peak_feed(shared: Arc<SharedState>) -> PeakFeed {
    PeakFeed::new(move || {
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
            let track = peak_track(meter, true);
            assert_eq!(track.x, panel.scale.x);
            assert_eq!(track.width, panel.scale.width);
        }
        let rail = RailLayout::new(Size::new(editor_layout::FULL_BAND_RAIL_WIDTH, 600.0));
        for meter in [rail.mid_meter, rail.side_meter] {
            let track = peak_track(meter, false);
            assert_eq!(track.y, rail.scale.y);
            assert_eq!(track.height, rail.scale.height);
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
}
