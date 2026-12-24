//! Geometry of the editor content in logical units, without any widget.
//!
//! The cards share the whole window, whose size the user chooses.
//! The width goes to the sliders and the peak meters, and most of the height to the scope or the bands.
//! The open scope stands at a side of the cards, or in the place of the cards with the controls.

use iced::{Point, Rectangle, Size};
use iced_baseview as iced;
use ms_control_dsp::{MAX_BANDS, MIN_BANDS};
use plugin_shared_ui::controls::TOOLBAR_HEIGHT;
use plugin_shared_ui::meters::{CORRELATION_HEIGHT, MeterGeometry, peak_scale_bounds};

use crate::editor_preferences::ScopePlacement;

/// Number of cards with the main controls: Input, Levels, Image, and Output.
pub const MAIN_CARD_COUNT: usize = 4;
/// Number of cards with two sliders.
const SLIDER_CARD_COUNT: usize = MAIN_CARD_COUNT - 1;
/// Number of switches in the Input card.
pub const INPUT_SWITCH_COUNT: usize = 3;
/// Number of sliders of a band: the Mid, Side, and Width trims, and the crossover above the band.
pub const BAND_SLIDER_COUNT: usize = 4;

/// Space around the content.
const MARGIN: f32 = 10.0;
/// Height of the header row.
const HEADER_HEIGHT: f32 = 32.0;
/// Gap between the header row and the toolbar row.
const HEADER_GAP: f32 = 6.0;
/// Widest toolbar, which holds its widest preset name field.
const TOOLBAR_MAX_WIDTH: f32 = 552.0;
/// Narrowest toolbar in the header row, which holds its narrowest preset name field.
const TOOLBAR_MIN_WIDTH: f32 = 328.0;
/// Gap between cards, and between the first cards and the row above them.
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
/// Inner width of the Input card around its centered switches.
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
/// Spacing of the three channel switches following Solo.
const CHANNEL_GAP: f32 = 2.0;
/// Smallest height of a band row, which four bands have in the lowest window.
const BAND_ROW_MIN_HEIGHT: f32 = 28.0;
/// Largest height of a band row, which keeps the rows of a high window together below their captions.
const BAND_ROW_MAX_HEIGHT: f32 = 56.0;
/// Smallest height of one of several lines of sliders in a band.
const BAND_LINE_MIN_HEIGHT: f32 = 28.0;
/// Largest height of one of several lines of sliders in a band.
const BAND_LINE_MAX_HEIGHT: f32 = 34.0;
/// Smallest gap between bands with several lines.
const BAND_MIN_GAP: f32 = 8.0;
/// Largest gap between bands with several lines, which keeps the lines of a band together.
const BAND_MAX_GAP: f32 = 32.0;
/// Width of the caption beside a slider in a band with several lines, which fits "Crossover".
const BAND_CAPTION_WIDTH: f32 = 66.0;
/// Smallest height of one horizontal peak meter.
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
/// Smallest height of a card with the main controls: its title and two captioned sliders.
const MAIN_CARD_HEIGHT: f32 =
    (CARD_PADDING + CAPTIONED_SLIDER_HEIGHT).mul_add(2.0, CARD_TITLE_HEIGHT + CARD_TITLE_GAP + SLIDER_ROW_GAP);
/// Smallest height of the Bands card: its title row, the column captions, and the rows of all bands.
/// Fewer bands have higher rows, so the band count moves no card.
const BANDS_CARD_HEIGHT: f32 = BAND_ROW_MIN_HEIGHT.mul_add(
    MAX_BANDS as f32,
    CARD_PADDING.mul_add(2.0, BUTTON_HEIGHT + BAND_HEADER_GAP + CAPTION_HEIGHT),
);
/// Smallest height of the Meters card.
const METERS_CARD_HEIGHT: f32 = CARD_PADDING.mul_add(2.0, CORRELATION_HEIGHT);
/// Smallest height of all cards.
const CARDS_MIN_HEIGHT: f32 = CARD_GAP.mul_add(2.0, MAIN_CARD_HEIGHT + BANDS_CARD_HEIGHT + METERS_CARD_HEIGHT);
/// Smallest width of the cards beside the scope, which keeps the four sliders of a band row readable.
const CARDS_MIN_WIDTH: f32 = 640.0;
/// Smallest width that `Auto` gives the scope beside the cards, which fits its whole title row.
pub const SCOPE_MIN_WIDTH: f32 = 358.0;
/// Smallest height that `Auto` gives the scope below the cards.
const SCOPE_MIN_HEIGHT: f32 = 240.0;
/// Smallest size of the scope at a chosen side,
/// whose width fits the longest display name in its short title row.
pub const CHOSEN_SCOPE_MIN_SIZE: Size = Size::new(210.0, 160.0);
/// Height that the main cards gain in a higher window.
const MAIN_CARD_GROWTH: Growth = Growth {
    share: 0.3,
    largest: 60.0,
};
/// Height that the Meters card gains in a higher window, which makes only the peak meters a little higher.
/// The Bands card takes the rest.
const METERS_CARD_GROWTH: Growth = Growth {
    share: 0.2,
    largest: 12.0,
};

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
    /// A/B comparison and presets, in the header row or in a row of their own below it.
    pub toolbar: Rectangle,
    /// Handle in the right margin that opens and closes the scope.
    pub scope_handle: Rectangle,
    /// Scope card, while the scope is open.
    pub scope: Option<Rectangle>,
    /// Cards with the controls, unless the open scope takes their place.
    pub controls: Option<ControlCards>,
    /// Card with the output meters.
    pub meters: MetersLayout,
}

