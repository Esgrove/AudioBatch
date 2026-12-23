//! Logical editor size of an instance, independent of processing, native windows, and the editor feature.

use std::sync::Arc;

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

/// Detached logical geometry retains fractional Windows dimensions without repeated rounding.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LogicalSize {
    /// Width in macOS points or DPI-independent Windows units.
    pub width: f64,
    /// Height in macOS points or DPI-independent Windows units.
    pub height: f64,
}

/// Size of an instance's editor, shared only by UI and non-audio state callbacks.
/// Snapshots are coherent and never require GUI ownership or dispatch.
pub struct EditorGeometry {
    /// Limits that every published size satisfies.
    sizes: &'static EditorSizes,
    /// Last host-accepted logical dimensions.
    size: ArcSwap<LogicalSize>,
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
    pub fn acknowledged(self, width: i32, height: i32, scale: f64, sizes: &EditorSizes) -> Self {
        if self.native(scale) == (width, height) {
            return self;
        }
        Self {
            width: (f64::from(width) / scale).clamp(f64::from(sizes.minimum.width), f64::from(sizes.maximum.width)),
            height: (f64::from(height) / scale).clamp(f64::from(sizes.minimum.height), f64::from(sizes.maximum.height)),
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

impl EditorGeometry {
    /// Starts at the plugin's default size.
    #[must_use]
    pub fn new(sizes: &'static EditorSizes) -> Self {
        Self {
            sizes,
            size: ArcSwap::from_pointee(sizes.default.into()),
        }
    }

    /// Returns the limits of the plugin.
    #[must_use]
    pub const fn sizes(&self) -> &'static EditorSizes {
        self.sizes
    }

    /// Copies both dimensions from one immutable non-audio snapshot, without touching GUI ownership or dispatch.
    #[must_use]
    pub fn snapshot(&self) -> LogicalSize {
        **self.size.load()
    }

    /// Publishes a complete validated pair without resizing or waiting for any native window.
    /// Invalid input leaves the last accepted dimensions untouched, including in release builds.
    pub fn publish(&self, size: LogicalSize) {
        if size.is_within(self.sizes) {
            self.size.store(Arc::new(size));
        }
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
        let initial = default_size().acknowledged(1501, 1201, 1.5, &EDITOR_SIZES);
        assert!(initial.is_within(&EDITOR_SIZES));
        assert_eq!(initial.native(1.5), (1501, 1201));
        let mut remembered = initial;
        for _ in 0..32 {
            for scale in [1.0, 1.25, 1.5, 2.0, 8.0] {
                let (width, height) = remembered.native(scale);
                remembered = remembered.acknowledged(width, height, scale, &EDITOR_SIZES);
                assert_eq!(remembered, initial);
            }
        }
    }

    #[test]
    fn rounded_native_minimum_retains_valid_logical_geometry() {
        let size = default_size().acknowledged(950, 749, 1.249, &EDITOR_SIZES);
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
