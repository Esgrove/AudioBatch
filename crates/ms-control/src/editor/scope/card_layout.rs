//! Places of the controls and the plot in the scope card, and of the quadrants in the plot, without any widget.

use iced::{Point, Rectangle};
use iced_baseview as iced;

use super::super::layout::rectangle;
use crate::editor_preferences::SCOPE_QUADRANT_COUNT;

/// Space between the edge of the card and its contents.
const PADDING: f32 = 8.0;
/// Height of the title row.
const TITLE_HEIGHT: f32 = 24.0;
/// Gap between the title row and the plot.
const TITLE_GAP: f32 = 6.0;
/// Width of a button that steps to another display.
const STEP_WIDTH: f32 = 22.0;
/// Width of the button of the grid.
const GRID_WIDTH: f32 = 24.0;
/// Width of the buttons of the colors and the rendering, which fits "Frequency" and "Particles".
const CYCLE_WIDTH: f32 = 74.0;
/// Gap between the controls of the title row.
const CONTROL_GAP: f32 = 4.0;
/// Number of quadrants in a row of the grid.
const GRID_COLUMNS: usize = 2;

/// Places of the controls and the plot in the scope card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScopeCardLayout {
    /// The whole card.
    pub card: Rectangle,
    /// Button of the display before the current one.
    pub previous: Rectangle,
    /// Button with the name of the display, which takes the width that the other controls leave.
    pub display: Rectangle,
    /// Button of the display after the current one.
    pub next: Rectangle,
    /// Button of the grid.
    pub grid: Rectangle,
    /// Button of the colors.
    pub colors: Rectangle,
    /// Button of the rendering.
    pub rendering: Rectangle,
    /// Plot below the title row.
    pub plot: Rectangle,
}

impl ScopeCardLayout {
    /// Places the title row above the plot, which takes the rest of the card.
    #[must_use]
    pub fn new(card: Rectangle) -> Self {
        let content = card.shrink(PADDING);
        let button = |right: f32, width: f32| rectangle(right - width, content.y, width, TITLE_HEIGHT);
        let rendering = button(content.x + content.width, CYCLE_WIDTH);
        let colors = button(rendering.x - CONTROL_GAP, CYCLE_WIDTH);
        let grid = button(colors.x - CONTROL_GAP, GRID_WIDTH);
        let next = button(grid.x - CONTROL_GAP, STEP_WIDTH);
        let previous = button(content.x + STEP_WIDTH, STEP_WIDTH);
        let display = button(next.x, next.x - content.x - STEP_WIDTH);
        let title = TITLE_HEIGHT + TITLE_GAP;
        Self {
            card,
            previous,
            display,
            next,
            grid,
            colors,
            rendering,
            plot: rectangle(content.x, content.y + title, content.width, content.height - title),
        }
    }
}

/// Returns the quadrant of the grid at a position, counted from the top left to the bottom right.
#[must_use]
pub fn quadrant_at(plot: Rectangle, position: Point) -> usize {
    let column = usize::from(position.x >= plot.center_x());
    let row = usize::from(position.y >= plot.center_y());
    column + row * GRID_COLUMNS
}

/// Returns the place of a quadrant of the grid in a plot.
#[must_use]
pub fn quadrant_area(plot: Rectangle, quadrant: usize) -> Rectangle {
    let quadrant = quadrant.min(SCOPE_QUADRANT_COUNT - 1);
    let (width, height) = (plot.width * 0.5, plot.height * 0.5);
    rectangle(
        ((quadrant % GRID_COLUMNS) as f32).mul_add(width, plot.x),
        ((quadrant / GRID_COLUMNS) as f32).mul_add(height, plot.y),
        width,
        height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Positions of the smallest card, added up by hand from the C++ constants.
    #[test]
    fn the_title_row_stands_above_the_plot() {
        let layout = ScopeCardLayout::new(rectangle(100.0, 50.0, 358.0, 358.0));
        assert_eq!(layout.previous, rectangle(108.0, 58.0, 22.0, 24.0));
        assert_eq!(layout.display, rectangle(130.0, 58.0, 114.0, 24.0));
        assert_eq!(layout.next, rectangle(244.0, 58.0, 22.0, 24.0));
        assert_eq!(layout.grid, rectangle(270.0, 58.0, 24.0, 24.0));
        assert_eq!(layout.colors, rectangle(298.0, 58.0, 74.0, 24.0));
        assert_eq!(layout.rendering, rectangle(376.0, 58.0, 74.0, 24.0));
        assert_eq!(layout.plot, rectangle(108.0, 88.0, 342.0, 312.0));
    }

    /// The quadrants cover the plot, and a press finds the one below it.
    #[test]
    fn a_press_finds_its_quadrant() {
        let plot = rectangle(10.0, 20.0, 300.0, 200.0);
        let areas: [Rectangle; SCOPE_QUADRANT_COUNT] = std::array::from_fn(|quadrant| quadrant_area(plot, quadrant));
        assert_eq!(
            areas,
            [
                rectangle(10.0, 20.0, 150.0, 100.0),
                rectangle(160.0, 20.0, 150.0, 100.0),
                rectangle(10.0, 120.0, 150.0, 100.0),
                rectangle(160.0, 120.0, 150.0, 100.0),
            ]
        );
        for (quadrant, area) in areas.into_iter().enumerate() {
            assert_eq!(quadrant_at(plot, area.position()), quadrant);
            assert_eq!(quadrant_at(plot, area.center()), quadrant);
        }
    }
}
