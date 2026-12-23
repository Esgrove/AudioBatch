//! Geometry of the editor content in logical units, without any widget.
//!
//! The content has no part that gains from more height, so each band count has one height.
//! The width goes to the sliders and the peak meters.
//! The open scope stands to the right of the cards and leaves their geometry as it is.

use iced::{Point, Rectangle, Size};
use iced_baseview as iced;
use ms_control_dsp::{MAX_BANDS, MIN_BANDS};
use plugin_shared_ui::controls::TOOLBAR_HEIGHT;
use plugin_shared_ui::meters::{CORRELATION_HEIGHT, MeterGeometry, peak_scale_bounds};

/// Number of cards with the main controls: Input, Levels, Image, and Output.
pub const MAIN_CARD_COUNT: usize = 4;
/// Number of cards with two sliders.
const SLIDER_CARD_COUNT: usize = MAIN_CARD_COUNT - 1;
/// Number of switches in the Input card.
pub const INPUT_SWITCH_COUNT: usize = 3;
/// Number of slider columns in a band row: Mid, Side, Width, and the crossover above the band.
pub const BAND_COLUMN_COUNT: usize = 4;
/// Gap between the scope and the cards beside it.
pub const SCOPE_GAP: f32 = CARD_GAP;

/// Space around the content.
const MARGIN: f32 = 10.0;
/// Height of the header row.
const HEADER_HEIGHT: f32 = 32.0;
/// Gap between the header row and the toolbar row.
const HEADER_GAP: f32 = 6.0;
/// Widest toolbar, which holds its widest preset name field.
const TOOLBAR_MAX_WIDTH: f32 = 552.0;
/// Gap between cards, and between the toolbar row and the first cards.
const CARD_GAP: f32 = 8.0;
/// Length of the scope handle along the right margin.
const SCOPE_HANDLE_LENGTH: f32 = 48.0;
/// Space between the edge of a card and its controls.
const CARD_PADDING: f32 = 12.0;
/// Height of the title of a card.
const CARD_TITLE_HEIGHT: f32 = 20.0;
/// Gap between the title of a card and its controls.
const CARD_TITLE_GAP: f32 = 6.0;
/// Height of a caption above a slider.
const CAPTION_HEIGHT: f32 = 18.0;
/// Height of a slider with its value box.
pub const SLIDER_HEIGHT: f32 = 24.0;
/// Gap between the two sliders of a card.
const SLIDER_ROW_GAP: f32 = 8.0;
/// Height of a text button, an icon button, or a row of segments.
const BUTTON_HEIGHT: f32 = 24.0;
/// Gap between controls in a row.
const CONTROL_GAP: f32 = 12.0;
/// Small gap between related controls, such as Undo and Redo.
const TIGHT_GAP: f32 = 4.0;
/// Width of the product name in the header.
const TITLE_WIDTH: f32 = 104.0;
/// Width of the Settings, Undo, and Redo icon buttons.
const ICON_WIDTH: f32 = 24.0;
/// Width of the Bypass button.
const BYPASS_WIDTH: f32 = 72.0;
/// Width of the Mono and Delta buttons.
const AUDITION_WIDTH: f32 = 60.0;
/// Width of the caption before the Listen segments.
const LISTEN_CAPTION_WIDTH: f32 = 48.0;
/// Width of the Listen segments, which share it equally.
const LISTEN_WIDTH: f32 = 186.0;
/// Width of the switches of the Input card, which sets the width of the card.
const INPUT_SWITCH_WIDTH: f32 = 88.0;
/// Width of the title of the Bands card before the band count.
const BANDS_TITLE_WIDTH: f32 = 52.0;
/// Width of the band count segments, which share it equally.
const BAND_COUNT_WIDTH: f32 = 120.0;
/// Gap between the band count and the column captions.
const BAND_HEADER_GAP: f32 = 6.0;
/// Width of the band names in front of the band rows.
const BAND_NAME_WIDTH: f32 = 54.0;
/// Width and height of the Solo button after a band name.
const SOLO_SIZE: f32 = 22.0;
/// Height of a band row.
const BAND_ROW_HEIGHT: f32 = 28.0;
/// Height of one horizontal peak meter.
const METER_ROW_HEIGHT: f32 = 14.0;
/// Gap between the Mid and Side peak meters.
const METER_ROW_GAP: f32 = 2.0;
/// Height of the numbered scale below the peak meters.
const SCALE_HEIGHT: f32 = 14.0;
/// Gap between the peak meters, the correlation meter, and the measured width.
const METER_SECTION_GAP: f32 = 24.0;
/// Width of the measured width with its caption, which end at the edge of the card.
const WIDTH_READOUT_WIDTH: f32 = 56.0;
/// Share of the meter width that the correlation meter takes while it is below its largest width.
const CORRELATION_SHARE: f32 = 0.3;
/// Largest width of the correlation meter. A wider editor gives all further width to the peak meters.
const CORRELATION_MAX_WIDTH: f32 = 260.0;
/// Height of a slider with the caption above it.
const CAPTIONED_SLIDER_HEIGHT: f32 = CAPTION_HEIGHT + SLIDER_HEIGHT;
/// Height of a card with the main controls: its title and two captioned sliders.
const MAIN_CARD_HEIGHT: f32 =
    (CARD_PADDING + CAPTIONED_SLIDER_HEIGHT).mul_add(2.0, CARD_TITLE_HEIGHT + CARD_TITLE_GAP + SLIDER_ROW_GAP);
