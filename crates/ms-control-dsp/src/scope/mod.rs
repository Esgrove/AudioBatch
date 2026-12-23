//! Analysis of the final output for the stereo scope, which knows nothing about its window or renderer.
//!
//! [`ScopeAnalysis`] reads the queue of the processor on the editor's thread
//! and turns it into plain particles, a histogram of positions, and a history of readings.
//! The parts it consists of are public, so an editor can draw matching guides, labels, and legends.

mod analysis;
mod colors;
mod gain;
mod histogram;
mod history;
mod moments;
mod particles;
mod projection;
mod spectral_particles;

use serde::{Deserialize, Serialize};

pub use analysis::{ScopeAnalysis, ScopePane, ScopeSettings};
pub use colors::{
    ColoredSample, DEFAULT_ALERT_COLOR, SCOPE_BAND_COUNT, ScopeColoring, ScopeColors, frequency_color, level_color,
    linear_from_srgb, phase_color,
};
pub use gain::{ScopeGain, ScopeGainChoice};
pub use histogram::{HISTOGRAM_BIN_COUNT, HistogramBin, ScopeHistogram};
pub use history::{
    DEFAULT_HISTORY_SECONDS, HISTORY_BUCKET_SECONDS, HISTORY_SPAN_CHOICES, HistoryBin, HistoryBucket, HistoryRange,
    HistoryReadings, ScopeHistory, spectral_center_frequency,
};
pub use particles::{
    MAX_SCOPE_PARTICLES, SCOPE_PARTICLE_WEIGHT_PER_SECOND, ScopeDrawing, ScopeParticle, ScopeParticleBuilder,
    ScopeTrace,
};
pub use projection::{
    SCOPE_PLOT_RADIUS, ScopeFit, ScopePoint, ScopeViewport, fit_scope_display, project_lissajous, project_polar_sample,
};
pub use spectral_particles::{
    LevelRange, SCOPE_BIN_WEIGHT_PER_SECOND, ScopeSpectralDrawing, append_spectral_particles,
};

/// What one plot of the scope shows.
///
/// Lissajous, Polar sample, and the Mid/Side history follow the samples over time.
/// Polar level and the Position histogram show the analyzed frequency bins.
/// The history and the histogram are lines, and the other displays consist of particles.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ScopeDisplay {
    /// The samples in the plane of both channels, with Mid upwards.
    #[default]
    Lissajous,
    /// The samples with both polarities folded into the upper half disc.
    PolarSample,
    /// The direction of every frequency bin with its level as the distance from the origin.
    PolarLevel,
    /// The peaks of Mid and Side and the correlation over time.
    MidSideHistory,
    /// The averaged level at every stereo position.
    PositionHistogram,
}

impl ScopeDisplay {
    /// Every display in the order in which an editor offers them.
    pub const ALL: [Self; 5] = [
        Self::Lissajous,
        Self::PolarSample,
        Self::PolarLevel,
        Self::MidSideHistory,
        Self::PositionHistogram,
    ];

    /// Returns whether the display consists of particles.
    #[must_use]
    pub const fn draws_particles(self) -> bool {
        matches!(self, Self::Lissajous | Self::PolarSample | Self::PolarLevel)
    }

    /// Returns whether the display draws the samples themselves.
    #[must_use]
    pub const fn shows_samples(self) -> bool {
        matches!(self, Self::Lissajous | Self::PolarSample)
    }

    /// Returns whether the display shows analyzed frequency bins.
    #[must_use]
    pub const fn shows_spectrum(self) -> bool {
        matches!(self, Self::PolarLevel | Self::PositionHistogram)
    }
}

/// Returns the weight of one new sample in an exponential average with a time constant in seconds.
fn exponential_weight(sample_rate: f64, seconds: f64) -> f64 {
    -(-1.0 / (sample_rate * seconds)).exp_m1()
}