/// Cards with the controls of the processing.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlCards {
    /// Card with the switches of the input.
    pub input: InputLayout,
    /// Levels, Image, and Output cards.
    pub sliders: [SliderCardLayout; SLIDER_CARD_COUNT],
    /// Card with the bands.
    pub bands: BandsLayout,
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
    /// Toolbar, where the row has room for it between the history buttons and the listening controls.
    pub toolbar: Option<Rectangle>,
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
    /// Captions above the sliders, while each band has all of them on one line.
    pub captions: Option<[Rectangle; BAND_SLIDER_COUNT]>,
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
    /// Swap and the two polarity controls in signal order.
    pub channels: [Rectangle; INPUT_SWITCH_COUNT],
    /// Captions beside the sliders, while they stand on several lines.
    pub captions: Option<[Rectangle; BAND_SLIDER_COUNT]>,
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

/// Division of the area below the header between the cards and the scope.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sections {
    /// Place of the shown cards.
    cards: Rectangle,
    /// Place of the open scope.
    scope: Option<Rectangle>,
    /// Whether the cards with the controls are shown, and not only the Meters card.
    shows_controls: bool,
}

/// Columns that the sliders of the bands stand in.
struct SliderColumns {
    /// Number of columns.
    count: usize,
    /// Distance of the first column from the left edge of a band.
    start: f32,
    /// Width of a column.
    width: f32,
}

/// Rest of an area that places are cut from.
struct Area(Rectangle);

/// Part of the extra height of a window that a card takes.
struct Growth {
    /// Share of the extra height.
    share: f32,
    /// Largest height that the card gains.
    largest: f32,
}

impl ContentLayout {
    /// Places everything in a window of a size, with the open scope at its side of the cards.
    #[must_use]
    pub fn new(size: Size, band_count: usize, scope: Option<ScopePlacement>) -> Self {
        let mut area = Area(inset(Rectangle::with_size(size), MARGIN));
        let header = HeaderLayout::new(area.top(HEADER_HEIGHT));
        let toolbar = header.toolbar.unwrap_or_else(|| {
            area.skip_top(HEADER_GAP);
            let row = area.top(TOOLBAR_HEIGHT);
            Rectangle {
                width: TOOLBAR_MAX_WIDTH.min(row.width),
                ..row
            }
        });
        area.skip_top(CARD_GAP);
        let scope_handle = centered(
            rectangle(size.width - MARGIN, area.0.y, MARGIN, area.0.height),
            Size::new(MARGIN, SCOPE_HANDLE_LENGTH),
        );
        let sections = Sections::new(area.0, scope);
        let mut cards = Area(sections.cards);
        let extra_height = cards.0.height - CARDS_MIN_HEIGHT;
        let (controls, meters) = if sections.shows_controls {
            let meters = cards.bottom(METERS_CARD_HEIGHT + METERS_CARD_GROWTH.of(extra_height));
            cards.skip_bottom(CARD_GAP);
            let main_height = MAIN_CARD_HEIGHT + MAIN_CARD_GROWTH.of(extra_height);
            (Some(ControlCards::new(cards.0, main_height, band_count)), meters)
        } else {
            (None, cards.0)
        };
        Self {
            header,
            toolbar,
            scope_handle,
            scope: sections.scope,
            controls,
            meters: MetersLayout::new(meters),
        }
    }
}

impl ControlCards {
    /// Places the main cards side by side at a height, and the Bands card in the rest of the area below them.
    /// The Input card is as wide as its switches, and the other main cards share the rest.
    fn new(area: Rectangle, main_height: f32, band_count: usize) -> Self {
        let mut area = Area(area);
        let mut main = Area(area.top(main_height));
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
        Self {
            input,
            sliders,
            bands: BandsLayout::new(area.0, band_count),
        }
    }
}

impl HeaderLayout {
    /// Places the product name and the icon buttons from the left, and the listening controls from the right.
    /// A wide row has the toolbar between them. The toolbar stops growing at its widest,
    /// and the history buttons then move with it, so the group stays centered.
    fn new(row: Rectangle) -> Self {
        let mut area = Area(row);
        let title = area.left(TITLE_WIDTH);
        area.skip_left(TIGHT_GAP);
        let settings = button_slot(area.left(ICON_WIDTH));
        area.skip_left(CONTROL_GAP);
        let bypass = button_slot(area.right(BYPASS_WIDTH));
        area.skip_right(CONTROL_GAP);
        let delta = button_slot(area.right(AUDITION_WIDTH));
        area.skip_right(TIGHT_GAP);
        let mono = button_slot(area.right(AUDITION_WIDTH));
        area.skip_right(CONTROL_GAP);
        let listen = button_slot(area.right(LISTEN_WIDTH));
        area.skip_right(TIGHT_GAP * 2.0);
        let listen_caption = button_slot(area.right(LISTEN_CAPTION_WIDTH));
        let toolbar_space = area.0.width - 2.0_f32.mul_add(ICON_WIDTH + CONTROL_GAP, TIGHT_GAP);
        let has_toolbar = toolbar_space >= TOOLBAR_MIN_WIDTH;
        if has_toolbar {
            area.skip_left(((toolbar_space - TOOLBAR_MAX_WIDTH).max(0.0) * 0.5).floor());
        }
        let undo = button_slot(area.left(ICON_WIDTH));
        area.skip_left(TIGHT_GAP);
        let redo = button_slot(area.left(ICON_WIDTH));
        area.skip_left(CONTROL_GAP);
        let toolbar = has_toolbar.then(|| area.left(toolbar_space.min(TOOLBAR_MAX_WIDTH)));
        Self {
            title,
            settings,
            undo,
            redo,
            toolbar,
            listen_caption,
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
                centered(switch, Size::new(ICON_WIDTH, BUTTON_HEIGHT))
            }),
        }
    }
}

