//! Meters that both plugins draw: the correlation meter with its trend and range,
//! and the Mid and Side peak meters with their scale.
//!
//! The meters read atomic audio publications on native frames, without locks or editor messages.

mod correlation_display;
mod correlation_widget;
mod peak;
mod peak_geometry;
mod peak_widget;

pub use correlation_widget::{CORRELATION_HEIGHT, CorrelationMeter, CorrelationPublication, CorrelationSource};
pub use peak::PeakBallistics;
pub use peak_geometry::{MeterGeometry, peak_scale_bounds};
pub use peak_widget::{MidSidePeaks, PeakFeed, PeakMeterWidget, PeakScale, PeakSignal};
