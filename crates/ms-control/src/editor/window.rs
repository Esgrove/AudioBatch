//! Size of the editor window, which follows the band count and the open scope.
//!
//! The user resizes only the width of the controls.
//! The height belongs to the band count, and the open scope adds a fixed width,
//! so opening and closing it leaves the controls as wide as they were.

use iced::Size;
use iced_baseview as iced;
use plugin_shared_framework::{EditorBinding, EditorDimensions, EditorGeometry, EditorLimits, LogicalSize};

use super::layout::{SCOPE_GAP, content_height, scope_side};
use crate::editor_preferences::{MAXIMUM_CONTROLS_WIDTH, MINIMUM_CONTROLS_WIDTH};
use crate::params::{Parameters, strip_parameters};

/// Largest difference between two widths that count as the same,
/// because a window has whole native units and its content often has not.
const SAME_WIDTH: f64 = 1.0;

/// Parts of the layout that decide the size of the window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowLayout {
    /// Number of bands.
    pub band_count: usize,
    /// Whether the scope is open.
    pub scope_open: bool,
}

/// Keeps the window at the size of its layout.
pub struct WindowFollower {
    /// Layout that the window was last given the size of.
    layout: WindowLayout,
    /// Accepted content size that was last looked at.
    seen: LogicalSize,
    /// Whether the window may have another size than its layout, because a project was restored.
    restored: bool,
}

impl WindowLayout {
    /// Returns the layout that the parameters and the saved editor choices ask for.
    pub fn of(parameters: &Parameters) -> Self {
        Self {
            band_count: strip_parameters(&parameters.values()).band_count,
            scope_open: parameters.editor.snapshot().scope.shown,
        }
    }

    /// Returns the content size with controls of a width.
    pub fn size(self, controls_width: f64) -> LogicalSize {
        LogicalSize {
            width: controls_width + self.scope_width(),
            height: f64::from(content_height(self.band_count)),
        }
    }

    /// Returns the limits of the window, which fix its height.
    pub fn limits(self) -> EditorLimits {
        let dimensions = |controls_width| {
            let size = self.size(controls_width);
            EditorDimensions {
                width: size.width as u32,
                height: size.height as u32,
            }
        };
        EditorLimits {
            minimum: dimensions(MINIMUM_CONTROLS_WIDTH),
            maximum: dimensions(MAXIMUM_CONTROLS_WIDTH),
        }
    }

    /// Returns the width that the open scope adds to the controls.
    fn scope_width(self) -> f64 {
        if self.scope_open {
            f64::from(scope_side(self.band_count) + SCOPE_GAP)
        } else {
            0.0
        }
    }
}

impl WindowFollower {
    /// Starts with a window that has the size of its layout.
    pub fn new(layout: WindowLayout, geometry: &EditorGeometry) -> Self {
        Self {
            layout,
            seen: geometry.snapshot(),
            restored: false,
        }
    }

    /// Checks the size of the window with the next [`Self::follow`], because a restored project replaced the saved one.
    /// The restored size is not one that the user chose for this window.
    pub fn restore(&mut self, geometry: &EditorGeometry) {
        self.restored = true;
        self.seen = geometry.snapshot();
    }

    /// Returns the width of the controls after the user resized the window, or nothing while it has the saved one.
    pub fn resized_controls(&mut self, geometry: &EditorGeometry, saved: f64) -> Option<f64> {
        let size = geometry.snapshot();
        if size == self.seen {
            return None;
        }
        self.seen = size;
        let is_same = (size.width - self.layout.size(saved).width).abs() < SAME_WIDTH;
        (!is_same)
            .then(|| (size.width - self.layout.scope_width()).clamp(MINIMUM_CONTROLS_WIDTH, MAXIMUM_CONTROLS_WIDTH))
    }

    /// Gives the window the size of a layout, and returns whether the scope could open or close as asked.
    ///
    /// The host decides about its window.
    /// When it declines another width, the scope has to stay as it is.
    /// When it declines another height, the window shows a part of the bands.
    pub fn follow(
        &mut self,
        layout: WindowLayout,
        controls_width: f64,
        window: Size,
        geometry: &EditorGeometry,
        binding: &dyn EditorBinding,
    ) -> bool {
        if layout == self.layout && !self.restored {
            return true;
        }
        self.restored = false;
        let earlier = std::mem::replace(&mut self.layout, layout);
        let earlier_limits = geometry.limits();
        geometry.set_limits(layout.limits());
        let size = layout.size(controls_width);
        let fits = [
            size.width - f64::from(window.width),
            size.height - f64::from(window.height),
        ]
        .into_iter()
        .all(|difference| difference.abs() < SAME_WIDTH);
        if fits || binding.request_exact_resize(size) || layout.scope_open == earlier.scope_open {
            return true;
        }
        geometry.set_limits(earlier_limits);
        self.layout = earlier;
        false
    }
}

/// Gives the window of a new editor its size and limits before the host asks for them.
pub fn prepare(parameters: &Parameters, geometry: &EditorGeometry) {
    let layout = WindowLayout::of(parameters);
    geometry.set_limits(layout.limits());
    geometry.publish(layout.size(parameters.editor.snapshot().controls_width));
}