/// Height of the Meters card.
const METERS_CARD_HEIGHT: f32 = CARD_PADDING.mul_add(2.0, CORRELATION_HEIGHT);

/// Band names of each band count, from the lowest band.
const BAND_NAMES: [&[&str]; MAX_BANDS - MIN_BANDS + 1] = [
    &["Low", "High"],
    &["Low", "Middle", "High"],
    &["Low", "Low Mid", "High Mid", "High"],
];

/// Places of everything in the editor.
#[derive(Clone, Debug, PartialEq)]
pub struct ContentLayout {
    /// Header row.
    pub header: HeaderLayout,
    /// A/B comparison and presets.
    pub toolbar: Rectangle,
    /// Handle in the right margin that opens and closes the scope.
    pub scope_handle: Rectangle,
    /// Scope card, while the scope is open.
    pub scope: Option<Rectangle>,
    /// Card with the switches of the input.
    pub input: InputLayout,
    /// Levels, Image, and Output cards.
    pub sliders: [SliderCardLayout; SLIDER_CARD_COUNT],
    /// Card with the bands.
    pub bands: BandsLayout,
    /// Card with the output meters.
    pub meters: MetersLayout,
}

/// Places in the header row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeaderLayout {
    /// Product name.
    pub title: Rectangle,
    /// Settings gear.
    pub settings: Rectangle,
    /// Undo button.
    pub undo: Rectangle,
    /// Redo button.
    pub redo: Rectangle,
    /// Caption before the Listen segments.
    pub listen_caption: Rectangle,
    /// Listen segments.
    pub listen: Rectangle,
    /// Mono button.
    pub mono: Rectangle,
    /// Delta button.
    pub delta: Rectangle,
    /// Bypass button.
    pub bypass: Rectangle,
}

/// Places in the Input card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputLayout {
    /// Whole card.
    pub card: Rectangle,
    /// Title of the card.
    pub title: Rectangle,
    /// Swap, Invert L, and Invert R, from the top.
    pub switches: [Rectangle; INPUT_SWITCH_COUNT],
}

/// Places in a card with two sliders.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderCardLayout {
    /// Whole card.
    pub card: Rectangle,
    /// Title of the card.
    pub title: Rectangle,
    /// Upper and lower slider.
    pub rows: [CaptionedSlider; 2],
}

/// Places of a slider and the caption above it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptionedSlider {
    /// Caption.
    pub caption: Rectangle,
    /// Slider with its value box.
    pub slider: Rectangle,
}

