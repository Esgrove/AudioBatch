//! Logical editor size and scale of an instance, independent of processing, native windows, and the editor feature.
//!
//! Sizes are those of the content at a scale of 100 percent.
//! A native window is the content multiplied by the editor scale and, on Windows, by the display scale.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use arc_swap::ArcSwap;
use serde::{Deserialize, Serialize};

/// Whole logical editor dimensions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EditorDimensions {
    /// Horizontal extent.
    pub width: u32,
    /// Vertical extent.
    pub height: u32,
}

/// Editor sizes that a plugin fixes for every instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EditorSizes {
    /// Size of a new instance and of a saved state without one.
    pub default: EditorDimensions,
    /// Smallest usable size.
    pub minimum: EditorDimensions,
    /// Largest size before the conversion to native units.
    pub maximum: EditorDimensions,
}

/// Smallest and largest content of an editor in its present layout, inside the sizes that its plugin fixes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EditorLimits {
    /// Smallest usable size.
    pub minimum: EditorDimensions,
    /// Largest useful size. A dimension equal to the smallest one cannot be resized.
    pub maximum: EditorDimensions,
}

/// Detached logical geometry retains fractional Windows dimensions without repeated rounding.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LogicalSize {
    /// Width in macOS points or DPI-independent Windows units.
    pub width: f64,
    /// Height in macOS points or DPI-independent Windows units.
    pub height: f64,
}

/// Limits of a native editor window, in macOS points or Windows physical pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeBounds {
    /// Smallest width and height.
    pub minimum: (i32, i32),
    /// Largest width and height.
    pub maximum: (i32, i32),
}

/// Size and scale of an instance's editor, shared only by UI and non-audio state callbacks.
/// Snapshots are coherent and never require GUI ownership or dispatch.
pub struct EditorGeometry {
    /// Sizes of the plugin, which hold for every layout and every published size.
    sizes: &'static EditorSizes,
    /// Limits of the present layout, which bound the native window.
    limits: ArcSwap<EditorLimits>,
    /// Last host-accepted logical dimensions.
    size: ArcSwap<LogicalSize>,
    /// Percentage of the chosen editor scale.
    scale: AtomicU32,
}

/// Scale of every control of an editor, a user choice on top of the display scale.
/// It serializes as its whole percentage, and an unknown percentage loads as 100 percent.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "u32", into = "u32")]
pub enum EditorScale {
    /// Unscaled content.
    #[default]
    Percent100,
    /// Content enlarged by a quarter.
    Percent125,
    /// Content enlarged by half.
    Percent150,
    /// Content at twice its size.
    Percent200,
}

impl EditorDimensions {
    /// Moves both dimensions to the nearest ones inside the sizes of a plugin.
    fn clamped(self, sizes: &EditorSizes) -> Self {
        Self {
            width: self.width.clamp(sizes.minimum.width, sizes.maximum.width),
            height: self.height.clamp(sizes.minimum.height, sizes.maximum.height),
        }
    }
}

impl EditorSizes {
    /// Returns the limits that hold for every layout of the plugin.
    #[must_use]
    pub const fn limits(&self) -> EditorLimits {
        EditorLimits {
            minimum: self.minimum,
            maximum: self.maximum,
        }
    }
}

impl EditorLimits {
    /// Converts the limits into native units, rounded like a single size.
    #[must_use]
    pub fn native_bounds(&self, scale: f64) -> NativeBounds {
        NativeBounds {
            minimum: LogicalSize::from(self.minimum).native(scale),
            maximum: LogicalSize::from(self.maximum).native(scale),
        }
    }
}

impl LogicalSize {
    /// Checks the entire detached pair before state publication or native conversion.
    #[must_use]
    pub fn is_within(self, sizes: &EditorSizes) -> bool {
        self.width.is_finite()
            && self.height.is_finite()
            && (f64::from(sizes.minimum.width)..=f64::from(sizes.maximum.width)).contains(&self.width)
            && (f64::from(sizes.minimum.height)..=f64::from(sizes.maximum.height)).contains(&self.height)
    }

    /// Converts once into native host units. macOS callers supply one regardless of backing scale.
    #[must_use]
    pub fn native(self, scale: f64) -> (i32, i32) {
        (
            (self.width * scale).round() as i32,
            (self.height * scale).round() as i32,
        )
    }

