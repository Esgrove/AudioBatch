/// Declares appendSpectralParticles,
/// which turns the frequency bins of one analyzed frame into the particles of the Polar level
/// and Position histogram displays inside a viewport of the plot.

#pragma once

#include "scope/ScopeParticles.h"
#include "scope/ScopeSettings.h"
#include "shared/analysis/SpatialAnalyzer.h"
#include "shared/ui/gl/Particle.h"
#include "shared/ui/MeterRange.h"

#include <span>
#include <vector>

namespace esgrove::ms_control
{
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
};

void appendSpectralParticles(
    std::span<const plugin_shared::SpectralPoint> points,
    double frameSeconds,
    const ScopeSpectralDrawing& drawing,
    std::vector<plugin_shared::Particle>& particles
);
}  // namespace esgrove::ms_control
