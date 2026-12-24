//! Places the plot and the position profile inside the spectrogram section.

use iced_baseview::{Padding, Rectangle};
use image_control_dsp::FrequencyScale;

use super::layout::PLOT_INSETS;
use super::plot_overlay::{label_size, maximized_position_label_bounds};

/// Inset of a maximized plot on every side.
const MAXIMIZED_INSET: f32 = 2.0;
/// Width of the position profile on the mel axis.
const MEL_PROFILE_WIDTH: f32 = 56.0;
/// Highest frequency that the position profile covers on the logarithmic axis.
/// The profile starts at the left end of the axis, and overlaps the lowest analyzed content a little.
const PROFILE_MAX_FREQUENCY: f64 = 24.0;

/// View choices that decide where the plot sits, shared by the particles, the guides, and the pointer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct PlotLayout {
    /// The plot reaches close to the panel edges and holds its axis labels.
    pub(super) maximized: bool,
}

impl PlotLayout {
    /// Returns the space between the section and the plot.
    pub(super) const fn padding(self) -> Padding {
        if self.maximized {
            Padding::new(MAXIMIZED_INSET)
        } else {
            Padding {
                top: PLOT_INSETS[0],
                right: PLOT_INSETS[1],
                bottom: PLOT_INSETS[2],
                left: PLOT_INSETS[3],
            }
        }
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

    /// Returns the place of the position profile over the left end of the plot, or nothing without room for it.
    /// On the logarithmic axis it covers the lowest frequencies, up to `PROFILE_MAX_FREQUENCY`.
    /// The mel axis has hardly any room there, so the profile covers a fixed width.
    pub(super) fn profile(self, section: Rectangle, scale: FrequencyScale) -> Option<Rectangle> {
        let plot = self.plot(section);
        let width = match scale {
            FrequencyScale::Logarithmic => scale.normalized(PROFILE_MAX_FREQUENCY) as f32 * plot.width,
            FrequencyScale::Mel => MEL_PROFILE_WIDTH.min(plot.width),
        };
        (width > 0.0 && plot.height > 0.0).then_some(Rectangle { width, ..plot })
    }

    /// Returns where the level labels of the position profile end above the bottom of the plot.
    /// The maximized plot has the R label in its lower left corner.
    pub(super) fn profile_label_bottom(self, section: Rectangle) -> f32 {
        let plot = self.plot(section);
        let bottom = plot.y + plot.height;
        if self.maximized {
            maximized_position_label_bounds(bottom, plot, label_size("R")).map_or(bottom, |label| label.y)
        } else {
            bottom
        }
    }
}

#[cfg(test)]
mod tests {
    use iced_baseview::{Point, Size};

    use super::*;

    /// The profile covers the left end of the plot at its full height: 16 to 24 Hz, or 56 units on mel.
    #[test]
    fn the_profile_lies_over_the_left_end_of_the_plot() {
        let section = Rectangle::new(Point::new(8.0, 40.0), Size::new(932.0, 340.0));
        for maximized in [false, true] {
            let layout = PlotLayout { maximized };
            let plot = layout.plot(section);
            let lowest = plot.width * 1.5_f32.ln() / 1250.0_f32.ln();
            for (scale, width) in [(FrequencyScale::Logarithmic, lowest), (FrequencyScale::Mel, 56.0)] {
                let profile = layout.profile(section, scale).expect("room for the profile");
                assert_eq!((profile.x, profile.y, profile.height), (plot.x, plot.y, plot.height));
                assert!((profile.width - width).abs() < 1.0e-3, "{scale:?}");
            }
        }
        let narrow = Rectangle::with_size(Size::new(20.0, 340.0));
        for scale in [FrequencyScale::Logarithmic, FrequencyScale::Mel] {
            assert_eq!(PlotLayout::default().profile(narrow, scale), None);
        }
    }
}
