//! Places the plot and the position profile inside the spectrogram section.

use iced_baseview::{Padding, Rectangle, Size};

use super::layout::PLOT_INSETS;

/// Inset of a maximized plot on every side.
const MAXIMIZED_INSET: f32 = 2.0;
/// Width that the position profile takes from the right of the plot, including its gap.
const PROFILE_WIDTH: f32 = 48.0;
/// Gap between the plot and the position profile.
const PROFILE_GAP: f32 = 2.0;

/// View choices that decide where the plot sits, shared by the particles, the guides, and the pointer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct PlotLayout {
    /// The plot reaches close to the panel edges and holds its axis labels.
    pub(super) maximized: bool,
    /// The position profile narrows the plot.
    pub(super) profile: bool,
}

impl PlotLayout {
    /// Returns the space between the section and the plot.
    pub(super) const fn padding(self) -> Padding {
        let mut padding = if self.maximized {
            Padding::new(MAXIMIZED_INSET)
        } else {
            Padding {
                top: PLOT_INSETS[0],
                right: PLOT_INSETS[1],
                bottom: PLOT_INSETS[2],
                left: PLOT_INSETS[3],
            }
        };
        if self.profile {
            padding.right += PROFILE_WIDTH;
        }
        padding
    }

    /// Returns the plot inside its section.
    pub(super) fn plot(self, section: Rectangle) -> Rectangle {
        let padding = self.padding();
        Rectangle {
            x: section.x + padding.left,
            y: section.y + padding.top,
            width: (section.width - padding.left - padding.right).max(0.0),
            height: (section.height - padding.top - padding.bottom).max(0.0),
        }
    }

    /// Returns the strip of the position profile beside the plot, at the same height,
    /// or nothing while the profile is off or has no room.
    pub(super) fn profile(self, section: Rectangle) -> Option<Rectangle> {
        let plot = self.plot(section);
        (self.profile && plot.width > 0.0 && plot.height > 0.0).then(|| {
            Rectangle::new(
                iced_baseview::Point::new(plot.x + plot.width + PROFILE_GAP, plot.y),
                Size::new(PROFILE_WIDTH - PROFILE_GAP, plot.height),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use iced_baseview::Point;

    use super::*;

    /// The profile takes 48 units from the right of the plot in both layouts and leaves its other edges alone.
    #[test]
    fn the_profile_narrows_only_the_right_of_the_plot() {
        let section = Rectangle::new(Point::new(8.0, 40.0), Size::new(932.0, 340.0));
        for maximized in [false, true] {
            let without = PlotLayout {
                maximized,
                profile: false,
            };
            let with = PlotLayout {
                maximized,
                profile: true,
            };
            let (wide, plot) = (without.plot(section), with.plot(section));
            assert_eq!(without.profile(section), None);
            assert_eq!((plot.x, plot.y, plot.height), (wide.x, wide.y, wide.height));
            assert!((wide.width - plot.width - 48.0).abs() < 1.0e-3);
            let strip = with.profile(section).expect("room for the strip");
            assert_eq!((strip.y, strip.height), (plot.y, plot.height));
            assert!((strip.x - plot.x - plot.width - 2.0).abs() < 1.0e-3);
            assert!((strip.x + strip.width - wide.x - wide.width).abs() < 1.0e-3);
        }
        let narrow = Rectangle::with_size(Size::new(60.0, 340.0));
        let layout = PlotLayout {
            maximized: false,
            profile: true,
        };
        assert_eq!(layout.profile(narrow), None);
    }
}