/// Places in the Bands card.
#[derive(Clone, Debug, PartialEq)]
pub struct BandsLayout {
    /// Whole card.
    pub card: Rectangle,
    /// Title of the card.
    pub title: Rectangle,
    /// Band count segments.
    pub count: Rectangle,
    /// Captions above the slider columns.
    pub captions: [Rectangle; BAND_COLUMN_COUNT],
    /// One row per band, from the lowest.
    pub rows: Vec<BandRowLayout>,
}

/// Places in one band row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandRowLayout {
    /// Name of the band.
    pub name: Rectangle,
    /// Solo button.
    pub solo: Rectangle,
    /// Mid trim.
    pub mid: Rectangle,
    /// Side trim.
    pub side: Rectangle,
    /// Width trim.
    pub width: Rectangle,
    /// Crossover to the band above, which the highest band does not have.
    pub crossover: Option<Rectangle>,
}

/// Places in the Meters card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MetersLayout {
    /// Whole card.
    pub card: Rectangle,
    /// Peak meter of Mid.
    pub mid: Rectangle,
    /// Peak meter of Side.
    pub side: Rectangle,
    /// Scale below the peak meters, whose levels line up with theirs.
    pub scale: Rectangle,
    /// Correlation meter.
    pub correlation: Rectangle,
    /// Caption of the measured width.
    pub width_caption: Rectangle,
    /// Measured width.
    pub width: Rectangle,
}

/// Rest of an area that places are cut from.
struct Area(Rectangle);

impl ContentLayout {
    /// Places everything in a content width, with the open scope to the right of the cards.
    #[must_use]
    pub fn new(width: f32, band_count: usize, scope_open: bool) -> Self {
        let height = content_height(band_count);
        let mut area = Area(rectangle(
            MARGIN,
            MARGIN,
            MARGIN.mul_add(-2.0, width),
            MARGIN.mul_add(-2.0, height),
        ));
        let header = HeaderLayout::new(area.top(HEADER_HEIGHT));
        area.skip_top(HEADER_GAP);
        let mut toolbar = Area(area.top(TOOLBAR_HEIGHT));
        let toolbar = toolbar.left(TOOLBAR_MAX_WIDTH.min(toolbar.0.width));
        area.skip_top(CARD_GAP);
        let scope_handle = centered(
            rectangle(width - MARGIN, area.0.y, MARGIN, area.0.height),
            Size::new(MARGIN, SCOPE_HANDLE_LENGTH),
        );
        let scope = scope_open.then(|| {
            let card = area.right(scope_side(band_count));
            area.skip_right(CARD_GAP);
            card
        });
        let mut main = Area(area.top(MAIN_CARD_HEIGHT));
        let input = InputLayout::new(main.left(CARD_PADDING.mul_add(2.0, INPUT_SWITCH_WIDTH)));
        let card_width =
            (CARD_GAP.mul_add(-(SLIDER_CARD_COUNT as f32), main.0.width) / SLIDER_CARD_COUNT as f32).floor();
        let sliders = std::array::from_fn(|index| {
            main.skip_left(CARD_GAP);
            // The last card takes the units that the division left over, so the cards end at the margin.
            let is_last = index + 1 == SLIDER_CARD_COUNT;
            SliderCardLayout::new(main.left(if is_last { main.0.width } else { card_width }))
        });
        area.skip_top(CARD_GAP);
        let bands = BandsLayout::new(area.top(bands_card_height(band_count)), band_count);
        area.skip_top(CARD_GAP);
        Self {
            header,
            toolbar,
            scope_handle,
            scope,
            input,
            sliders,
            bands,
            meters: MetersLayout::new(area.top(METERS_CARD_HEIGHT)),
        }
    }
}