    /// Converts an already validated native acknowledgement, preserving exact logical geometry on repeated echoes.
    #[must_use]
    pub fn acknowledged(self, width: i32, height: i32, scale: f64, limits: &EditorLimits) -> Self {
        if self.native(scale) == (width, height) {
            return self;
        }
        Self {
            width: f64::from(width) / scale,
            height: f64::from(height) / scale,
        }
        .clamped(limits)
    }

    /// Moves both dimensions to the nearest ones inside the limits of a layout.
    #[must_use]
    pub fn clamped(self, limits: &EditorLimits) -> Self {
        Self {
            width: self
                .width
                .clamp(f64::from(limits.minimum.width), f64::from(limits.maximum.width)),
            height: self
                .height
                .clamp(f64::from(limits.minimum.height), f64::from(limits.maximum.height)),
        }
    }
}

impl From<EditorDimensions> for LogicalSize {
    fn from(dimensions: EditorDimensions) -> Self {
        Self {
            width: f64::from(dimensions.width),
            height: f64::from(dimensions.height),
        }
    }
}

impl NativeBounds {
    /// Reports whether a native size lies within the limits.
    ///
    /// One native unit outside them is accepted,
    /// because a limit that was rounded at one scale can round the other way at the next one.
    #[must_use]
    pub fn accepts(&self, width: i32, height: i32) -> bool {
        (self.minimum.0.saturating_sub(1)..=self.maximum.0.saturating_add(1)).contains(&width)
            && (self.minimum.1.saturating_sub(1)..=self.maximum.1.saturating_add(1)).contains(&height)
    }
}

impl EditorGeometry {
    /// Starts at the plugin's default size, unscaled.
    #[must_use]
    pub fn new(sizes: &'static EditorSizes) -> Self {
        Self {
            sizes,
            limits: ArcSwap::from_pointee(sizes.limits()),
            size: ArcSwap::from_pointee(sizes.default.into()),
            scale: AtomicU32::new(EditorScale::default().percent()),
        }
    }

    /// Returns the sizes of the plugin.
    #[must_use]
    pub const fn sizes(&self) -> &'static EditorSizes {
        self.sizes
    }

    /// Returns the limits of the present layout, which are those of the plugin until an editor sets others.
    #[must_use]
    pub fn limits(&self) -> EditorLimits {
        **self.limits.load()
    }

    /// Changes the limits of the present layout, moved inside the sizes of the plugin.
    ///
    /// The accepted size stays as it is.
    /// An editor whose layout needs another size sets the limits first, so that the host may accept that size,
    /// and restores the earlier ones when the host declines it.
    pub fn set_limits(&self, limits: EditorLimits) {
        self.limits.store(Arc::new(EditorLimits {
            minimum: limits.minimum.clamped(self.sizes),
            maximum: limits.maximum.clamped(self.sizes),
        }));
    }

    /// Copies both dimensions from one immutable non-audio snapshot, without touching GUI ownership or dispatch.
    #[must_use]
    pub fn snapshot(&self) -> LogicalSize {
        **self.size.load()
    }

    /// Returns the chosen editor scale.
    #[must_use]
    pub fn scale(&self) -> EditorScale {
        self.scale.load(Ordering::Relaxed).into()
    }

    /// Stores the chosen editor scale. An open editor follows it with a resize request that keeps its content size.
    pub fn set_scale(&self, scale: EditorScale) {
        self.scale.store(scale.percent(), Ordering::Relaxed);
    }

    /// Returns the factor from content units to native units at a display scale, which is one on macOS.
    #[must_use]
    pub fn native_factor(&self, display_scale: f64) -> f64 {
        display_scale * self.scale().factor()
    }

    /// Returns the native window size of the current content at a display scale.
    #[must_use]
    pub fn native_size(&self, display_scale: f64) -> (i32, i32) {
        self.snapshot().native(self.native_factor(display_scale))
    }

    /// Returns the limits of the native window at a display scale in the present layout.
    #[must_use]
    pub fn native_bounds(&self, display_scale: f64) -> NativeBounds {
        self.limits().native_bounds(self.native_factor(display_scale))
    }

    /// Stores the content size of a native window that the host accepted.
    pub fn acknowledge(&self, width: i32, height: i32, display_scale: f64) {
        self.publish(
            self.snapshot()
                .acknowledged(width, height, self.native_factor(display_scale), &self.limits()),
        );
    }

    /// Publishes a complete validated pair without resizing or waiting for any native window.
    /// Invalid input leaves the last accepted dimensions untouched, including in release builds.
    pub fn publish(&self, size: LogicalSize) {
        if size.is_within(self.sizes) {
            self.size.store(Arc::new(size));
        }
    }
}

