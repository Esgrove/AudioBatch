/// Implements ScopeHistogram: collecting the power of each analyzed frame by stereo position,
/// its exponential average, and the smoothing over neighbouring positions.

#include "scope/ScopeHistogram.h"

#include "plugin-shared/analysis/SpatialAnalyzer.h"

#include <juce_core/juce_core.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <span>

namespace esgrove::ms_control
{
namespace
{
/// Summed level of the transform bins of a sine whose highest bin reads 1:
/// the noise bandwidth of the Hann window, 1.5 bins, times the twofold zero padding of the analyzer.
constexpr double TONE_BIN_SUM {3.0};
/// Reach of the smoothing to each side, in places.
constexpr std::size_t SMOOTHING_REACH {6};
/// Standard deviation of the smoothing, in places.
constexpr double SMOOTHING_DEVIATION {1.5};

/// Returns the smoothing weights by distance.
/// The weight at the place itself is one, so content at a single position keeps its level.
std::array<double, SMOOTHING_REACH + 1> smoothingWeights()
{
    std::array<double, SMOOTHING_REACH + 1> weights {};
    for (std::size_t distance = 0; distance < weights.size(); ++distance) {
        const double deviations = static_cast<double>(distance) / SMOOTHING_DEVIATION;
        weights.at(distance) = std::exp(-0.5 * deviations * deviations);
    }
    return weights;
}
}  // namespace

/// Returns the averaged content at every place, smoothed over its neighbours into one continuous line.
ScopeHistogramBins ScopeHistogram::getBins() const
{
    static const auto weights = smoothingWeights();
    ScopeHistogramBins bins {};
    for (std::size_t place = 0; place < SCOPE_HISTOGRAM_BINS; ++place) {
        ScopeHistogramSum sum;
        const std::size_t first = place - std::min(place, SMOOTHING_REACH);
        const std::size_t last = std::min(place + SMOOTHING_REACH, SCOPE_HISTOGRAM_BINS - 1);
        for (std::size_t other = first; other <= last; ++other) {
            const double weight = weights.at(other > place ? other - place : place - other);
            sum.power += sums.at(other).power * weight;
            sum.logFrequency += sums.at(other).logFrequency * weight;
            sum.coherence += sums.at(other).coherence * weight;
        }
        if (sum.power > 0.0) {
            bins.at(place) = {
                .level = static_cast<float>(sum.power / TONE_BIN_SUM),
                .frequency = static_cast<float>(std::exp(sum.logFrequency / sum.power)),
                .coherence = static_cast<float>(sum.coherence / sum.power),
            };
        }
    }
    return bins;
}

/// Adds one analyzed frame, whose hop is `frameSeconds` of audio. A silent frame has no points and only fades.
/// Each point is shared between the two places around its position, so a slow pan moves without steps.
void ScopeHistogram::addFrame(const std::span<const plugin_shared::SpectralPoint> points, const double frameSeconds)
{
    decay(frameSeconds);
    const double share = 1.0 - std::exp(-frameSeconds / persistenceSeconds);
    for (const auto& point : points) {
        const double place = (1.0 - static_cast<double>(juce::jlimit(-1.0F, 1.0F, point.position))) * 0.5
            * static_cast<double>(SCOPE_HISTOGRAM_BINS - 1);
        const auto lower = std::min(static_cast<std::size_t>(place), SCOPE_HISTOGRAM_BINS - 2);
        const double upperShare = place - static_cast<double>(lower);
        const double logFrequency = std::log(static_cast<double>(point.frequency));
        const auto add = [&](ScopeHistogramSum& sum, const double part) {
            const double power = static_cast<double>(point.level) * share * part;
            sum.power += power;
            sum.logFrequency += power * logFrequency;
            sum.coherence += power * static_cast<double>(point.coherence);
        };
        add(sums.at(lower), 1.0 - upperShare);
        add(sums.at(lower + 1), upperShare);
    }
}

/// Forgets all content.
void ScopeHistogram::clear() noexcept
{
    sums.fill({});
}

/// Fades the average over a time without content.
void ScopeHistogram::decay(const double seconds)
{
    const double kept = std::exp(-seconds / persistenceSeconds);
    for (auto& sum : sums) {
        sum.power *= kept;
        sum.logFrequency *= kept;
        sum.coherence *= kept;
    }
}

/// Sets the time constant of the average, which must be positive, and keeps the content.
void ScopeHistogram::setPersistence(const double seconds) noexcept
{
    jassert(seconds > 0.0);
    persistenceSeconds = seconds;
}
}  // namespace esgrove::ms_control