impl SliderCardLayout {
    /// Places two captioned sliders below the title.
    /// Extra height goes equally above, between, and below them.
    fn new(card: Rectangle) -> Self {
        let mut area = Area(inset(card, CARD_PADDING));
        let title = area.top(CARD_TITLE_HEIGHT);
        area.skip_top(CARD_TITLE_GAP);
        let extra_height = CAPTIONED_SLIDER_HEIGHT.mul_add(-2.0, area.0.height) - SLIDER_ROW_GAP;
        let extra_gap = (extra_height / 3.0).floor();
        Self {
            card,
            title,
            rows: std::array::from_fn(|_| {
                area.skip_top(extra_gap);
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
    /// Places the title row and the sliders of each band.
    ///
    /// A low card has the sliders of a band on one line below shared captions.
    /// A higher one has them on two lines, Mid and Side above Width and the crossover, or each on a line of its own,
    /// with a caption beside each slider.
    /// The bands share the height up to their largest height.
    fn new(card: Rectangle, band_count: usize) -> Self {
        let mut area = Area(inset(card, CARD_PADDING));
        let mut header = Area(area.top(BUTTON_HEIGHT));
        let title = header.left(BANDS_TITLE_WIDTH);
        let count = header.left(BAND_COUNT_WIDTH);
        area.skip_top(BAND_HEADER_GAP);
        let bands = clamped_band_count(band_count);
        let lines = band_line_count(area.0.height, bands);
        let columns = SliderColumns::new(area.0, BAND_SLIDER_COUNT / lines);
        let captions = (lines == 1).then(|| {
            let line = area.top(CAPTION_HEIGHT);
            std::array::from_fn(|slider| columns.place(line, slider))
        });
        let share = (area.0.height / bands as f32).floor();
        let (line_height, band_height) = if lines == 1 {
            let height = share.min(BAND_ROW_MAX_HEIGHT);
            (height, height)
        } else {
            let height = ((share - BAND_MIN_GAP) / lines as f32)
                .floor()
                .min(BAND_LINE_MAX_HEIGHT);
            (height, height.mul_add(lines as f32, BAND_MAX_GAP).min(share))
        };
        let rows = (0..bands)
            .map(|band| BandRowLayout::new(area.top(band_height), line_height, &columns, band + 1 < bands))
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

impl BandRowLayout {
    /// Places the sliders of a band on lines of a height in the middle of its area, in the order of the keyboard.
    /// The name and the Solo button stand on the first line.
    fn new(area: Rectangle, line_height: f32, columns: &SliderColumns, has_crossover: bool) -> Self {
        let lines = BAND_SLIDER_COUNT / columns.count;
        let top = area.y + (line_height.mul_add(-(lines as f32), area.height) * 0.5).floor();
        let line = |index: usize| {
            let line = rectangle(area.x, line_height.mul_add(index as f32, top), area.width, line_height);
            centered(line, Size::new(area.width, SLIDER_HEIGHT))
        };
        let mut first = Area(line(0));
        let name = first.left(BAND_NAME_WIDTH);
        first.skip_left(TIGHT_GAP);
        let solo = centered(first.left(SOLO_SIZE), Size::new(SOLO_SIZE, SOLO_SIZE));
        let channels = std::array::from_fn(|_| {
            first.skip_left(CHANNEL_GAP);
            centered(first.left(SOLO_SIZE), Size::new(SOLO_SIZE, SOLO_SIZE))
        });
        let places: [Rectangle; BAND_SLIDER_COUNT] =
            std::array::from_fn(|slider| columns.place(line(slider / columns.count), slider));
        let captions = (lines > 1).then(|| {
            places.map(|place| Rectangle {
                width: BAND_CAPTION_WIDTH,
                ..place
            })
        });
        let [mid, side, width, crossover] = places.map(|place| {
            let mut place = Area(place);
            if captions.is_some() {
                place.skip_left(BAND_CAPTION_WIDTH);
            }
            place.0
        });
        Self {
            name,
            solo,
            channels,
            captions,
            mid,
            side,
            width,
            crossover: has_crossover.then_some(crossover),
        }
    }
}

impl MetersLayout {
    /// Places the peak meters above their scale, the correlation meter, and the measured width.
    ///
    /// The correlation meter takes its share of the width up to its largest width,
    /// so the peak meters, whose scale gains resolution with width, take most of the card and all of a wide one.
    /// A higher card has higher peak meters, while the correlation meter keeps its height,
    /// so its axis labels stay at its line.
    fn new(card: Rectangle) -> Self {
        let mut area = Area(inset(card, CARD_PADDING));
        let extra_row_height = (area.0.height - CORRELATION_HEIGHT) * 0.5;
        let row_height = METER_ROW_HEIGHT + extra_row_height;
        let mut readout = Area(area.right(WIDTH_READOUT_WIDTH));
        readout.skip_top(extra_row_height);
        let width_caption = readout.top(CAPTION_HEIGHT);
        let width = readout.top(SLIDER_HEIGHT);
        area.skip_right(METER_SECTION_GAP);
        let meter_width = area.0.width - METER_SECTION_GAP;
        let correlation_width = (meter_width * CORRELATION_SHARE).round().min(CORRELATION_MAX_WIDTH);
        let peaks = area.left(meter_width - correlation_width);
        let peaks_height = row_height.mul_add(2.0, METER_ROW_GAP + SCALE_HEIGHT);
        let mut peaks = Area(centered(peaks, Size::new(peaks.width, peaks_height)));
        let mid = peaks.top(row_height);
        peaks.skip_top(METER_ROW_GAP);
        let side = peaks.top(row_height);
        let levels = MeterGeometry::new(side, true).levels;
        let scale = peak_scale_bounds(rectangle(levels.x, peaks.0.y, levels.width, SCALE_HEIGHT));
        area.skip_left(METER_SECTION_GAP);
        Self {
            card,
            mid,
            side,
            scale,
            correlation: centered(area.0, Size::new(area.0.width, CORRELATION_HEIGHT)),
            width_caption,
            width,
        }
    }
}

impl Sections {
    /// Divides the area below the header.
    ///
    /// A chosen side stays the same at every size.
    /// Where the scope has no room there, it takes the place of all cards but the Meters card.
    fn new(area: Rectangle, scope: Option<ScopePlacement>) -> Self {
        let mut rest = Area(area);
        let width = width_beside(area.size());
        let height = height_below(area.size());
        let has_width = width >= CHOSEN_SCOPE_MIN_SIZE.width;
        let has_height = height >= CHOSEN_SCOPE_MIN_SIZE.height;
        let side = match scope {
            Some(ScopePlacement::Auto) => automatic_side(area.size()),
            side => side,
        };
        let (scope, shows_controls) = match side {
            None if scope.is_none() => (None, true),
            Some(ScopePlacement::Right) if has_width => {
                let scope = rest.right(width);
                rest.skip_right(CARD_GAP);
                (Some(scope), true)
            }
            Some(ScopePlacement::Left) if has_width => {
                let scope = rest.left(width);
                rest.skip_left(CARD_GAP);
                (Some(scope), true)
            }
            Some(ScopePlacement::Below) if has_height => {
                let scope = rest.bottom(height);
                rest.skip_bottom(CARD_GAP);
                (Some(scope), true)
            }
            Some(ScopePlacement::Above) if has_height => {
                let scope = rest.top(height);
                rest.skip_top(CARD_GAP);
                (Some(scope), true)
            }
            _ => {
                let scope = rest.top(area.height - METERS_CARD_HEIGHT - CARD_GAP);
                rest.skip_top(CARD_GAP);
                (Some(scope), false)
            }
        };
        Self {
            cards: rest.0,
            scope,
            shows_controls,
        }
    }
}

impl SliderColumns {
    /// Divides the width after the name and the four band buttons into columns.
    fn new(area: Rectangle, count: usize) -> Self {
        let start = (SOLO_SIZE + CHANNEL_GAP).mul_add(
            INPUT_SWITCH_COUNT as f32,
            BAND_NAME_WIDTH + TIGHT_GAP + SOLO_SIZE + CONTROL_GAP,
        );
        let gaps = CONTROL_GAP * (count - 1) as f32;
        Self {
            count,
            start,
            width: ((area.width - start - gaps) / count as f32).floor(),
        }
    }

    /// Returns the place of a slider with its caption on its line.
    fn place(&self, line: Rectangle, slider: usize) -> Rectangle {
        let column = (slider % self.count) as f32;
        Rectangle {
            x: (self.width + CONTROL_GAP).mul_add(column, line.x + self.start),
            width: self.width,
            ..line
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

    /// Cuts a place from the bottom.
    fn bottom(&mut self, height: f32) -> Rectangle {
        self.skip_bottom(height);
        Rectangle {
            y: self.0.y + self.0.height,
            height,
            ..self.0
        }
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

    /// Leaves out a part at the bottom.
    fn skip_bottom(&mut self, height: f32) {
        self.0.height -= height;
    }
}

impl Growth {
    /// Returns the height that the card gains from the extra height of the window.
    fn of(&self, extra_height: f32) -> f32 {
        (extra_height * self.share).round().min(self.largest)
    }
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

/// Returns the number of lines that the sliders of every band stand on: 1, 2, or as many as there are sliders.
/// Lines need room for all bands, so the number depends only on the height of the bands and their count.
fn band_line_count(height: f32, bands: usize) -> usize {
    let share = (height / bands as f32).floor();
    let fits = |lines: usize| share >= BAND_LINE_MIN_HEIGHT.mul_add(lines as f32, BAND_MIN_GAP);
    [BAND_SLIDER_COUNT, 2]
        .into_iter()
        .find(|lines| fits(*lines))
        .unwrap_or(1)
}

/// Returns the side where the shorter side of the scope is longer, or none where no side has room for it.
fn automatic_side(area: Size) -> Option<ScopePlacement> {
    let (width, height) = (width_beside(area), height_below(area));
    let fits_below = height >= SCOPE_MIN_HEIGHT;
    if width >= SCOPE_MIN_WIDTH && (!fits_below || width >= area.width.min(height)) {
        Some(ScopePlacement::Right)
    } else {
        fits_below.then_some(ScopePlacement::Below)
    }
}

/// Returns the width that the scope has beside the cards in an area, which is negative where it has no room.
/// It shares the width that both have beyond their smallest ones, up to a square,
/// and gives up its own width first where that is missing.
fn width_beside(area: Size) -> f32 {
    let spare = area.width - CARDS_MIN_WIDTH - CARD_GAP - SCOPE_MIN_WIDTH;
    if spare < 0.0 {
        SCOPE_MIN_WIDTH + spare
    } else {
        spare.mul_add(0.5, SCOPE_MIN_WIDTH).floor().min(area.height)
    }
}

/// Returns the height that the scope has below or above the cards in an area: all that they do not need.
const fn height_below(area: Size) -> f32 {
    area.height - CARDS_MIN_HEIGHT - CARD_GAP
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
    use crate::plugin::EDITOR_SIZES;
    use ms_control_dsp::CROSSOVER_COUNT;

    /// Smallest window.
    const SMALLEST: Size = Size::new(740.0, 512.0);
    /// Window of a new instance.
    const DEFAULT: Size = Size::new(1080.0, 512.0);
    /// Largest window.
    const LARGEST: Size = Size::new(2040.0, 1200.0);
    /// Lowest window whose main cards have the sizes worked out by hand below.
    const NARROW: Size = Size::new(800.0, 512.0);

    /// Every choice of the side of the scope.
    const PLACEMENTS: [ScopePlacement; 5] = [
        ScopePlacement::Auto,
        ScopePlacement::Right,
        ScopePlacement::Left,
        ScopePlacement::Below,
        ScopePlacement::Above,
    ];

    /// Returns the cards with the controls of a window with a closed scope.
    fn controls(size: Size, band_count: usize) -> ControlCards {
        ContentLayout::new(size, band_count, None)
            .controls
            .expect("cards of a closed scope")
    }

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
            layout.meters.mid,
            layout.meters.side,
            layout.meters.scale,
            layout.meters.correlation,
            layout.meters.width_caption,
            layout.meters.width,
        ];
        places.extend(layout.scope);
        if let Some(ControlCards { input, sliders, bands }) = &layout.controls {
            places.extend([input.title, bands.title, bands.count]);
            places.extend(input.switches);
            for card in sliders {
                places.push(card.title);
                places.extend(card.rows.iter().flat_map(|row| [row.caption, row.slider]));
            }
            places.extend(bands.captions.into_iter().flatten());
            for row in &bands.rows {
                let captions = row.captions.into_iter().flatten().enumerate();
                places.extend(
                    captions.filter_map(|(slider, caption)| (slider < 3 || row.crossover.is_some()).then_some(caption)),
                );
                places.extend([row.name, row.solo, row.mid, row.side, row.width]);
                places.extend(row.channels);
                places.extend(row.crossover);
            }
        }
        places
    }

    /// Returns the sliders of a band in the order of the keyboard.
    fn sliders(row: &BandRowLayout) -> Vec<Rectangle> {
        [row.mid, row.side, row.width]
            .into_iter()
            .chain(row.crossover)
            .collect()
    }

    /// Lists the cards of a layout, from the Input card to the Meters card.
    fn cards(layout: &ContentLayout) -> Vec<Rectangle> {
        let mut cards = Vec::new();
        if let Some(ControlCards { input, sliders, bands }) = &layout.controls {
            cards.push(input.card);
            cards.extend(sliders.map(|card| card.card));
            cards.push(bands.card);
        }
        cards.push(layout.meters.card);
        cards
    }

    /// The smallest window has exactly the room that the cards need below both rows above them.
    #[test]
    fn the_smallest_window_fits_the_cards() {
        let sizes = &EDITOR_SIZES;
        let size = |dimensions: plugin_shared_framework::EditorDimensions| {
            Size::new(dimensions.width as f32, dimensions.height as f32)
        };
        assert_eq!(
            [sizes.minimum, sizes.default, sizes.maximum].map(size),
            [SMALLEST, DEFAULT, LARGEST]
        );
        let layout = ContentLayout::new(SMALLEST, MAX_BANDS, None);
        assert_eq!(
            cards(&layout).iter().map(|card| card.height).sum::<f32>(),
            142.0_f32.mul_add(4.0, 184.0 + 72.0)
        );
        assert_eq!(CARDS_MIN_HEIGHT, 414.0);
        assert_eq!(layout.meters.card.y + layout.meters.card.height, 502.0);
        let bands = controls(SMALLEST, MAX_BANDS).bands;
        assert_eq!(bands.rows[1].mid.y, 328.0);
        for row in bands.rows {
            assert_eq!(row.channels.map(|bounds| bounds.size()), [Size::new(22.0, 22.0); 3]);
            assert!(row.mid.width >= 120.0);
        }
    }

    /// Header positions of a narrow window, worked out by hand from both margins.
    #[test]
    fn the_header_starts_at_both_margins() {
        let layout = ContentLayout::new(NARROW, 2, None);
        assert_eq!(
            layout.header,
            HeaderLayout {
                title: rectangle(10.0, 10.0, 104.0, 32.0),
                settings: rectangle(118.0, 14.0, 24.0, 24.0),
                undo: rectangle(154.0, 14.0, 24.0, 24.0),
                redo: rectangle(182.0, 14.0, 24.0, 24.0),
                toolbar: None,
                listen_caption: rectangle(328.0, 14.0, 48.0, 24.0),
                listen: rectangle(384.0, 14.0, 186.0, 24.0),
                mono: rectangle(582.0, 14.0, 60.0, 24.0),
                delta: rectangle(646.0, 14.0, 60.0, 24.0),
                bypass: rectangle(718.0, 14.0, 72.0, 24.0),
            }
        );
        assert_eq!(layout.toolbar, rectangle(10.0, 48.0, 552.0, 32.0));
        assert_eq!(layout.scope_handle, rectangle(790.0, 271.0, 10.0, 48.0));
    }

    /// A wide header has the toolbar in its row, and the cards start below that row.
    /// The widest toolbar stays in the middle of its space, together with the history buttons.
    #[test]
    fn a_wide_header_holds_the_toolbar() {
        for (width, undo, toolbar) in [
            (1029.0, 154.0, rectangle(10.0, 48.0, 552.0, 32.0)),
            (1030.0, 154.0, rectangle(218.0, 10.0, 328.0, 32.0)),
            (1080.0, 154.0, rectangle(218.0, 10.0, 378.0, 32.0)),
            (1254.0, 154.0, rectangle(218.0, 10.0, 552.0, 32.0)),
            (1455.0, 254.0, rectangle(318.0, 10.0, 552.0, 32.0)),
        ] {
            let size = Size::new(width, 512.0);
            let layout = ContentLayout::new(size, 2, None);
            assert_eq!(layout.toolbar, toolbar, "{width}");
            assert_eq!(layout.header.toolbar.is_some(), toolbar.y < 40.0);
            assert_eq!([layout.header.undo.x, layout.header.redo.x], [undo, undo + 28.0]);
            assert_eq!(layout.header.listen_caption.x, width - 472.0);
            assert_eq!(controls(size, 2).input.card.y, toolbar.y + 40.0);
        }
    }

    /// Card positions of a narrow window, worked out by hand. The last card takes the two left over units.
    #[test]
    fn the_main_cards_share_the_width() {
        let layout = controls(NARROW, 2);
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

    /// Positions in the Bands card of a narrow window, worked out by hand. Two bands share the height of four.
    #[test]
    fn each_band_has_a_row_with_the_crossover_above_it() {
        let bands = controls(NARROW, 2).bands;
        assert_eq!(bands.card, rectangle(10.0, 238.0, 780.0, 184.0));
        assert_eq!(bands.title, rectangle(22.0, 250.0, 52.0, 24.0));
        assert_eq!(bands.count, rectangle(74.0, 250.0, 120.0, 24.0));
        assert_eq!(
            controls(NARROW, 3).bands.captions,
            Some([186.0, 337.0, 488.0, 639.0].map(|x| rectangle(x, 280.0, 139.0, 18.0)))
        );
        assert_eq!(
            controls(NARROW, 3).bands.rows[1],
            BandRowLayout {
                name: rectangle(22.0, 341.5, 54.0, 24.0),
                solo: rectangle(80.0, 342.5, 22.0, 22.0),
                channels: [104.0, 128.0, 152.0].map(|x| rectangle(x, 342.5, 22.0, 22.0)),
                captions: None,
                mid: rectangle(186.0, 341.5, 139.0, 24.0),
                side: rectangle(337.0, 341.5, 139.0, 24.0),
                width: rectangle(488.0, 341.5, 139.0, 24.0),
                crossover: Some(rectangle(639.0, 341.5, 139.0, 24.0)),
            }
        );
        // Two bands have room for two lines of sliders each.
        assert_eq!(bands.captions, None);
        let captions = |top: f32| {
            Some(
                [(186.0, top), (488.0, top), (186.0, top + 28.0), (488.0, top + 28.0)]
                    .map(|(x, y)| rectangle(x, y, 66.0, 24.0)),
            )
        };
        assert_eq!(
            bands.rows,
            [
                BandRowLayout {
                    name: rectangle(22.0, 286.0, 54.0, 24.0),
                    solo: rectangle(80.0, 287.0, 22.0, 22.0),
                    channels: [104.0, 128.0, 152.0].map(|x| rectangle(x, 287.0, 22.0, 22.0)),
                    captions: captions(286.0),
                    mid: rectangle(252.0, 286.0, 224.0, 24.0),
                    side: rectangle(554.0, 286.0, 224.0, 24.0),
                    width: rectangle(252.0, 314.0, 224.0, 24.0),
                    crossover: Some(rectangle(554.0, 314.0, 224.0, 24.0)),
                },
                BandRowLayout {
                    name: rectangle(22.0, 351.0, 54.0, 24.0),
                    solo: rectangle(80.0, 352.0, 22.0, 22.0),
                    channels: [104.0, 128.0, 152.0].map(|x| rectangle(x, 352.0, 22.0, 22.0)),
                    captions: captions(351.0),
                    mid: rectangle(252.0, 351.0, 224.0, 24.0),
                    side: rectangle(554.0, 351.0, 224.0, 24.0),
                    width: rectangle(252.0, 379.0, 224.0, 24.0),
                    crossover: None,
                },
            ]
        );
        for count in MIN_BANDS..=MAX_BANDS {
            let rows = controls(NARROW, count).bands.rows;
            let crossovers = rows.iter().filter(|row| row.crossover.is_some()).count();
            assert_eq!((rows.len(), crossovers), (count, count - 1));
        }
        assert_eq!(MAX_BANDS - 1, CROSSOVER_COUNT);
    }

    /// Positions in the Meters card of a narrow window, worked out by hand.
    /// The levels of the scale start and end with those of the bars above it.
    #[test]
    fn the_scale_spans_the_levels_of_the_meters() {
        let meters = ContentLayout::new(NARROW, 2, None).meters;
        assert_eq!(meters.card, rectangle(10.0, 430.0, 780.0, 72.0));
        assert_eq!(meters.mid, rectangle(22.0, 444.0, 456.0, 14.0));
        assert_eq!(meters.side, rectangle(22.0, 460.0, 456.0, 14.0));
        assert_eq!(meters.scale.y, 474.0);
        assert_eq!(meters.correlation, rectangle(502.0, 442.0, 196.0, 48.0));
        assert_eq!(meters.width_caption, rectangle(722.0, 442.0, 56.0, 18.0));
        assert_eq!(meters.width, rectangle(722.0, 460.0, 56.0, 24.0));
        let levels = MeterGeometry::new(meters.mid, true).levels;
        assert_eq!(meters.scale.center_x(), levels.center_x());
        assert!(meters.scale.width > levels.width);
        let wide = ContentLayout::new(LARGEST, 2, None).meters;
        assert_eq!(wide.correlation.width, 260.0);
    }

    /// A higher window gives most of its height to the bands, keeps their rows together,
    /// and never moves the axis labels of the correlation meter away from its line.
    #[test]
    fn a_higher_window_gives_its_height_to_the_bands() {
        let height = |card: Rectangle| card.height;
        for (extra, main, meters) in [(100.0, 30.0, 12.0), (30.0, 9.0, 6.0), (688.0, 60.0, 12.0)] {
            let layout = ContentLayout::new(Size::new(800.0, 512.0 + extra), 4, None);
            let cards = cards(&layout);
            assert_eq!(
                cards.iter().copied().map(height).collect::<Vec<_>>(),
                [
                    142.0 + main,
                    142.0 + main,
                    142.0 + main,
                    142.0 + main,
                    184.0 + extra - main - meters,
                    72.0 + meters,
                ]
            );
            assert_eq!(layout.meters.correlation.height, 48.0);
            assert_eq!(layout.meters.correlation.center_y(), layout.meters.card.center_y());
            assert_eq!(layout.meters.mid.height, meters.mul_add(0.5, 14.0));
        }
        for bands in MIN_BANDS..=MAX_BANDS {
            let rows = controls(LARGEST, bands).bands.rows;
            for pair in rows.windows(2) {
                assert_eq!(pair[1].mid.y - pair[0].mid.y, 168.0);
            }
        }
        // The sliders of the main cards stand apart by a third of the extra height.
        let [levels, ..] = controls(Size::new(800.0, 612.0), 4).sliders;
        assert_eq!(levels.rows.map(|row| row.caption.y), [136.0, 196.0]);
    }

    /// More height gives the sliders of every band the same or more lines, never fewer, up to a line each.
    /// They keep the order of the keyboard, and none is narrower than on one line.
    #[test]
    fn band_sliders_take_more_lines_in_a_higher_window() {
        for (bands, lowest) in [(2, 2), (3, 1), (4, 1)] {
            for width in [740.0, 1080.0, 2040.0] {
                let mut previous = lowest;
                for height in (512..=1200).step_by(4) {
                    let layout = controls(Size::new(width, height as f32), bands).bands;
                    let line_count = |row: &BandRowLayout| {
                        let mut tops: Vec<f32> = [row.mid, row.side, row.width].map(|slider| slider.y).to_vec();
                        tops.dedup();
                        // The highest band has no crossover, which would be the fourth line.
                        if tops.len() == 3 { 4 } else { tops.len() }
                    };
                    let lines = line_count(&layout.rows[0]);
                    assert!(layout.rows.iter().all(|row| line_count(row) == lines));
                    assert_eq!(layout.captions.is_some(), lines == 1);
                    assert!(lines >= previous, "{bands} bands in {width} by {height}");
                    assert!(height > 512 || lines == lowest);
                    previous = lines;
                    let one_line_width = ((width - 20.0 - 24.0 - 164.0 - 36.0) / 4.0_f32).floor();
                    for row in &layout.rows {
                        let sliders = sliders(row);
                        assert!(sliders.iter().all(|slider| slider.width >= one_line_width));
                        assert!(sliders.is_sorted_by(|first, second| (first.y, first.x) < (second.y, second.x)));
                    }
                }
                assert_eq!(previous, 4);
            }
        }
    }

    /// The scope goes beside the cards in a wide window, below them in a high one,
    /// and in the place of all cards but the meters in a small one, for every band count.
    /// Where it fits beside and below, it goes where it is larger.
    #[test]
    fn the_place_of_the_scope_follows_the_window() {
        let size = Size::new;
        for bands in MIN_BANDS..=MAX_BANDS {
            for (window, scope, control_cards) in [
                (SMALLEST, rectangle(10.0, 88.0, 720.0, 334.0), false),
                // The cards and the scope share the 54 units beyond their smallest widths.
                (DEFAULT, rectangle(685.0, 50.0, 385.0, 452.0), true),
                (size(2040.0, 512.0), rectangle(1578.0, 50.0, 452.0, 452.0), true),
                (size(740.0, 1200.0), rectangle(10.0, 510.0, 720.0, 680.0), true),
                (size(1080.0, 1200.0), rectangle(10.0, 472.0, 1060.0, 718.0), true),
                (LARGEST, rectangle(1165.0, 50.0, 865.0, 1140.0), true),
            ] {
                let layout = ContentLayout::new(window, bands, Some(ScopePlacement::Auto));
                assert_eq!(layout.scope, Some(scope), "{window:?}");
                assert_eq!(layout.controls.is_some(), control_cards, "{window:?}");
                let closed = ContentLayout::new(window, bands, None);
                assert_eq!((closed.scope, closed.controls.is_some()), (None, true));
                assert_eq!(closed.header, layout.header);
                assert_eq!(closed.scope_handle, layout.scope_handle);
            }
        }
    }

    /// A chosen side holds at every window size: the scope is there or in the place of the control cards.
    /// It takes the side as soon as there is room for the smallest scope.
    #[test]
    fn a_chosen_side_holds_at_every_size() {
        for placement in &PLACEMENTS[1..] {
            let is_beside = matches!(placement, ScopePlacement::Right | ScopePlacement::Left);
            for width in (720..=2020).step_by(4) {
                for height in (414..=1140).step_by(6) {
                    let area = rectangle(10.0, 88.0, width as f32, height as f32);
                    let place = format!("{placement:?} in {width} by {height}");
                    let Sections {
                        cards,
                        scope,
                        shows_controls,
                    } = Sections::new(area, Some(*placement));
                    let scope = scope.expect("open scope");
                    let has_room = if is_beside { width >= 858 } else { height >= 582 };
                    assert_eq!(shows_controls, has_room, "{place}");
                    assert!(cards.is_within(&area) && scope.is_within(&area), "{place}");
                    let gap = CARD_GAP - 0.5;
                    let reach = rectangle(
                        cards.x - gap,
                        cards.y - gap,
                        gap.mul_add(2.0, cards.width),
                        gap.mul_add(2.0, cards.height),
                    );
                    assert!(reach.intersection(&scope).is_none(), "{place}");
                    if !has_room {
                        assert_eq!(cards.height, METERS_CARD_HEIGHT, "{place}");
                        assert!(scope.y < cards.y, "{place}");
                        continue;
                    }
                    assert!(
                        cards.width >= CARDS_MIN_WIDTH && cards.height >= CARDS_MIN_HEIGHT,
                        "{place}"
                    );
                    let Size { width, height } = CHOSEN_SCOPE_MIN_SIZE;
                    assert!(scope.width >= width && scope.height >= height, "{place}");
                    let sides = [
                        scope.x > cards.x,
                        scope.x < cards.x,
                        scope.y > cards.y,
                        scope.y < cards.y,
                    ];
                    assert_eq!(
                        sides,
                        std::array::from_fn(|side| PLACEMENTS[side + 1] == *placement),
                        "{place}"
                    );
                }
            }
        }
    }

    /// Nothing leaves the window or covers another part, at any size and place of the scope.
    #[test]
    fn controls_never_overlap() {
        let covers = |first: &Rectangle, second: &Rectangle| {
            first
                .intersection(second)
                .is_some_and(|shared| shared.width >= 0.01 && shared.height >= 0.01)
        };
        for bands in MIN_BANDS..=MAX_BANDS {
            for scope in PLACEMENTS.map(Some).into_iter().chain([None]) {
                for width in [
                    740.0, 741.0, 800.4, 877.0, 878.0, 1025.0, 1026.0, 1029.5, 1030.0, 1080.0, 1600.3, 2040.0,
                ] {
                    for height in [512.0, 513.0, 600.6, 679.0, 680.0, 759.0, 760.0, 900.2, 1200.0] {
                        let size = Size::new(width, height);
                        let layout = ContentLayout::new(size, bands, scope);
                        let content = Rectangle::with_size(size);
                        let mut areas = cards(&layout);
                        areas.extend(layout.scope);
                        for parts in [places(&layout), areas] {
                            for (index, part) in parts.iter().enumerate() {
                                assert!(part.width > 0.0 && part.height > 0.0, "{part:?}");
                                assert!(part.is_within(&content), "{part:?} in {size:?}");
                                for other in parts.iter().skip(index + 1) {
                                    assert!(!covers(part, other), "{part:?} covers {other:?} in {size:?}");
                                }
                            }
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
