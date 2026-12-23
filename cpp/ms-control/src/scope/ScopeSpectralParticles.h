/// Declares appendSpectralParticles,
/// which turns the frequency bins of one analyzed frame into the particles of the Polar level
/// and Position histogram displays inside a viewport of the plot.

#pragma once

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/ui/gl/Particle.h"
#include "plugin-shared/ui/MeterRange.h"
#include "scope/ScopeParticles.h"
#include "scope/ScopeSettings.h"

#include <span>
#include <vector>

namespace esgrove::ms_control
{
/// Weight of the particle of one analyzed bin per second of audio, before the colour.
/// Every bin above the bottom of the meter range draws one particle, thousands in each frame,
/// so each weighs far less than the samples of one second together do in a sample display.
constexpr double SCOPE_BIN_WEIGHT_PER_SECOND {1.25};

/// How and where `appendSpectralParticles` draws the bins.
struct ScopeSpectralDrawing final {
    /// The rectangle that receives the particles.
    ScopeViewport viewport {};
    /// Either `polarLevel` or `positionHistogram`.
    ScopeDisplay display {ScopeDisplay::polarLevel};
    /// The property of a bin that colours its particle.
    ScopeColours colours {ScopeColours::level};
    /// The levels at the two ends of the radius or the height, the editor's meter range.
    plugin_shared::MeterRange meterRange {};
    /// Factor of the particle weights, 1 for the default persistence.
    double weight {1.0};
};

void appendSpectralParticles(
    std::span<const plugin_shared::SpectralPoint> points,
    double frameSeconds,
    const ScopeSpectralDrawing& drawing,
    std::vector<plugin_shared::Particle>& particles
);
}  // namespace esgrove::ms_control
