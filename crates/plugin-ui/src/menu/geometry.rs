//! Bounds of the panels and rows of a context menu inside the editor window.

use iced::{Point, Rectangle, Size};
use iced_baseview as iced;

use super::MenuItem;
use crate::theme;

/// Height of a command, submenu, or title row.
const ROW_HEIGHT: f32 = 24.0;
/// Height of a separator row.
const SEPARATOR_HEIGHT: f32 = 9.0;
/// Space above the first and below the last row.
const PANEL_PADDING: f32 = 4.0;
/// Narrowest panel.
const MIN_PANEL_WIDTH: f32 = 128.0;
/// Overlap of a submenu with the panel that opened it, so the pointer never leaves both between them.
const SUBMENU_OVERLAP: f32 = 2.0;

/// Width before the text of a row, which holds its check mark.
pub(super) const CHECK_WIDTH: f32 = 26.0;
/// Width after the text of a row, which holds the arrow of a submenu.
pub(super) const ARROW_WIDTH: f32 = 24.0;

/// Placed panel of a menu with the places of its rows.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Panel {
    /// Bounds in the window. A panel that is taller than the window scrolls inside them.
    pub bounds: Rectangle,
    /// Places of the rows in their order.
    rows: Vec<Row>,
    /// Height of the content with its padding.
    content_height: f32,
}

/// Vertical place of one row inside the content of its panel.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    /// Distance from the start of the content.
    top: f32,
    /// Height of the row.
    height: f32,
}

impl Panel {
    /// Places the first panel with its corner at the anchor.
    /// It opens to the left of the anchor or moves up where the window is too small.
    pub fn first<Message>(items: &[MenuItem<Message>], anchor: Point, window: Size) -> Self {
        let panel = Self::measured(items, window);
        let width = panel.bounds.width;
        let x = if anchor.x + width > window.width {
            anchor.x - width
        } else {
            anchor.x
        };
        panel.placed(Point::new(x, anchor.y), window)
    }

    /// Places the panel of a submenu beside its row, on the other side where the window is too small.
    pub fn submenu<Message>(items: &[MenuItem<Message>], row: Rectangle, window: Size) -> Self {
        let panel = Self::measured(items, window);
        let right = row.x + row.width - SUBMENU_OVERLAP;
        let left = row.x - panel.bounds.width + SUBMENU_OVERLAP;
        let x = if right + panel.bounds.width > window.width && left >= 0.0 {
            left
        } else {
            right
        };
        panel.placed(Point::new(x, row.y - PANEL_PADDING), window)
    }

    /// Measures the rows and the size of a panel that no window side cuts.
    fn measured<Message>(items: &[MenuItem<Message>], window: Size) -> Self {
        let mut top = PANEL_PADDING;
        let mut text_width = 0.0_f32;
        let rows = items
            .iter()
            .map(|item| {
                let height = match item {
                    MenuItem::Separator => SEPARATOR_HEIGHT,
                    MenuItem::Title(label) => {
                        text_width = text_width.max(theme::text_width(label, theme::SEMIBOLD, theme::LABEL_SIZE));
                        ROW_HEIGHT
                    }
                    MenuItem::Action { label, .. } | MenuItem::Submenu { label, .. } => {
                        text_width = text_width.max(theme::text_width(label, theme::TEXT, theme::LABEL_SIZE));
                        ROW_HEIGHT
                    }
                };
                let row = Row { top, height };
                top += height;
                row
            })
            .collect();
        let content_height = top + PANEL_PADDING;
        let width = (CHECK_WIDTH + text_width + ARROW_WIDTH).max(MIN_PANEL_WIDTH);
        Self {
            bounds: Rectangle::with_size(Size::new(width.min(window.width), content_height.min(window.height))),
            rows,
            content_height,
        }
    }

    /// Returns the bounds of a row in the window for a scroll distance.
    pub fn row(&self, index: usize, scroll: f32) -> Option<Rectangle> {
        self.rows.get(index).map(|row| Rectangle {
            x: self.bounds.x,
            y: self.bounds.y + row.top - scroll,
            width: self.bounds.width,
            height: row.height,
        })
    }

