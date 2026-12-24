//! Logical-pixel editor geometry with measured band headings and responsive processing-header allocation.

use iced_baseview::{Point, Rectangle, Size};
use plugin_shared_ui::controls::PRESET_FIELD_MAX_WIDTH;

use crate::plugin::EDITOR_SIZES;

pub use plugin_shared_ui::controls::TOOLBAR_HEIGHT;

pub const DEFAULT_SIZE: (f32, f32) = (EDITOR_SIZES.default.width as f32, EDITOR_SIZES.default.height as f32);
pub const MIN_SIZE: (f32, f32) = (EDITOR_SIZES.minimum.width as f32, EDITOR_SIZES.minimum.height as f32);
pub const MAX_SIZE: (f32, f32) = (EDITOR_SIZES.maximum.width as f32, EDITOR_SIZES.maximum.height as f32);
pub const GAP: f32 = 8.0;
pub const HEADER_HEIGHT: f32 = 28.0;
pub const CORRELATION_HEIGHT: f32 = plugin_shared_ui::meters::CORRELATION_HEIGHT;
/// Height of the correlation and width history lanes with their readout headers and margins.
pub const HISTORY_HEIGHT: f32 = 72.0;
/// Width of the open full-band panel.
pub const FULL_BAND_PANEL_WIDTH: f32 = 260.0;
/// Width of the collapsed full-band rail, which fits two captioned meters around a numbered scale.
pub const FULL_BAND_RAIL_WIDTH: f32 = 44.0;
/// Smallest height that fits the panel's title, captioned sliders, and peak meters with their scale.
#[cfg(test)]
pub const FULL_BAND_PANEL_MIN_HEIGHT: f32 = 238.0;
/// Width of the History handle at the right end of the band controls action row while the lanes are hidden.
pub const HISTORY_HANDLE_WIDTH: f32 = 56.0;
pub const CONTROLS_ACTION_HEIGHT: f32 = 12.0;
pub const RESTORE_HEIGHT: f32 = 18.0;
/// Size of the handle that hides a shown section, centred on the edge that the section moves.
pub const SECTION_ACTION_SIZE: Size = Size::new(48.0, 16.0);
#[cfg(test)]
pub const BAND_HEIGHT: f32 = 304.0;
/// The 24-pixel value row and its padding sit below the channel switches.
pub const COMPACT_BAND_HEIGHT: f32 = 28.0 + CHANNEL_GAP + CHANNEL_SIZE.height;
pub const MIN_BAND_HEIGHT: f32 = 280.0;
pub const MIN_PLOT_HEIGHT: f32 = 160.0;
pub const BAND_INSET: f32 = 10.0;
pub const BAND_HEADER_HEIGHT: f32 = 20.0;
pub const BAND_SOLO_SIZE: f32 = 24.0;
pub const BAND_HEADING_GAP: f32 = 6.0;
pub const PRESET_FIELD_MIN_WIDTH: f32 = 120.0;
/// A/B, Copy, Presets, and their deliberate inter-group spacing.
pub const PROCESSING_TOOLBAR_FIXED_WIDTH: f32 = 232.0;
pub const PROCESSING_TOOLBAR_MIN_WIDTH: f32 = PROCESSING_TOOLBAR_FIXED_WIDTH + PRESET_FIELD_MIN_WIDTH;
pub const PROCESSING_TOOLBAR_MAX_WIDTH: f32 = PROCESSING_TOOLBAR_FIXED_WIDTH + PRESET_FIELD_MAX_WIDTH;
pub const SLIDER_LABEL_HEIGHT: f32 = 18.0;
/// The first slider caption shares its row with the band's channel switches.
pub const CHANNEL_SIZE: Size = Size::new(22.0, SLIDER_LABEL_HEIGHT);
/// Clear space between adjacent channel targets.
pub const CHANNEL_GAP: f32 = 2.0;
pub const SLIDER_HEIGHT: f32 = 26.0;
pub const VALUE_WIDTH: f32 = 78.0;
pub const PLOT_INSETS: [f32; 4] = [11.5, 16.0, 18.0, 16.0];
pub const BAND_NAMES: [&str; 4] = ["Low", "Low Mid", "High Mid", "High"];
pub const FIELD_NAMES: [&str; 5] = ["Mid", "Side", "Width", "Recover", "Pan"];

