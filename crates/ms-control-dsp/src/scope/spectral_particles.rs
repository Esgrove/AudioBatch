//! Particles of the Polar level and Position histogram displays, one or two for each analyzed frequency bin.

use std::f64::consts::FRAC_PI_2;

use plugin_shared_dsp::SpectralPoint;

use super::ScopeDisplay;
use super::colors::{DEFAULT_ALERT_COLOR, ScopeColors, frequency_color, level_color, phase_color};
use super::particles::ScopeParticle;
use super::projection::{ScopeViewport, fit_scope_display};

/// Weight of the particle of one analyzed bin per second of audio, before the color.
///
/// Every bin above the bottom of the level range draws one particle, thousands in each frame,
/// so each weighs far less than the samples of one second together do in a sample display.
pub const SCOPE_BIN_WEIGHT_PER_SECOND: f64 = 1.25;

/// Largest channel balance of a bin that counts as centered, a level difference of about 0.001 dB,
/// which covers the rounding of the transform for channels of equal level.
const CENTERED_BALANCE: f32 = 1.0e-4;

/// The levels at the two ends of the meters and of the level displays in dBFS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelRange {
    /// Level at the bottom or the center.
    pub minimum_decibels: f32,
    /// Level at the top or the edge.
    pub maximum_decibels: f32,
}

/// How and where the bins are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScopeSpectralDrawing {
    /// The rectangle that receives the particles.
    pub viewport: ScopeViewport,
    /// Position histogram, or otherwise Polar level.
    pub display: ScopeDisplay,
    /// The property of a bin that colors its particle.
    pub colors: ScopeColors,
    /// Color of the loudest bins in linear light.
    pub alert_color: [f32; 3],
    /// The levels at the two ends of the radius or the height.
    pub level_range: LevelRange,
    /// Factor of the particle weights, 1 for the default persistence.
    pub weight: f64,
}

impl Default for LevelRange {
    /// Covers the levels from -48 to 6 dBFS, as the meters of a new editor do.
    fn default() -> Self {
        Self {
            minimum_decibels: -48.0,
            maximum_decibels: 6.0,
        }
    }
}

impl LevelRange {
    /// Returns where a level in dBFS lies in the range, from 0 at the bottom to 1 at the top.
    #[must_use]
    pub fn proportion(self, decibels: f32) -> f32 {
        ((decibels - self.minimum_decibels) / (self.maximum_decibels - self.minimum_decibels)).clamp(0.0, 1.0)
    }
}

impl Default for ScopeSpectralDrawing {
    /// Draws Polar level over the whole of a square plot in the level colors.
    fn default() -> Self {
        Self {
            viewport: ScopeViewport::default(),
            display: ScopeDisplay::PolarLevel,
            colors: ScopeColors::default(),
            alert_color: DEFAULT_ALERT_COLOR,
            level_range: LevelRange::default(),
            weight: 1.0,
        }
    }
}

/// Appends the particles of one analyzed frame, whose hop is `frame_seconds` of audio.
///
/// A bin's level in the range is the radius of Polar level and the height of the Position histogram.
/// Bins below the range draw nothing, and bins above it sit at the edge.
///
/// Polar level is a half disc fitted to the viewport.
/// With balance `b` and coherence `c`, a bin's angle from the vertical, positive to the left,
/// is `atan2(b, c * sqrt(1 - b * b)) / 2`.
/// That puts mono on the vertical, a single channel on its 45 degree line,
/// and anti-phase content on the horizontal, as Polar sample does.
/// A centered anti-phase bin points both ways, so it draws half its weight on each side.
///
/// The Position histogram fills the viewport, with full left at its left edge.
pub fn append_spectral_particles(
    points: &[SpectralPoint],
    frame_seconds: f64,
    drawing: &ScopeSpectralDrawing,
    particles: &mut Vec<ScopeParticle>,
) {
    let viewport = &drawing.viewport;
    let fit = fit_scope_display(viewport, drawing.display);
    // The bins draw separate dots rather than a dense cloud, so their brightness follows the size and not the area.
    let scale = drawing.weight * viewport.size_ratio(drawing.display);
    let weight = (SCOPE_BIN_WEIGHT_PER_SECOND * scale * frame_seconds) as f32;
    for point in points {
        let decibels = 10.0 * point.power().log10();
        if decibels < drawing.level_range.minimum_decibels {
            continue;
        }
        let proportion = drawing.level_range.proportion(decibels);
        let color = bin_color(point, drawing);
        // The place is within the viewport up to rounding, which the clamp removes.
        let mut append = |position, weight: f32| {
            particles.push(ScopeParticle {
                position: viewport.clamped(position),
                color: color.map(|channel| channel * weight),
            });
        };
        if drawing.display == ScopeDisplay::PositionHistogram {
            let position = [
                viewport.width.mul_add(point.position(), viewport.x),
                viewport.height.mul_add(1.0 - proportion, viewport.y),
            ];
            append(position, weight);
            continue;
        }
        let radius = fit.radius * f64::from(proportion);
        let place = |angle: f64| {
            let (sine, cosine) = angle.sin_cos();
            [
                fit.origin_x - (radius * sine / f64::from(viewport.plot_aspect)) as f32,
                fit.origin_y - (radius * cosine) as f32,
            ]
        };
        let coherence = f64::from(point.coherence());
        let balance = f64::from(point.balance());
        if coherence < 0.0 && point.balance().abs() <= CENTERED_BALANCE {
            append(place(FRAC_PI_2), weight * 0.5);
            append(place(-FRAC_PI_2), weight * 0.5);
        } else {
            let in_phase = coherence * balance.mul_add(-balance, 1.0).max(0.0).sqrt();
            append(place(balance.atan2(in_phase) * 0.5), weight);
        }
    }
}

/// Returns the color of a bin from the property that the scheme shows.
/// The level color is that of a sine in one channel with the bin's power.
fn bin_color(point: &SpectralPoint, drawing: &ScopeSpectralDrawing) -> [f32; 3] {
    match drawing.colors {
        ScopeColors::Level => level_color(point.power().sqrt(), drawing.alert_color),
        ScopeColors::Frequency => frequency_color(point.frequency()),
        ScopeColors::Phase => phase_color(point.coherence()),
    }
}
