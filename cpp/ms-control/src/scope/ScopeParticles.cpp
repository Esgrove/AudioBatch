/// Implements the particles of the Lissajous and Polar sample displays:
/// their places in the viewport, their weights, the connected trace, and the particle limit.

#include "scope/ScopeParticles.h"

#include "plugin-shared/ui/particles/Particle.h"
#include "scope/ScopeColours.h"
#include "scope/ScopeProjection.h"
#include "scope/ScopeSettings.h"

#include <juce_core/juce_core.h>

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <span>

namespace esgrove::ms_control
{
using plugin_shared::Particle;

namespace
{
/// Largest number of particles that the connected trace adds along one segment.
constexpr double MAX_ADDED_PARTICLES {8.0};
/// Length of a segment, after the gain, for each particle that the connected trace adds.
constexpr double SEGMENT_SPACING {0.01 * static_cast<double>(SCOPE_PLOT_RADIUS)};

/// Returns how many particles draw the segment from one sample to the next in the connected trace.
/// The projections rotate the plane, so the length of a segment is that of the channel differences.
std::size_t connectedCount(const ColouredSample& from, const ColouredSample& next, const float gain)
{
    const double length = std::hypot(
        static_cast<double>(next.left) - static_cast<double>(from.left),
        static_cast<double>(next.right) - static_cast<double>(from.right)
    );
    // fmin ignores a NaN, so the conversion is always defined.
    const double added
        = std::fmin(std::floor(length * static_cast<double>(gain) / SEGMENT_SPACING), MAX_ADDED_PARTICLES);
    return 1 + static_cast<std::size_t>(std::max(added, 0.0));
}
}  // namespace

/// Centres a display's own rectangle in the viewport at the largest size that fits:
/// a square around the origin for Lissajous, and for the polar displays a half disc twice as wide as high,
/// whose origin is at the middle of its bottom edge.
ScopeFit fitScopeDisplay(const ScopeViewport& viewport, const ScopeDisplay display) noexcept
{
    const bool halfDisc = display != ScopeDisplay::lissajous;
    // Lengths are in shares of the plot height until the horizontal ones are divided by the plot aspect.
    const auto aspect = static_cast<double>(viewport.plotAspect);
    const double width = static_cast<double>(viewport.width) * aspect;
    const auto height = static_cast<double>(viewport.height);
    const double radius = halfDisc ? std::min(width * 0.5, height) : std::min(width, height) * 0.5;
    return {
        .originX = static_cast<float>(static_cast<double>(viewport.x) + width / aspect * 0.5),
        .originY = static_cast<float>(static_cast<double>(viewport.y) + height * 0.5 + (halfDisc ? radius * 0.5 : 0.0)),
        .radius = radius,
    };
}

/// Returns the size of a display in its pane relative to one that fills the plot of the reference height.
/// The sprites of the particles keep their size, so the same particles lie four times as densely in half the size.
double scopeSizeRatio(const ScopeViewport& viewport, const ScopeDisplay display) noexcept
{
    const double radius = fitScopeDisplay(viewport, display).radius * static_cast<double>(viewport.plotHeight);
    return radius / (static_cast<double>(REFERENCE_PLOT_HEIGHT) * 0.5);
}

/// Starts with the level colours and no signal. The sample rate is that of the samples and must be positive.
ScopeParticleBuilder::ScopeParticleBuilder(const double sampleRate) :
    colouring(sampleRate),
    sampleWeight(SCOPE_PARTICLE_WEIGHT_PER_SECOND / sampleRate)
{}

/// Returns the particles of the next block of the signal. Both channels must have the same length.
/// The result is valid until the next call.
/// Each sample's weight is the audio time it covers, which its particles share,
/// so brightness does not depend on the sample rate or on how often the display takes a block.
/// It also grows with the area of the display, so brightness does not depend on the size of the pane.
/// A block that would draw more than MAX_SCOPE_PARTICLES particles draws evenly spaced samples of it,
/// with their weight raised to stand for the others.
/// Non-finite samples draw nothing and break the trace.
std::span<const Particle> ScopeParticleBuilder::build(
    const std::span<const float> left,
    const std::span<const float> right,
    const ScopeDrawing& drawing
)
{
    jassert(left.size() == right.size());
    jassert(drawing.display == ScopeDisplay::lissajous || drawing.display == ScopeDisplay::polarSample);
    collectSegments(left, right, drawing);
    particles.clear();

    const std::size_t sampleCount = segments.size() / bandCount;
    std::size_t total {0};
    std::size_t largestSample {0};
    for (std::size_t first = 0; first < segments.size(); first += bandCount) {
        std::size_t count {0};
        for (std::size_t band = 0; band < bandCount; ++band) {
            count += segments[first + band].particleCount;
        }
        total += count;
        largestSample = std::max(largestSample, count);
    }
    if (sampleCount == 0) {
        return particles;
    }
    // Assuming that every kept sample is the largest one keeps the total within the limit.
    const std::size_t keptCount = total > MAX_SCOPE_PARTICLES ? MAX_SCOPE_PARTICLES / largestSample : sampleCount;
    const double sizeRatio = scopeSizeRatio(drawing.viewport, drawing.display);
    const double weight = sampleWeight * drawing.weight * sizeRatio * sizeRatio * static_cast<double>(sampleCount)
        / static_cast<double>(keptCount);
    for (std::size_t kept = 0; kept < keptCount; ++kept) {
        const std::size_t first = kept * sampleCount / keptCount * bandCount;
        for (std::size_t band = 0; band < bandCount; ++band) {
            appendParticles(segments[first + band], drawing, weight);
        }
    }
    return particles;
}

/// Selects the scheme of the following samples. A new scheme starts a new trace,
/// and selecting the current one changes nothing.
void ScopeParticleBuilder::setColours(const ScopeColours newColours) noexcept
{
    if (colours == newColours) {
        return;
    }
    colours = newColours;
    bandCount = newColours == ScopeColours::frequency ? SCOPE_BAND_COUNT : 1;
    connected = false;
    colouring.setColours(newColours);
}

/// Appends the particles of one segment, which share the weight of its sample.
/// The display's own rectangle, square for Lissajous and twice as wide as high for Polar sample,
/// sits in the viewport as `fitScopeDisplay` places it.
/// Each particle projects its own place between the two samples,
/// so the Polar sample trace folds at the bottom edge instead of crossing the half disc.
/// Particles whose centre lies outside the viewport are dropped.
void ScopeParticleBuilder::appendParticles(
    const ScopeSegment& segment,
    const ScopeDrawing& drawing,
    const double weight
)
{
    const ScopeViewport& viewport = drawing.viewport;
    const bool polar = drawing.display == ScopeDisplay::polarSample;
    const auto aspect = static_cast<double>(viewport.plotAspect);
    const ScopeFit fit = fitScopeDisplay(viewport, drawing.display);
    const double scale = fit.radius / static_cast<double>(SCOPE_PLOT_RADIUS) * static_cast<double>(drawing.gain);

    const double share = weight / static_cast<double>(segment.particleCount);
    const auto particleWeight = static_cast<float>(share);
    for (std::size_t step = 1; step <= segment.particleCount; ++step) {
        const float position = static_cast<float>(step) / static_cast<float>(segment.particleCount);
        const float leftValue = std::lerp(segment.fromLeft, segment.sample.left, position);
        const float rightValue = std::lerp(segment.fromRight, segment.sample.right, position);
        const auto point = polar ? projectPolarSample(leftValue, rightValue) : projectLissajous(leftValue, rightValue);
        if (!point.has_value()) {
            continue;
        }
        // Adding in float keeps a sample that reaches the edge of the display on the edge instead of just outside it.
        const float x = fit.originX + static_cast<float>(static_cast<double>(point->x) * scale / aspect);
        const float y = fit.originY - static_cast<float>(static_cast<double>(point->y) * scale);
        // Written so that a NaN coordinate is outside.
        const bool inside = x >= viewport.x && x <= viewport.x + viewport.width && y >= viewport.y
            && y <= viewport.y + viewport.height;
        if (!inside) {
            continue;
        }
        particles.push_back({
            .x = x,
            .y = y,
            .red = segment.sample.colour.red * particleWeight,
            .green = segment.sample.colour.green * particleWeight,
            .blue = segment.sample.colour.blue * particleWeight,
            .size = SCOPE_PARTICLE_SIZE,
        });
    }
}

/// Colours every sample of the block, so the colours and the trace also follow the samples that the limit drops.
void ScopeParticleBuilder::collectSegments(
    const std::span<const float> left,
    const std::span<const float> right,
    const ScopeDrawing& drawing
)
{
    segments.clear();
    for (std::size_t index = 0; index < left.size(); ++index) {
        const auto samples = colouring.process(left[index], right[index]);
        if (samples.empty()) {
            connected = false;
            continue;
        }
        for (std::size_t band = 0; band < samples.size(); ++band) {
            const ColouredSample& sample = samples[band];
            const ColouredSample& from = connected ? previous[band] : sample;
            segments.push_back({
                .sample = sample,
                .fromLeft = from.left,
                .fromRight = from.right,
                .particleCount
                = drawing.trace == ScopeTrace::connected ? connectedCount(from, sample, drawing.gain) : 1,
            });
            previous[band] = sample;
        }
        connected = true;
    }
}
}  // namespace esgrove::ms_control