impl HeaderLayout {
    /// Places the product name and the icon buttons from the left, and the listening controls from the right.
    fn new(row: Rectangle) -> Self {
        let mut area = Area(row);
        let title = area.left(TITLE_WIDTH);
        area.skip_left(TIGHT_GAP);
        let settings = button_slot(area.left(ICON_WIDTH));
        area.skip_left(CONTROL_GAP);
        let undo = button_slot(area.left(ICON_WIDTH));
        area.skip_left(TIGHT_GAP);
        let redo = button_slot(area.left(ICON_WIDTH));
        let bypass = button_slot(area.right(BYPASS_WIDTH));
        area.skip_right(CONTROL_GAP);
        let delta = button_slot(area.right(AUDITION_WIDTH));
        area.skip_right(TIGHT_GAP);
        let mono = button_slot(area.right(AUDITION_WIDTH));
        area.skip_right(CONTROL_GAP);
        let listen = button_slot(area.right(LISTEN_WIDTH));
        area.skip_right(TIGHT_GAP * 2.0);
        Self {
            title,
            settings,
            undo,
            redo,
            listen_caption: button_slot(area.right(LISTEN_CAPTION_WIDTH)),
            listen,
            mono,
            delta,
            bypass,
        }
    }
}

impl InputLayout {
    /// Spreads the switches over the height below the title.
    fn new(card: Rectangle) -> Self {
        let mut area = Area(inset(card, CARD_PADDING));
        let title = area.top(CARD_TITLE_HEIGHT);
        area.skip_top(CARD_TITLE_GAP);
        let count = INPUT_SWITCH_COUNT as f32;
        let gap = (BUTTON_HEIGHT.mul_add(-count, area.0.height) / (count - 1.0)).floor();
        Self {
            card,
            title,
            switches: std::array::from_fn(|_| {
                let switch = area.top(BUTTON_HEIGHT);
                area.skip_top(gap);
                switch
            }),
        }
    }
}

impl SliderCardLayout {
    /// Places two captioned sliders below the title.
    fn new(card: Rectangle) -> Self {
        let mut area = Area(inset(card, CARD_PADDING));
        let title = area.top(CARD_TITLE_HEIGHT);
        area.skip_top(CARD_TITLE_GAP);
        Self {
            card,
            title,
            rows: std::array::from_fn(|_| {
                let row = CaptionedSlider {
                    caption: area.top(CAPTION_HEIGHT),
                    slider: area.top(SLIDER_HEIGHT),
                };
                area.skip_top(SLIDER_ROW_GAP);
                row
            }),
        }
    }
}

impl BandsLayout {
    /// Places the title row, the column captions, and one row per band.
    fn new(card: Rectangle, band_count: usize) -> Self {
        let mut area = Area(inset(card, CARD_PADDING));
        let mut header = Area(area.top(BUTTON_HEIGHT));
        let title = header.left(BANDS_TITLE_WIDTH);
        let count = header.left(BAND_COUNT_WIDTH);
        area.skip_top(BAND_HEADER_GAP);
        let mut captions = Area(area.top(CAPTION_HEIGHT));
        captions.skip_left(BAND_NAME_WIDTH + TIGHT_GAP + SOLO_SIZE + CONTROL_GAP);
        let columns = BAND_COLUMN_COUNT as f32;
        let column_width = (CONTROL_GAP.mul_add(-(columns - 1.0), captions.0.width) / columns).floor();
        let column = |row: &mut Area| {
            let place = row.left(column_width);
            row.skip_left(CONTROL_GAP);
            place
        };
        let captions = std::array::from_fn(|_| column(&mut captions));
        let bands = clamped_band_count(band_count);
        let rows = (0..bands)
            .map(|band| {
                let row = area.top(BAND_ROW_HEIGHT);
                let mut row = Area(centered(row, Size::new(row.width, SLIDER_HEIGHT)));
                let name = row.left(BAND_NAME_WIDTH);
                row.skip_left(TIGHT_GAP);
                let solo = centered(row.left(SOLO_SIZE), Size::new(SOLO_SIZE, SOLO_SIZE));
                row.skip_left(CONTROL_GAP);
                BandRowLayout {
                    name,
                    solo,
                    mid: column(&mut row),
                    side: column(&mut row),
                    width: column(&mut row),
                    crossover: (band + 1 < bands).then(|| column(&mut row)),
                }
            })
            .collect();
        Self {
            card,
            title,
            count,
            captions,
            rows,
        }
    }
}