/// Absolute header targets anchor Output to the right edge or the visible toolbar chevron.
#[derive(Clone, Copy, Debug)]
pub struct Header {
    pub title: Rectangle,
    pub settings: Rectangle,
    pub pre: Rectangle,
    pub post: Rectangle,
    pub undo: Rectangle,
    pub redo: Rectangle,
    pub mono: Rectangle,
    pub delta: Rectangle,
    pub bypass: Rectangle,
    pub output_label: Rectangle,
    pub output: Rectangle,
    pub toolbar: Rectangle,
    pub processing_toolbar: Option<Rectangle>,
}

/// Persisted section choices that decide the editor layout, independent of the window size.
#[derive(Clone, Copy, Debug, Default)]
pub struct Visibility {
    /// The processing toolbar shows, on its own row when the header cannot hold it.
    pub toolbar: bool,
    /// The correlation row shows instead of its restore handle.
    pub correlation: bool,
    /// The history lanes show between the correlation row and the band controls.
    pub history: bool,
    /// The full-band panel is open instead of its rail.
    pub full_band_open: bool,
    /// The band controls are compact.
    pub compact: bool,
    /// The spectrogram is hidden behind its restore row.
    pub hidden: bool,
}

/// Section bounds include the separate twelve-pixel controls-disclosure margin.
#[derive(Clone, Copy, Debug)]
pub struct Sections {
    /// Spectrogram plot.
    pub plot: Rectangle,
    /// Drag target between the plot and the rows below it.
    pub divider: Rectangle,
    /// Correlation meter row, empty while the meters are hidden.
    pub correlation: Rectangle,
    /// History lanes row, empty and at the top of the action row while the lanes are hidden.
    pub history: Rectangle,
    /// Band controls row.
    pub bands: Rectangle,
    /// Full-band panel or rail at the right of everything below the header and the toolbar.
    pub full_band: Rectangle,
    /// Height of the band controls row.
    pub band: f32,
    /// Height of one slider row in a band strip.
    pub band_row: f32,
    /// Gap between a band heading and its first slider row, up to eight pixels.
    pub band_header_gap: f32,
    /// Width of one band strip.
    pub strip_width: f32,
}

/// One measured decision keeps every band's frequency label on the same row.
#[derive(Clone, Copy, Debug)]
pub struct BandHeadings {
    pub inline: bool,
    pub link_width: f32,
}