    /// Returns the row under a position of the window for a scroll distance.
    pub fn row_at(&self, position: Point, scroll: f32) -> Option<usize> {
        if !self.bounds.contains(position) {
            return None;
        }
        (0..self.rows.len()).find(|&index| self.row(index, scroll).is_some_and(|row| row.contains(position)))
    }

    /// Limits a scroll distance to the part of the content that does not fit.
    pub fn limited_scroll(&self, scroll: f32) -> f32 {
        scroll.min(self.content_height - self.bounds.height).max(0.0)
    }

    /// Returns the scroll distance closest to the current one that shows a whole row.
    pub fn revealing_scroll(&self, index: usize, scroll: f32) -> f32 {
        self.rows.get(index).map_or(scroll, |row| {
            let lowest = row.top + row.height + PANEL_PADDING - self.bounds.height;
            self.limited_scroll(scroll.max(lowest).min(row.top - PANEL_PADDING))
        })
    }

    /// Moves the panel to a position, or as close to it as the window allows, on whole pixels.
    fn placed(mut self, position: Point, window: Size) -> Self {
        self.bounds.x = position.x.min(window.width - self.bounds.width).max(0.0).round();
        self.bounds.y = position.y.min(window.height - self.bounds.height).max(0.0).round();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a panel's worth of commands.
    fn actions(count: usize) -> Vec<MenuItem<usize>> {
        (0..count)
            .map(|index| MenuItem::action(format!("Command {index}"), index))
            .collect()
    }

    /// Wherever a menu opens, both of its panels stay inside the window.
    #[test]
    fn panels_stay_inside_the_window() {
        let window = Size::new(700.0, 500.0);
        for x in [0.0, 350.0, 699.0] {
            for y in [0.0, 250.0, 499.0] {
                let first = Panel::first(&actions(6), Point::new(x, y), window);
                let row = first.row(3, 0.0).expect("row");
                for panel in [&first, &Panel::submenu(&actions(8), row, window)] {
                    let bounds = panel.bounds;
                    assert!(bounds.x >= 0.0 && bounds.x + bounds.width <= window.width, "{bounds:?}");
                    assert!(
                        bounds.y >= 0.0 && bounds.y + bounds.height <= window.height,
                        "{bounds:?}"
                    );
                }
            }
        }
    }

    /// A submenu near the right edge opens on the left side, where it covers its own row as little as on the right.
    #[test]
    fn a_submenu_opens_on_the_side_with_room() {
        let window = Size::new(400.0, 300.0);
        let row = |x| Rectangle::new(Point::new(x, 50.0), Size::new(140.0, ROW_HEIGHT));
        let right = Panel::submenu(&actions(2), row(0.0), window);
        assert_eq!(right.bounds.position(), Point::new(138.0, 46.0));
        let left = Panel::submenu(&actions(2), row(250.0), window);
        assert!(left.bounds.x + left.bounds.width <= 250.0 + SUBMENU_OVERLAP);
    }

    /// The position of every row finds the same row, also after scrolling a menu that is taller than the window.
    #[test]
    fn a_tall_menu_scrolls_to_every_row() {
        let panel = Panel::first(&actions(30), Point::ORIGIN, Size::new(300.0, 200.0));
        assert!((panel.bounds.height - 200.0).abs() < f32::EPSILON);
        let mut scroll = 0.0;
        for index in (0..30).chain((0..30).rev()) {
            scroll = panel.revealing_scroll(index, scroll);
            let row = panel.row(index, scroll).expect("row");
            assert!(row.y >= panel.bounds.y && row.y + row.height <= panel.bounds.y + panel.bounds.height);
            assert_eq!(panel.row_at(row.center(), scroll), Some(index));
        }
        assert!(panel.limited_scroll(1.0e6) < 30.0 * ROW_HEIGHT);
        assert!(panel.limited_scroll(-5.0).abs() < f32::EPSILON);
    }
}
