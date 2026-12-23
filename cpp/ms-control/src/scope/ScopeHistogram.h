/// Declares ScopeHistogram, the averaged level of the output over its stereo position,
/// which the Position histogram display of the stereo scope paints as a filled line.

#pragma once

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/ParameterSupport.h"

#include <array>
#include <cstddef>
#include <span>

namespace esgrove::ms_control
{
/// Number of places of the histogram, from full left to full right. An odd number has one in the centre.
constexpr std::size_t SCOPE_HISTOGRAM_BINS {129};

/// The content at one stereo position.
struct ScopeHistogramBin final {
    /// Power around the position, normalized so a full-scale sine in one channel reads 1.
    float level {0.0F};
    /// Power-weighted centre frequency on the logarithmic axis in Hz, or zero without content.
    float frequency {0.0F};
    /// Power-weighted phase coherence: +1 for in-phase content and −1 for anti-phase content.
    float coherence {0.0F};
};

/// Every place of the histogram, from full left to full right.
using ScopeHistogramBins = std::array<ScopeHistogramBin, SCOPE_HISTOGRAM_BINS>;

/// Power at one place, before the smoothing over its neighbours.
struct ScopeHistogramSum final {
    /// Averaged power.
    double power {0.0};
    /// Averaged power times the logarithm of its frequency in Hz.
    double logFrequency {0.0};
    /// Averaged power times its coherence.
    double coherence {0.0};
};

/// Sums the power of the analyzed bins by stereo position and averages it over the persistence of the scope.
/// It belongs to one thread.
class ScopeHistogram final
{
public:
    [[nodiscard]] ScopeHistogramBins getBins() const;

    void addFrame(std::span<const plugin_shared::SpectralPoint> points, double frameSeconds);
    void clear() noexcept;
    void decay(double seconds);
    void setPersistence(double seconds) noexcept;

private:
    /// The averaged power at every place.
    std::array<ScopeHistogramSum, SCOPE_HISTOGRAM_BINS> sums {};
    /// Time constant of the average, in seconds.
    double persistenceSeconds {plugin_shared::DEFAULT_PERSISTENCE_SECONDS};
};
}  // namespace esgrove::ms_control