impl Header {
    /// Applies the C++ whole-pixel compression order, rather than a width-threshold redesign.
    pub fn new(width: f32) -> Self {
        let width = GAP.mul_add(-2.0, width).floor() as i32;
        let mut pressure = (798 - width).max(0);
        let mut group_gaps = [8; 6];
        let mut icon_gaps = [4; 2];
        let mut identity = [140];
        let mut buttons = [60; 3];
        let mut taps = [42; 2];
        let mut label = [52];
        for (slots, minimum) in [
            (group_gaps.as_mut_slice(), 2),
            (icon_gaps.as_mut_slice(), 2),
            (identity.as_mut_slice(), 112),
            (buttons.as_mut_slice(), 48),
            (taps.as_mut_slice(), 34),
            (label.as_mut_slice(), 42),
        ] {
            while pressure > 0 && slots.iter().any(|slot| *slot > minimum) {
                for slot in &mut *slots {
                    if pressure > 0 && *slot > minimum {
                        *slot -= 1;
                        pressure -= 1;
                    }
                }
            }
        }
        let output = width
            - identity[0]
            - 96
            - taps.iter().sum::<i32>()
            - buttons.iter().sum::<i32>()
            - label[0]
            - group_gaps.iter().sum::<i32>()
            - icon_gaps.iter().sum::<i32>();
        let mut x = GAP;
        let mut take = |width: i32, gap: i32| {
            x += gap as f32;
            let bounds = rect(x, GAP, width as f32, HEADER_HEIGHT);
            x += width as f32;
            bounds
        };
        let mut header = Self {
            title: take(identity[0], 0),
            settings: take(24, 0),
            pre: take(taps[0], group_gaps[0]),
            post: take(taps[1], 0),
            undo: take(24, group_gaps[1]),
            redo: take(24, icon_gaps[0]),
            mono: take(buttons[0], group_gaps[2] + (output - 240).max(0)),
            delta: take(buttons[1], group_gaps[3]),
            bypass: take(buttons[2], group_gaps[4]),
            output_label: take(label[0], group_gaps[5]),
            output: take(output.min(240), 0),
            toolbar: take(24, icon_gaps[1]),
            processing_toolbar: None,
        };
        let reclaimed = header.toolbar.width + icon_gaps[1] as f32;
        let processing_x = header.redo.x + header.redo.width + GAP;
        let available = header.mono.x + reclaimed - GAP - processing_x;
        if available >= PROCESSING_TOOLBAR_MIN_WIDTH {
            header.processing_toolbar = Some(rect(
                processing_x,
                GAP - 2.0,
                available.min(PROCESSING_TOOLBAR_MAX_WIDTH),
                TOOLBAR_HEIGHT,
            ));
            for target in [
                &mut header.mono,
                &mut header.delta,
                &mut header.bypass,
                &mut header.output_label,
                &mut header.output,
            ] {
                target.x += reclaimed;
            }
        }
        header
    }
}

impl Sections {
    /// Allocates complete slider rows from the actual synchronized heading height.
    pub fn with_band_headings(mut self, headings: BandHeadings) -> Self {
        let inner = BAND_INSET.mul_add(-2.0, self.band) - headings.height();
        self.band_header_gap = 5.0_f32
            .mul_add(-(SLIDER_LABEL_HEIGHT + SLIDER_HEIGHT), inner)
            .clamp(0.0, 8.0);
        self.band_row = ((inner - self.band_header_gap) / 5.0).floor();
        self
    }

    /// Resolves current C++ section allocation, retaining full-strip height while compact values release plot space.
    #[cfg(test)]
    pub fn new(size: Size, toolbar: bool, correlation: bool, requested_band_height: f32, compact: bool) -> Self {
        Self::with_visibility(
            size,
            Visibility {
                toolbar,
                correlation,
                compact,
                ..Visibility::default()
            },
            requested_band_height,
        )
    }