impl EditorScale {
    /// Every choice, from the smallest.
    pub const ALL: [Self; 4] = [Self::Percent100, Self::Percent125, Self::Percent150, Self::Percent200];

    /// Largest factor of any choice.
    pub const MAXIMUM_FACTOR: f64 = 2.0;

    /// Returns the whole percentage of the unscaled size.
    #[must_use]
    pub const fn percent(self) -> u32 {
        match self {
            Self::Percent100 => 100,
            Self::Percent125 => 125,
            Self::Percent150 => 150,
            Self::Percent200 => 200,
        }
    }

    /// Returns the factor from content units to window units, such as 1.25 for 125 percent.
    #[must_use]
    pub const fn factor(self) -> f64 {
        match self {
            Self::Percent100 => 1.0,
            Self::Percent125 => 1.25,
            Self::Percent150 => 1.5,
            Self::Percent200 => Self::MAXIMUM_FACTOR,
        }
    }
}

impl From<u32> for EditorScale {
    /// Returns the choice of a percentage, and the unscaled size for any other number,
    /// so a state from a newer or damaged editor still opens at a supported scale.
    fn from(percent: u32) -> Self {
        Self::ALL
            .into_iter()
            .find(|scale| scale.percent() == percent)
            .unwrap_or_default()
    }
}