impl MetersLayout {
    /// Places the peak meters above their scale, the correlation meter, and the measured width.
    ///
    /// The correlation meter takes its share of the width up to its largest width,
    /// so the peak meters, whose scale gains resolution with width, take most of the card and all of a wide one.
    fn new(card: Rectangle) -> Self {
        let mut area = Area(inset(card, CARD_PADDING));
        let mut readout = Area(area.right(WIDTH_READOUT_WIDTH));
        let width_caption = readout.top(CAPTION_HEIGHT);
        let width = readout.top(SLIDER_HEIGHT);
        area.skip_right(METER_SECTION_GAP);
        let meter_width = area.0.width - METER_SECTION_GAP;
        let correlation_width = (meter_width * CORRELATION_SHARE).round().min(CORRELATION_MAX_WIDTH);
        let peaks = area.left(meter_width - correlation_width);
        let peaks_height = METER_ROW_HEIGHT.mul_add(2.0, METER_ROW_GAP + SCALE_HEIGHT);
        let mut peaks = Area(centered(peaks, Size::new(peaks.width, peaks_height)));
        let mid = peaks.top(METER_ROW_HEIGHT);
        peaks.skip_top(METER_ROW_GAP);
        let side = peaks.top(METER_ROW_HEIGHT);
        let levels = MeterGeometry::new(side, true).levels;
        let scale = peak_scale_bounds(rectangle(levels.x, peaks.0.y, levels.width, SCALE_HEIGHT));
        area.skip_left(METER_SECTION_GAP);
        Self {
            card,
            mid,
            side,
            scale,
            correlation: area.0,
            width_caption,
            width,
        }
    }
}

impl Area {
    /// Cuts a place from the left.
    fn left(&mut self, width: f32) -> Rectangle {
        let place = Rectangle { width, ..self.0 };
        self.skip_left(width);
        place
    }

    /// Cuts a place from the right.
    fn right(&mut self, width: f32) -> Rectangle {
        self.skip_right(width);
        Rectangle {
            x: self.0.x + self.0.width,
            width,
            ..self.0
        }
    }

    /// Cuts a place from the top.
    fn top(&mut self, height: f32) -> Rectangle {
        let place = Rectangle { height, ..self.0 };
        self.skip_top(height);
        place
    }

    /// Leaves out a part at the left.
    fn skip_left(&mut self, width: f32) {
        self.0.x += width;
        self.0.width -= width;
    }

    /// Leaves out a part at the right.
    fn skip_right(&mut self, width: f32) {
        self.0.width -= width;
    }

    /// Leaves out a part at the top.
    fn skip_top(&mut self, height: f32) {
        self.0.y += height;
        self.0.height -= height;
    }
}

/// Returns the height of the content for a band count.
#[must_use]
pub fn content_height(band_count: usize) -> f32 {
    MARGIN.mul_add(2.0, HEADER_HEIGHT + HEADER_GAP + TOOLBAR_HEIGHT)
        + CARD_GAP.mul_add(3.0, MAIN_CARD_HEIGHT)
        + bands_card_height(band_count)
        + METERS_CARD_HEIGHT
}

/// Returns the side of the square scope card, from the top of the main cards to the bottom of the Meters card.
#[must_use]
pub fn scope_side(band_count: usize) -> f32 {
    content_height(band_count) - MARGIN.mul_add(2.0, HEADER_HEIGHT + HEADER_GAP + TOOLBAR_HEIGHT + CARD_GAP)
}

/// Returns the name of a band of a band count, or an empty text for a band above it.
#[must_use]
pub fn band_name(band_count: usize, band: usize) -> &'static str {
    BAND_NAMES
        .get(clamped_band_count(band_count) - MIN_BANDS)
        .and_then(|names| names.get(band))
        .copied()
        .unwrap_or_default()
}

/// Creates a rectangle from its corner and size.
#[must_use]
pub const fn rectangle(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
    Rectangle::new(Point::new(x, y), Size::new(width, height))
}