    /// A hidden plot keeps a full-width restore row and releases its allocation to the sound controls.
    /// Shown history lanes sit between the correlation row and the band controls action row,
    /// and take their height from the plot.
    /// The full-band panel or its rail takes the right side of everything below the header and the toolbar.
    pub fn with_visibility(size: Size, visibility: Visibility, requested_band_height: f32) -> Self {
        let Visibility {
            toolbar,
            correlation,
            history,
            full_band_open,
            compact,
            hidden,
        } = visibility;
        let toolbar_row = toolbar && Header::new(size.width).processing_toolbar.is_none();
        let top = GAP + HEADER_HEIGHT + GAP + if toolbar_row { TOOLBAR_HEIGHT + GAP } else { 0.0 };
        let correlation_height = if correlation {
            CORRELATION_HEIGHT
        } else {
            RESTORE_HEIGHT
        };
        let history_height = if history { HISTORY_HEIGHT } else { 0.0 };
        let meter_rows = correlation_height + history_height + CONTROLS_ACTION_HEIGHT;
        let maximum = (size.height - GAP - top - GAP - MIN_PLOT_HEIGHT - meter_rows).max(MIN_BAND_HEIGHT);
        let band = if compact {
            COMPACT_BAND_HEIGHT
        } else if hidden {
            (size.height - GAP - top - RESTORE_HEIGHT - GAP - meter_rows).max(MIN_BAND_HEIGHT)
        } else {
            requested_band_height.clamp(MIN_BAND_HEIGHT, maximum)
        };
        let bands_y = size.height - GAP - band;
        let history_y = bands_y - CONTROLS_ACTION_HEIGHT - history_height;
        let correlation_y = history_y - correlation_height;
        let panel_width = if full_band_open {
            FULL_BAND_PANEL_WIDTH
        } else {
            FULL_BAND_RAIL_WIDTH
        };
        let width = (GAP.mul_add(-3.0, size.width) - panel_width).max(0.0);
        let inner = BAND_HEADER_HEIGHT.mul_add(-2.0, BAND_INSET.mul_add(-2.0, band));
        let band_header_gap = 5.0_f32
            .mul_add(-(SLIDER_LABEL_HEIGHT + SLIDER_HEIGHT), inner)
            .clamp(0.0, 8.0);
        Self {
            plot: rect(GAP, top, width, (correlation_y - GAP - top).max(0.0)),
            divider: rect(GAP, correlation_y - GAP - 4.0, width, GAP + 8.0),
            correlation: rect(GAP, correlation_y, width, correlation_height),
            history: rect(GAP, history_y, width, history_height),
            bands: rect(GAP, bands_y, width, band),
            full_band: rect(
                GAP.mul_add(2.0, width),
                top,
                panel_width,
                (size.height - GAP - top).max(0.0),
            ),
            band,
            band_row: ((inner - band_header_gap) / 5.0).floor(),
            band_header_gap,
            strip_width: (GAP.mul_add(-3.0, width) * 0.25).floor(),
        }
    }
}

impl BandHeadings {
    /// Uses the rendered strings and faces, so crossover changes can affect fit without editing sound or drafts.
    pub fn new(strip_width: f32, ranges: &[String; 4]) -> Self {
        let link_width = super::theme::CHECKBOX_SIZE
            + BAND_HEADING_GAP
            + super::theme::text_width("Link", super::theme::TEXT, super::theme::BAND_LINK_SIZE);
        let available = BAND_INSET.mul_add(-2.0, strip_width);
        let inline = BAND_NAMES.iter().zip(ranges).all(|(name, range)| {
            let title = super::theme::text_width(name, super::theme::SEMIBOLD, super::theme::BAND_TITLE_SIZE);
            let frequency = super::theme::text_width(range, super::theme::TEXT, super::theme::LABEL_SIZE);
            BAND_HEADING_GAP.mul_add(3.0, title + frequency + BAND_SOLO_SIZE + link_width) <= available
        });
        Self { inline, link_width }
    }

    /// A single-row heading returns its released row to the parameter controls.
    pub const fn height(self) -> f32 {
        if self.inline {
            BAND_SOLO_SIZE
        } else {
            BAND_HEADER_HEIGHT * 2.0
        }
    }
}

/// Returns the smallest editor height, which grows by the history lanes while they show,
/// so the spectrogram keeps its minimum height above the band controls.
pub fn minimum_height(history: bool) -> f32 {
    MIN_SIZE.1 + if history { HISTORY_HEIGHT } else { 0.0 }
}

/// Returns the smallest editor width, which grows by the open full-band panel beyond its rail,
/// so the band strips keep the width they have beside the rail at the minimum size.
pub fn minimum_width(full_band_open: bool) -> f32 {
    MIN_SIZE.0
        + if full_band_open {
            FULL_BAND_PANEL_WIDTH - FULL_BAND_RAIL_WIDTH
        } else {
            0.0
        }
}

/// Constructs a rectangle without positional tuples at layout call sites.
pub const fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
    Rectangle::new(Point::new(x, y), Size::new(width, height))
}

#[cfg(test)]
mod tests {
    use plugin_shared_ui::theme::{
        BAND_LINK_SIZE, BAND_TITLE_SIZE, BOLD, CHECKBOX_SIZE, LABEL_SIZE, MONO, ROBOTO, ROBOTO_BOLD, ROBOTO_MONO,
        ROBOTO_SEMIBOLD, SEMIBOLD, TEXT, TITLE_SIZE, VALUE_SIZE, text_width,
    };

