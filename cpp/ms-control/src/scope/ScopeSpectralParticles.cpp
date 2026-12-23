/// Implements the particles of the Polar level and Position histogram displays:
/// the direction or stereo position of every analyzed bin, its level over the meter range, and its colour.

#include "scope/ScopeSpectralParticles.h"

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/ui/gl/Particle.h"
#include "plugin-shared/ui/gl/ParticleColours.h"
#include "plugin-shared/ui/MeterRange.h"
#include "scope/ScopeColours.h"
#include "scope/ScopeParticles.h"
#include "scope/ScopeSettings.h"

#include <juce_core/juce_core.h>

#include <algorithm>
#include <cmath>
#include <numbers>
#include <span>
#include <vector>

namespace esgrove::ms_control
{
using plugin_shared::LinearColour;
using plugin_shared::Particle;
using plugin_shared::SpectralPoint;

namespace
{
/// Level difference of a tenfold power, in dB.
constexpr float DECIBELS_PER_POWER_DECADE {10.0F};
/// Largest channel balance of a bin that counts as centred, a level difference of about 0.001 dB,
/// which covers the rounding of the transform for channels of equal level.
constexpr float CENTRED_BALANCE {1.0e-4F};
/// Angle of the horizontal from the vertical, in radians.
constexpr double HORIZONTAL_ANGLE {std::numbers::pi * 0.5};

/// Returns the colour of a bin from the property that the scheme shows.
/// The level colour is that of a sine in one channel with the bin's power.
LinearColour binColour(const SpectralPoint& point, const ScopeColours colours)
{
    switch (colours) {
        case ScopeColours::level:
            break;
        case ScopeColours::frequency:
            return scopeFrequencyColour(static_cast<double>(point.frequency));
        case ScopeColours::phase:
            return plugin_shared::phaseColour(point.coherence);
    }
    return scopeLevelColour(std::sqrt(point.level));
}

/// Appends one particle with a colour and weight.
/// Its place is within the viewport up to rounding, which the clamp removes.
void appendParticle(
    std::vector<Particle>& particles,
    const ScopeViewport& viewport,
    const float x,
    const float y,
    const LinearColour& colour,
    const float weight
)
{
    particles.push_back({
        .x = std::clamp(x, viewport.x, viewport.x + viewport.width),
        .y = std::clamp(y, viewport.y, viewport.y + viewport.height),
        .red = colour.red * weight,
        .green = colour.green * weight,
        .blue = colour.blue * weight,
        .size = SCOPE_PARTICLE_SIZE,
    });
}
}  // namespace

/// Appends the particles of one analyzed frame, whose hop is `frameSeconds` of audio,
/// so several displays can draw from one analysis into one buffer.
/// A bin's level over the meter range is the radius of Polar level and the height of Position histogram.
/// Bins below the range draw nothing, and bins above it sit at the edge.
///
/// Polar level is a half disc fitted to the viewport.
/// With balance b and coherence c, a bin's angle from the vertical, positive to the left,
/// is atan2(b, c * sqrt(1 - b²)) / 2.
/// That puts mono on the vertical, a single channel on its 45 degree line,
/// and anti-phase content on the horizontal, as Polar sample does.
/// A centred anti-phase bin points both ways, so it draws half its weight on each side.
///
/// Position histogram fills the viewport, with full left at its left edge.
void appendSpectralParticles(
    const std::span<const SpectralPoint> points,
    const double frameSeconds,
    const ScopeSpectralDrawing& drawing,
    std::vector<Particle>& particles
)
{
    jassert(drawing.display == ScopeDisplay::polarLevel || drawing.display == ScopeDisplay::positionHistogram);
    const bool polar = drawing.display == ScopeDisplay::polarLevel;
    const ScopeViewport& viewport = drawing.viewport;
    const ScopeFit fit = fitScopeDisplay(viewport, drawing.display);
    const auto bottom = static_cast<float>(drawing.meterRange.minDb);
    // The bins draw separate dots rather than a dense cloud, so their brightness follows the size and not the area.
    const auto weight = static_cast<float>(
        SCOPE_BIN_WEIGHT_PER_SECOND * drawing.weight * scopeSizeRatio(viewport, drawing.display) * frameSeconds
    );

    for (const auto& point : points) {
        const float decibels = DECIBELS_PER_POWER_DECADE * std::log10(point.level);
        if (decibels < bottom) {
            continue;
        }
        const float proportion = plugin_shared::peakMeterProportion(decibels, drawing.meterRange);
        const LinearColour colour = binColour(point, drawing.colours);
        if (!polar) {
            const float x = viewport.x + viewport.width * ((1.0F - point.position) * 0.5F);
            const float y = viewport.y + viewport.height * (1.0F - proportion);
            appendParticle(particles, viewport, x, y, colour, weight);
            continue;
        }

        const double radius = fit.radius * static_cast<double>(proportion);
        const auto appendAt = [&](const double angle, const float share) {
            const float x
                = fit.originX - static_cast<float>(radius * std::sin(angle) / static_cast<double>(viewport.plotAspect));
            const float y = fit.originY - static_cast<float>(radius * std::cos(angle));
            appendParticle(particles, viewport, x, y, colour, share);
        };
        if (point.coherence < 0.0F && std::abs(point.balance) <= CENTRED_BALANCE) {
            appendAt(HORIZONTAL_ANGLE, weight * 0.5F);
            appendAt(-HORIZONTAL_ANGLE, weight * 0.5F);
            continue;
        }
        const auto balance = static_cast<double>(point.balance);
        const double inPhase = static_cast<double>(point.coherence) * std::sqrt(std::max(0.0, 1.0 - balance * balance));
        appendAt(std::atan2(balance, inPhase) * 0.5, weight);
    }
}
}  // namespace esgrove::ms_control