/// Returns the height of the Bands card: its title row, the column captions, and one row per band.
fn bands_card_height(band_count: usize) -> f32 {
    BAND_ROW_HEIGHT.mul_add(
        clamped_band_count(band_count) as f32,
        CARD_PADDING.mul_add(2.0, BUTTON_HEIGHT + BAND_HEADER_GAP + CAPTION_HEIGHT),
    )
}

/// Moves a band count into the supported range.
const fn clamped_band_count(band_count: usize) -> usize {
    if band_count < MIN_BANDS {
        MIN_BANDS
    } else if band_count > MAX_BANDS {
        MAX_BANDS
    } else {
        band_count
    }
}

/// Moves every edge of a place inward.
fn inset(bounds: Rectangle, amount: f32) -> Rectangle {
    rectangle(
        bounds.x + amount,
        bounds.y + amount,
        amount.mul_add(-2.0, bounds.width),
        amount.mul_add(-2.0, bounds.height),
    )
}

/// Returns a place of a size in the middle of another one.
fn centered(bounds: Rectangle, size: Size) -> Rectangle {
    rectangle(
        (bounds.width - size.width).mul_add(0.5, bounds.x),
        (bounds.height - size.height).mul_add(0.5, bounds.y),
        size.width,
        size.height,
    )
}