    use super::*;

    #[test]
    fn default_bounds_match_independently_calculated_cpp_coordinates() {
        let sections = Sections::new(Size::new(1000.0, 764.0), true, true, 304.0, false);
        assert_eq!(sections.plot, rect(8.0, 84.0, 932.0, 300.0));
        assert_eq!(sections.correlation, rect(8.0, 392.0, 932.0, 48.0));
        assert_eq!(sections.bands, rect(8.0, 452.0, 932.0, 304.0));
        assert_eq!(sections.strip_width, 227.0);
        assert_eq!(sections.band_row, 47.0);
        assert_eq!(sections.band_header_gap, 8.0);
        let header = Header::new(1000.0);
        assert_eq!(header.settings, rect(148.0, 8.0, 24.0, 28.0));
        assert_eq!(header.mono, rect(468.0, 8.0, 60.0, 28.0));
        assert_eq!(header.output, rect(724.0, 8.0, 240.0, 28.0));
        assert_eq!(header.toolbar, rect(968.0, 8.0, 24.0, 28.0));
    }

    #[test]
    fn minimum_editor_uses_cpp_compression_and_complete_slider_rows() {
        let sections = Sections::new(Size::new(760.0, 600.0), true, true, 304.0, false);
        assert_eq!(sections.plot, rect(8.0, 84.0, 692.0, 160.0));
        assert_eq!(sections.bands, rect(8.0, 312.0, 692.0, 280.0));
        assert_eq!(sections.band_row, 44.0);
        let header = Header::new(760.0);
        assert_eq!(header.output, rect(536.0, 8.0, 190.0, 28.0));
        assert_eq!(header.toolbar.x + header.toolbar.width, 752.0);
    }

    #[test]
    fn history_lanes_sit_between_the_correlation_row_and_the_band_controls() {
        let size = Size::new(1000.0, 764.0 + HISTORY_HEIGHT);
        let hidden = Sections::with_visibility(
            size,
            Visibility {
                toolbar: true,
                correlation: true,
                history: false,
                compact: false,
                hidden: false,
                ..Visibility::default()
            },
            BAND_HEIGHT,
        );
        let shown = Sections::with_visibility(
            size,
            Visibility {
                toolbar: true,
                correlation: true,
                history: true,
                compact: false,
                hidden: false,
                ..Visibility::default()
            },
            BAND_HEIGHT,
        );
        assert_eq!(hidden.history.height, 0.0);
        assert_eq!(shown.bands, hidden.bands);
        assert_eq!(shown.history, rect(8.0, 440.0, 932.0, HISTORY_HEIGHT));
        assert_eq!(shown.correlation.y + shown.correlation.height, shown.history.y);
        assert_eq!(
            shown.history.y + shown.history.height + CONTROLS_ACTION_HEIGHT,
            shown.bands.y
        );
        assert_eq!(hidden.plot.height - shown.plot.height, HISTORY_HEIGHT);
        // A hidden correlation row keeps its restore handle above the lanes.
        let restore = Sections::with_visibility(
            size,
            Visibility {
                toolbar: true,
                correlation: false,
                history: true,
                compact: false,
                hidden: false,
                ..Visibility::default()
            },
            BAND_HEIGHT,
        );
        assert_eq!(restore.correlation.height, RESTORE_HEIGHT);
        assert_eq!(restore.correlation.y + RESTORE_HEIGHT, restore.history.y);
    }

    #[test]
    fn shown_lanes_raise_the_minimum_height_so_the_plot_keeps_its_minimum() {
        assert_eq!(minimum_height(false), MIN_SIZE.1);
        assert_eq!(minimum_height(true), MIN_SIZE.1 + HISTORY_HEIGHT);
        for history in [false, true] {
            let sections = Sections::with_visibility(
                Size::new(MIN_SIZE.0, minimum_height(history)),
                Visibility {
                    toolbar: true,
                    correlation: true,
                    history,
                    ..Visibility::default()
                },
                BAND_HEIGHT,
            );
            assert_eq!(sections.plot.height, MIN_PLOT_HEIGHT);
            assert_eq!(sections.band, MIN_BAND_HEIGHT);
        }
    }

