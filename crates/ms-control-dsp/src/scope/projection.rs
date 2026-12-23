//! Projections of stereo samples into the scope plane, and the place of a display inside its viewport.

use std::f64::consts::FRAC_1_SQRT_2;

use super::ScopeDisplay;

/// Distance from the origin to the edge of the plot after the gain.
/// A full-scale mono signal has this distance, so it reaches the edge at 0 dB.
pub const SCOPE_PLOT_RADIUS: f32 = std::f32::consts::SQRT_2;

/// Height in logical units of the square plot that the weights of the particles were chosen in.
const REFERENCE_PLOT_HEIGHT: f32 = 340.0;

/// One sample in the scope plane before the gain.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScopePoint {
    /// Position from left to right, negative when the left channel dominates an in-phase signal.
    pub x: f32,
    /// Position from bottom to top, the in-phase direction.
    pub y: f32,
}

/// The part of the plot that one display draws in, as a rectangle in shares of the plot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScopeViewport {
    /// Left edge, from 0 at the left edge of the plot.
    pub x: f32,
    /// Top edge, from 0 at the top edge of the plot.
    pub y: f32,
    /// Width as a share of the plot width.
    pub width: f32,
    /// Height as a share of the plot height.
    pub height: f32,
    /// Width of the whole plot divided by its height, which a display needs to keep its own shape.
    pub plot_aspect: f32,
    /// Height of the whole plot in logical units, which decides how densely the particles lie.
    pub plot_height: f32,
}

/// Where a display of a fixed shape sits in its viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScopeFit {
    /// Horizontal place of the display's origin as a share of the plot width.
    pub origin_x: f32,
    /// Vertical place of the display's origin as a share of the plot height.
    pub origin_y: f32,
    /// Distance from the origin to the edge of the display as a share of the plot height.
    pub radius: f64,
}

impl Default for ScopeViewport {
    /// Covers a whole square plot.
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            plot_aspect: 1.0,
            plot_height: REFERENCE_PLOT_HEIGHT,
        }
    }
}

impl ScopeViewport {
    /// Returns whether a place in shares of the plot lies inside, which a coordinate that is not a number never does.
    #[must_use]
    pub fn contains(&self, [x, y]: [f32; 2]) -> bool {
        (self.x..=self.x + self.width).contains(&x) && (self.y..=self.y + self.height).contains(&y)
    }

    /// Returns the size of a display in its pane relative to one that fills the plot of the reference height.
    /// The sprites of the particles keep their size, so the same particles lie four times as densely in half the size.
    pub(super) fn size_ratio(&self, display: ScopeDisplay) -> f64 {
        let radius = fit_scope_display(self, display).radius * f64::from(self.plot_height);
        radius / (f64::from(REFERENCE_PLOT_HEIGHT) * 0.5)
    }

    /// Moves a place to the nearest one inside.
    pub(super) const fn clamped(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [
            x.min(self.x + self.width).max(self.x),
            y.min(self.y + self.height).max(self.y),
        ]
    }
}

/// Rotates a sample by 45 degrees around the origin.
///
/// Mono is vertical, a single channel lies on the diagonal of its side, and inverted polarity is horizontal.
/// The distance from the origin is the length of the stereo sample.
///
/// Returns nothing for a sample that is not finite, or so large that its coordinates overflow.
#[must_use]
pub fn project_lissajous(sample: [f32; 2]) -> Option<ScopePoint> {
    let [left, right] = sample.map(f64::from);
    let point = ScopePoint {
        x: ((right - left) * FRAC_1_SQRT_2) as f32,
        y: ((left + right) * FRAC_1_SQRT_2) as f32,
    };
    (point.x.is_finite() && point.y.is_finite()).then_some(point)
}

/// Returns the Lissajous point, reflected through the origin when it lies below it,
/// so both polarities of a signal share one direction in the upper half disc.
#[must_use]
pub fn project_polar_sample(sample: [f32; 2]) -> Option<ScopePoint> {
    project_lissajous(sample).map(|point| {
        if point.y < 0.0 {
            ScopePoint {
                x: -point.x,
                y: -point.y,
            }
        } else {
            point
        }
    })
}

/// Centers a display's own rectangle in the viewport at the largest size that fits.
///
/// That is a square around the origin for Lissajous, and for the other displays a half disc twice as wide as high,
/// whose origin is at the middle of its bottom edge.
#[must_use]
pub fn fit_scope_display(viewport: &ScopeViewport, display: ScopeDisplay) -> ScopeFit {
    // Lengths are in shares of the plot height until the horizontal ones are divided by the plot aspect.
    let aspect = f64::from(viewport.plot_aspect);
    let width = f64::from(viewport.width) * aspect;
    let height = f64::from(viewport.height);
    let half_disc = display != ScopeDisplay::Lissajous;
    let radius = if half_disc {
        (width * 0.5).min(height)
    } else {
        width.min(height) * 0.5
    };
    let origin_below_center = if half_disc { radius * 0.5 } else { 0.0 };
    ScopeFit {
        origin_x: f64::from(viewport.width).mul_add(0.5, f64::from(viewport.x)) as f32,
        origin_y: (height.mul_add(0.5, f64::from(viewport.y)) + origin_below_center) as f32,
        radius,
    }
}