/// Returns the place of a button in the middle of the height of a header slot.
fn button_slot(slot: Rectangle) -> Rectangle {
    centered(slot, Size::new(slot.width, BUTTON_HEIGHT))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_preferences::{MAXIMUM_CONTROLS_WIDTH, MINIMUM_CONTROLS_WIDTH};
    use crate::plugin::EDITOR_SIZES;
    use ms_control_dsp::CROSSOVER_COUNT;

    /// Lists every place of a layout that a control or a text fills.
    fn places(layout: &ContentLayout) -> Vec<Rectangle> {
        let header = layout.header;
        let mut places = vec![
            header.title,
            header.settings,
            header.undo,
            header.redo,
            header.listen_caption,
            header.listen,
            header.mono,
            header.delta,
            header.bypass,
            layout.toolbar,
            layout.input.title,
            layout.bands.title,
            layout.bands.count,
            layout.meters.mid,
            layout.meters.side,
            layout.meters.scale,
            layout.meters.correlation,
            layout.meters.width_caption,
            layout.meters.width,
        ];
        places.extend(layout.scope);
        places.extend(layout.input.switches);
        for card in layout.sliders {
            places.push(card.title);
            places.extend(card.rows.iter().flat_map(|row| [row.caption, row.slider]));
        }
        places.extend(layout.bands.captions);
        for row in &layout.bands.rows {
            places.extend([row.name, row.solo, row.mid, row.side, row.width]);
            places.extend(row.crossover);
        }
        places
    }

    /// The heights and the sides of the scope are sums of the C++ constants, worked out by hand.
    #[test]
    fn heights_follow_the_band_count() {
        for (bands, height, side) in [(2, 456.0, 358.0), (3, 484.0, 386.0), (4, 512.0, 414.0)] {
            assert_eq!(content_height(bands), height);
            assert_eq!(scope_side(bands), side);
        }
        assert_eq!(content_height(0), content_height(MIN_BANDS));
        assert_eq!(content_height(9), content_height(MAX_BANDS));
    }

    /// The fixed sizes of the plugin hold the smallest and the largest layout.
    #[test]
    fn plugin_sizes_hold_every_layout() {
        let sizes = EDITOR_SIZES;
        assert_eq!(f64::from(sizes.minimum.width), MINIMUM_CONTROLS_WIDTH);
        assert_eq!(sizes.minimum.height as f32, content_height(MIN_BANDS));
        assert_eq!(sizes.default.height as f32, content_height(MIN_BANDS));
        assert_eq!(sizes.maximum.height as f32, content_height(MAX_BANDS));
        assert_eq!(
            f64::from(sizes.maximum.width),
            MAXIMUM_CONTROLS_WIDTH + f64::from(scope_side(MAX_BANDS) + SCOPE_GAP)
        );
    }

    /// Header positions of the default size, worked out by hand from both margins.
    #[test]
    fn the_header_starts_at_both_margins() {
        let layout = ContentLayout::new(800.0, 2, false);
        assert_eq!(
            layout.header,
            HeaderLayout {
                title: rectangle(10.0, 10.0, 104.0, 32.0),
                settings: rectangle(118.0, 14.0, 24.0, 24.0),
                undo: rectangle(154.0, 14.0, 24.0, 24.0),
                redo: rectangle(182.0, 14.0, 24.0, 24.0),
                listen_caption: rectangle(328.0, 14.0, 48.0, 24.0),
                listen: rectangle(384.0, 14.0, 186.0, 24.0),
                mono: rectangle(582.0, 14.0, 60.0, 24.0),
                delta: rectangle(646.0, 14.0, 60.0, 24.0),
                bypass: rectangle(718.0, 14.0, 72.0, 24.0),
            }
        );
        assert_eq!(layout.toolbar, rectangle(10.0, 48.0, 552.0, 32.0));
        assert_eq!(layout.scope_handle, rectangle(790.0, 243.0, 10.0, 48.0));
    }

    /// Card positions of the default size, worked out by hand. The last card takes the two left over units.
    #[test]
    fn the_main_cards_share_the_width() {
        let layout = ContentLayout::new(800.0, 2, false);
        assert_eq!(layout.input.card, rectangle(10.0, 88.0, 112.0, 142.0));
        assert_eq!(layout.input.title, rectangle(22.0, 100.0, 88.0, 20.0));
        assert_eq!(layout.input.switches.map(|switch| switch.y), [126.0, 160.0, 194.0]);
        assert_eq!(
            layout.sliders.map(|card| card.card),
            [
                rectangle(130.0, 88.0, 214.0, 142.0),
                rectangle(352.0, 88.0, 214.0, 142.0),
                rectangle(574.0, 88.0, 216.0, 142.0),
            ]
        );
        assert_eq!(
            layout.sliders[1].rows,
            [
                CaptionedSlider {
                    caption: rectangle(364.0, 126.0, 190.0, 18.0),
                    slider: rectangle(364.0, 144.0, 190.0, 24.0),
                },
                CaptionedSlider {
                    caption: rectangle(364.0, 176.0, 190.0, 18.0),
                    slider: rectangle(364.0, 194.0, 190.0, 24.0),
                },
            ]
        );
    }

    /// Positions in the Bands card of the default size, worked out by hand.
    #[test]
    fn each_band_has_a_row_with_the_crossover_above_it() {
        let bands = ContentLayout::new(800.0, 2, false).bands;
        assert_eq!(bands.card, rectangle(10.0, 238.0, 780.0, 128.0));
        assert_eq!(bands.title, rectangle(22.0, 250.0, 52.0, 24.0));
        assert_eq!(bands.count, rectangle(74.0, 250.0, 120.0, 24.0));
        assert_eq!(
            bands.captions,
            [114.0, 283.0, 452.0, 621.0].map(|x| rectangle(x, 280.0, 157.0, 18.0))
        );
        assert_eq!(
            bands.rows,
            [
                BandRowLayout {
                    name: rectangle(22.0, 300.0, 54.0, 24.0),
                    solo: rectangle(80.0, 301.0, 22.0, 22.0),
                    mid: rectangle(114.0, 300.0, 157.0, 24.0),
                    side: rectangle(283.0, 300.0, 157.0, 24.0),
                    width: rectangle(452.0, 300.0, 157.0, 24.0),
                    crossover: Some(rectangle(621.0, 300.0, 157.0, 24.0)),
                },
                BandRowLayout {
                    name: rectangle(22.0, 328.0, 54.0, 24.0),
                    solo: rectangle(80.0, 329.0, 22.0, 22.0),
                    mid: rectangle(114.0, 328.0, 157.0, 24.0),
                    side: rectangle(283.0, 328.0, 157.0, 24.0),
                    width: rectangle(452.0, 328.0, 157.0, 24.0),
                    crossover: None,
                },
            ]
        );
        for count in MIN_BANDS..=MAX_BANDS {
            let rows = ContentLayout::new(800.0, count, false).bands.rows;
            let crossovers = rows.iter().filter(|row| row.crossover.is_some()).count();
            assert_eq!((rows.len(), crossovers), (count, count - 1));
        }
        assert_eq!(MAX_BANDS - 1, CROSSOVER_COUNT);
    }

    /// Positions in the Meters card of the default size, worked out by hand.
    /// The levels of the scale start and end with those of the bars above it.
    #[test]
    fn the_scale_spans_the_levels_of_the_meters() {
        let meters = ContentLayout::new(800.0, 2, false).meters;
        assert_eq!(meters.card, rectangle(10.0, 374.0, 780.0, 72.0));
        assert_eq!(meters.mid, rectangle(22.0, 388.0, 456.0, 14.0));
        assert_eq!(meters.side, rectangle(22.0, 404.0, 456.0, 14.0));
        assert_eq!(meters.scale.y, 418.0);
        assert_eq!(meters.correlation, rectangle(502.0, 386.0, 196.0, 48.0));
        assert_eq!(meters.width_caption, rectangle(722.0, 386.0, 56.0, 18.0));
        assert_eq!(meters.width, rectangle(722.0, 404.0, 56.0, 24.0));
        let levels = MeterGeometry::new(meters.mid, true).levels;
        assert_eq!(meters.scale.center_x(), levels.center_x());
        assert!(meters.scale.width > levels.width);
        let wide = ContentLayout::new(1600.0, 2, false).meters;
        assert_eq!(wide.correlation.width, 260.0);
    }

    /// The open scope is a square beside cards that keep their places, and moves only what is at the right margin.
    #[test]
    fn the_scope_leaves_the_cards_where_they_are() {
        for bands in MIN_BANDS..=MAX_BANDS {
            let closed = ContentLayout::new(800.0, bands, false);
            let open = ContentLayout::new(800.0 + scope_side(bands) + SCOPE_GAP, bands, true);
            let scope = open.scope.expect("open scope");
            assert_eq!(scope, rectangle(798.0, 88.0, scope_side(bands), scope_side(bands)));
            assert_eq!(open.input, closed.input);
            assert_eq!(open.sliders, closed.sliders);
            assert_eq!(open.bands, closed.bands);
            assert_eq!(open.meters, closed.meters);
            assert_eq!(scope.y + scope.height, open.meters.card.y + open.meters.card.height);
            assert_eq!(closed.scope, None);
        }
    }

    /// No control leaves the content or covers another one at the smallest and largest widths.
    #[test]
    fn controls_never_overlap() {
        for bands in MIN_BANDS..=MAX_BANDS {
            for scope in [false, true] {
                let extra = if scope { scope_side(bands) + SCOPE_GAP } else { 0.0 };
                for controls in [740.0, 741.0, 800.4, 1600.0] {
                    let width = controls + extra;
                    let layout = ContentLayout::new(width, bands, scope);
                    let content = rectangle(0.0, 0.0, width, content_height(bands));
                    let places = places(&layout);
                    for (index, place) in places.iter().enumerate() {
                        assert!(place.width > 0.0 && place.height > 0.0, "{place:?}");
                        assert!(place.is_within(&content), "{place:?} in {width}");
                        for other in places.iter().skip(index + 1) {
                            let shared = place.intersection(other);
                            assert!(
                                shared.is_none_or(|shared| shared.width < 0.01 || shared.height < 0.01),
                                "{place:?} covers {other:?} in {width}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Every band has the name of its place among the bands.
    #[test]
    fn bands_are_named_by_their_count() {
        let names = |count: usize| (0..count).map(|band| band_name(count, band)).collect::<Vec<_>>();
        assert_eq!(names(2), ["Low", "High"]);
        assert_eq!(names(3), ["Low", "Middle", "High"]);
        assert_eq!(names(4), ["Low", "Low Mid", "High Mid", "High"]);
        assert_eq!(band_name(2, 2), "");
    }
}