    #[test]
    fn compact_values_keep_window_dimensions_and_release_plot_space() {
        let compact = Sections::new(Size::new(1000.0, 764.0), true, true, 304.0, true);
        assert_eq!(compact.bands, rect(8.0, 708.0, 932.0, 48.0));
        assert_eq!(compact.plot, rect(8.0, 84.0, 932.0, 556.0));
        assert_eq!(FIELD_NAMES, ["Mid", "Side", "Width", "Recover", "Pan"]);
    }

    #[test]
    fn output_stays_right_anchored_at_every_supported_width() {
        for width in 760..=4096 {
            let header = Header::new(width as f32);
            assert_eq!(header.toolbar.x + 24.0, width as f32 - 8.0);
            assert!((190.0..=240.0).contains(&header.output.width));
            assert!(header.output_label.x >= header.bypass.x + header.bypass.width);
            let output_right = header.output.x + header.output.width;
            if header.processing_toolbar.is_some() {
                assert_eq!(output_right, width as f32 - GAP);
            } else {
                assert!((2.0..=4.0).contains(&(header.toolbar.x - output_right)));
            }
            if let Some(processing) = header.processing_toolbar {
                assert_eq!(processing.x, header.redo.x + header.redo.width + GAP);
                assert!(processing.x + processing.width + GAP <= header.mono.x);
                assert!((PROCESSING_TOOLBAR_MIN_WIDTH..=PROCESSING_TOOLBAR_MAX_WIDTH).contains(&processing.width));
            }
        }
    }

    #[test]
    fn inline_toolbar_reclaims_only_the_automatic_second_row() {
        let first_inline = (760..=4096)
            .find(|width| Header::new(*width as f32).processing_toolbar.is_some())
            .expect("supported widths allow an inline toolbar");
        assert!(first_inline > 1000);
        let narrow = Size::new((first_inline - 1) as f32, 764.0);
        let wide = Size::new(first_inline as f32, 764.0);
        assert!(Header::new(narrow.width).processing_toolbar.is_none());
        for compact in [false, true] {
            let shown = Sections::new(narrow, true, true, BAND_HEIGHT, compact);
            let hidden = Sections::new(narrow, false, true, BAND_HEIGHT, compact);
            assert_eq!(shown.plot.y - hidden.plot.y, TOOLBAR_HEIGHT + GAP);
            let inline_shown = Sections::new(wide, true, true, BAND_HEIGHT, compact);
            let inline_hidden = Sections::new(wide, false, true, BAND_HEIGHT, compact);
            assert_eq!(inline_shown.plot, inline_hidden.plot);
            assert_eq!(inline_shown.plot.y, hidden.plot.y);
            assert_eq!(inline_shown.bands.y, shown.bands.y);
            assert_eq!(inline_shown.bands.height, shown.bands.height);
        }
    }

    #[test]
    fn inline_heading_row_releases_space_without_moving_the_band_panel() {
        let sections = Sections::new(Size::new(1600.0, 764.0), true, true, BAND_HEIGHT, false);
        let stacked = sections.with_band_headings(BandHeadings {
            inline: false,
            link_width: 48.0,
        });
        let inline = sections.with_band_headings(BandHeadings {
            inline: true,
            link_width: 48.0,
        });
        assert_eq!(stacked.bands, inline.bands);
        assert_eq!(stacked.band_row, 47.0);
        assert_eq!(inline.band_row, 50.0);
        for resolved in [stacked, inline] {
            assert!(resolved.band_row >= SLIDER_LABEL_HEIGHT + SLIDER_HEIGHT);
        }
    }