impl From<EditorScale> for u32 {
    fn from(scale: EditorScale) -> Self {
        scale.percent()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_plugin::EDITOR_SIZES;

    /// Default size of the test plugin.
    fn default_size() -> LogicalSize {
        EDITOR_SIZES.default.into()
    }

    #[test]
    fn native_acknowledgement_and_repeated_dpi_echoes_do_not_drift() {
        let initial = default_size().acknowledged(1501, 1201, 1.5, &EDITOR_SIZES.limits());
        assert!(initial.is_within(&EDITOR_SIZES));
        assert_eq!(initial.native(1.5), (1501, 1201));
        let mut remembered = initial;
        for _ in 0..32 {
            for scale in [1.0, 1.25, 1.5, 2.0, 8.0] {
                let (width, height) = remembered.native(scale);
                remembered = remembered.acknowledged(width, height, scale, &EDITOR_SIZES.limits());
                assert_eq!(remembered, initial);
            }
        }
    }

    /// Every scale keeps the content size, multiplies the native window, and accepts its own limits.
    #[test]
    fn the_editor_scale_multiplies_the_window_and_keeps_the_content() {
        let geometry = EditorGeometry::new(&EDITOR_SIZES);
        assert_eq!(geometry.scale(), EditorScale::Percent100);
        for scale in EditorScale::ALL {
            geometry.set_scale(scale);
            assert_eq!(geometry.scale(), scale);
            assert_eq!(geometry.snapshot(), default_size());
            for display in [1.0, 1.25, 1.5, 2.0] {
                let (width, height) = geometry.native_size(display);
                let factor = f64::from(scale.percent()) / 100.0 * display;
                assert_eq!(width, (default_size().width * factor).round() as i32);
                geometry.acknowledge(width, height, display);
                assert_eq!(geometry.snapshot(), default_size());
                let bounds = geometry.native_bounds(display);
                assert!(bounds.accepts(width, height));
                assert!(bounds.accepts(bounds.minimum.0, bounds.maximum.1));
                assert!(!bounds.accepts(bounds.minimum.0 - 2, height));
                assert!(!bounds.accepts(width, bounds.maximum.1 + 2));
            }
        }
    }

    /// A window at its smallest size stays acceptable when only the scale changes, whichever way each limit rounds.
    #[test]
    fn the_smallest_window_survives_every_change_of_scale() {
        static ODD_SIZES: EditorSizes = EditorSizes {
            default: EDITOR_SIZES.default,
            minimum: EditorDimensions {
                width: 741,
                height: 467,
            },
            maximum: EDITOR_SIZES.maximum,
        };
        for display in [1.0, 1.25, 1.5, 1.75, 2.0] {
            for before in EditorScale::ALL {
                let bounds = ODD_SIZES.limits().native_bounds(before.factor() * display);
                for after in EditorScale::ALL {
                    let resized = |length: i32| {
                        let logical = f64::from(length) / (before.factor() * display);
                        (logical * after.factor() * display).round() as i32
                    };
                    assert!(
                        ODD_SIZES
                            .limits()
                            .native_bounds(after.factor() * display)
                            .accepts(resized(bounds.minimum.0), resized(bounds.minimum.1)),
                        "{display} {before:?} {after:?}"
                    );
                }
            }
        }
    }

    /// Limits of a layout with a fixed height bound the window and its accepted size, and never leave the plugin's.
    #[test]
    fn a_layout_narrows_the_limits_of_the_window() {
        let geometry = EditorGeometry::new(&EDITOR_SIZES);
        assert_eq!(geometry.limits(), EDITOR_SIZES.limits());
        let dimensions = |width, height| EditorDimensions { width, height };
        let layout = EditorLimits {
            minimum: dimensions(900, 800),
            maximum: dimensions(1100, 800),
        };
        geometry.set_limits(layout);
        assert_eq!(geometry.limits(), layout);
        assert_eq!(geometry.snapshot(), default_size());
        let bounds = geometry.native_bounds(2.0);
        assert_eq!((bounds.minimum, bounds.maximum), ((1800, 1600), (2200, 1600)));
        // A scale at which the fixed height has a fraction still accepts its rounded window and keeps the height exact.
        let (width, height) = LogicalSize::from(layout.minimum).native(1.249);
        assert!(geometry.native_bounds(1.249).accepts(width, height));
        geometry.acknowledge(width, height, 1.249);
        assert_eq!(geometry.snapshot(), layout.minimum.into());
        geometry.set_limits(EditorLimits {
            minimum: dimensions(0, 0),
            maximum: dimensions(u32::MAX, u32::MAX),
        });
        assert_eq!(geometry.limits(), EDITOR_SIZES.limits());
    }

    #[test]
    fn scales_serialize_as_percentages_and_unknown_ones_load_unscaled() {
        for scale in EditorScale::ALL {
            let document = serde_json::to_string(&scale).expect("scale");
            assert_eq!(document, scale.percent().to_string());
            assert_eq!(serde_json::from_str::<EditorScale>(&document).expect("scale"), scale);
            assert!(scale.factor() <= EditorScale::MAXIMUM_FACTOR);
        }
        for document in ["0", "110", "4000000000"] {
            assert_eq!(
                serde_json::from_str::<EditorScale>(document).expect("number"),
                EditorScale::Percent100
            );
        }
        assert!(serde_json::from_str::<EditorScale>("\"150\"").is_err());
    }

    #[test]
    fn rounded_native_minimum_retains_valid_logical_geometry() {
        let size = default_size().acknowledged(950, 749, 1.249, &EDITOR_SIZES.limits());
        assert!(size.is_within(&EDITOR_SIZES));
        assert_eq!(size.native(1.249), (950, 749));
    }

    #[test]
    fn concurrent_snapshots_never_tear_and_instances_remain_independent() {
        let geometry = std::sync::Arc::new(EditorGeometry::new(&EDITOR_SIZES));
        let other = EditorGeometry::new(&EDITOR_SIZES);
        let resized = LogicalSize {
            width: 1200.0,
            height: 900.0,
        };
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..128 {
                    geometry.publish(resized);
                    geometry.publish(default_size());
                }
            });
            for _ in 0..128 {
                let size = geometry.snapshot();
                assert!(size == resized || size == default_size());
            }
        });
        assert_eq!(other.snapshot(), default_size());
    }

    #[test]
    fn invalid_size_publication_preserves_exact_fractional_dimensions() {
        let geometry = EditorGeometry::new(&EDITOR_SIZES);
        let retained = LogicalSize {
            width: 1500.125,
            height: 1100.0625,
        };
        geometry.publish(retained);
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, 4096.0_f64.next_up()] {
            geometry.publish(LogicalSize {
                width: invalid,
                ..retained
            });
            assert_eq!(geometry.snapshot(), retained);
            geometry.publish(LogicalSize {
                height: invalid,
                ..retained
            });
            assert_eq!(geometry.snapshot(), retained);
        }
    }
}