    #[test]
    fn worst_case_values_and_headings_fit_the_minimum_editor_without_font_compression() {
        {
            let mut system = iced_baseview::advanced::graphics::text::font_system()
                .write()
                .expect("font system");
            for bytes in [ROBOTO, ROBOTO_SEMIBOLD, ROBOTO_BOLD, ROBOTO_MONO] {
                system.load_font(bytes.into());
            }
        }
        let width = text_width;
        for open in [false, true] {
            let sections = Sections::with_visibility(
                Size::new(minimum_width(open), MIN_SIZE.1),
                Visibility {
                    full_band_open: open,
                    ..Visibility::default()
                },
                MIN_BAND_HEIGHT,
            );
            let required = 3.0_f32.mul_add(CHANNEL_SIZE.width + CHANNEL_GAP, width("Mid", TEXT, LABEL_SIZE));
            assert!(required <= BAND_INSET.mul_add(-2.0, sections.strip_width));
            assert!(CHANNEL_SIZE.height + SLIDER_HEIGHT <= sections.band_row);
        }
        assert!(width("ImageControl", BOLD, TITLE_SIZE) <= 112.0);
        for value in ["-60.0 dB", "12.0 dB", "-inf dB", "100%", "100L", "2.00"] {
            assert!(width(value, MONO, VALUE_SIZE) <= VALUE_WIDTH - 8.0, "{value}");
        }
        let link_width = CHECKBOX_SIZE + 6.0 + width("Link", TEXT, BAND_LINK_SIZE);
        for name in BAND_NAMES {
            assert!(
                width(name, SEMIBOLD, BAND_TITLE_SIZE) + BAND_SOLO_SIZE + 6.0 + link_width <= 160.0,
                "{name}"
            );
        }
        assert!(width("Link", TEXT, BAND_LINK_SIZE) > width("Link", TEXT, LABEL_SIZE));
        const {
            assert!(BAND_SOLO_SIZE > 20.0);
        }
        assert!(width("100 Hz to 20.0 kHz", TEXT, LABEL_SIZE) <= 160.0);
    }

    #[test]
    fn band_heading_breakpoint_uses_all_four_real_labels_and_the_rendered_em_sizes() {
        {
            let mut system = iced_baseview::advanced::graphics::text::font_system()
                .write()
                .expect("font system");
            for bytes in [ROBOTO, ROBOTO_SEMIBOLD] {
                system.load_font(bytes.into());
            }
        }
        let ranges = [
            "Below 100 Hz",
            "100 Hz to 500 Hz",
            "500 Hz to 5.00 kHz",
            "Above 5.00 kHz",
        ]
        .map(str::to_owned);
        let link_width = CHECKBOX_SIZE + BAND_HEADING_GAP + text_width("Link", TEXT, BAND_LINK_SIZE);
        let required = BAND_NAMES
            .iter()
            .zip(&ranges)
            .map(|(name, range)| {
                BAND_INSET.mul_add(
                    2.0,
                    BAND_HEADING_GAP.mul_add(
                        3.0,
                        text_width(name, SEMIBOLD, BAND_TITLE_SIZE)
                            + text_width(range, TEXT, LABEL_SIZE)
                            + BAND_SOLO_SIZE
                            + link_width,
                    ),
                )
            })
            .fold(0.0_f32, f32::max);
        assert!(!BandHeadings::new(required - 1.0, &ranges).inline);
        assert!(BandHeadings::new(required, &ranges).inline);
        assert_eq!(BandHeadings::new(required, &ranges).link_width, link_width);
        assert!(!BandHeadings::new(180.0, &ranges).inline);
        assert!(BandHeadings::new(400.0, &ranges).inline);

        let short = ["Below 20 Hz", "20 Hz to 30 Hz", "30 Hz to 40 Hz", "Above 40 Hz"].map(str::to_owned);
        let changed = [
            "Below 100 Hz",
            "100 Hz to 1.00 kHz",
            "1.00 kHz to 10.0 kHz",
            "Above 10.0 kHz",
        ]
        .map(str::to_owned);
        assert!(BandHeadings::new(required, &short).inline);
        assert!(!BandHeadings::new(required, &changed).inline);
    }
}
