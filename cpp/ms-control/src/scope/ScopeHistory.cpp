/// Implements the bucket measurements and the clock of the stereo scope's Mid/Side history,
/// and the spectral centre frequency.

#include "scope/ScopeHistory.h"

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/dsp/StereoMoments.h"
#include "plugin-shared/ui/HistorySeries.h"

#include <juce_core/juce_core.h>

#include <algorithm>
#include <cmath>
#include <optional>
#include <span>

namespace esgrove::ms_control
{
using plugin_shared::HISTORY_BUCKET_SECONDS;

namespace
{
/// Level difference of a tenfold amplitude, in dB.
constexpr double DECIBELS_PER_DECADE {20.0};

/// Returns a peak in dBFS, or nothing for digital silence, which has no level to draw.
std::optional<float> peakDecibels(const double peak) noexcept
{
    if (peak > 0.0) {
        return static_cast<float>(DECIBELS_PER_DECADE * std::log10(peak));
    }
    return std::nullopt;
}
}  // namespace

/// Returns the centre of an analyzed frame's spectrum, in Hz:
/// the power-weighted mean of the logarithm of the bin frequencies, so each octave counts alike.
/// A frame without bins, as in silence, has none.
std::optional<float> spectralCentreFrequency(const std::span<const plugin_shared::SpectralPoint> points) noexcept
{
    double power {0.0};
    double weightedLogarithm {0.0};
    for (const auto& point : points) {
        const auto level = static_cast<double>(point.level);
        power += level;
        weightedLogarithm += level * std::log(static_cast<double>(point.frequency));
    }
    if (power > 0.0) {
        return static_cast<float>(std::exp(weightedLogarithm / power));
    }
    return std::nullopt;
}

/// Starts empty at time zero. The sample rate is that of the samples and must be positive.
ScopeHistory::ScopeHistory(const double sampleRate) noexcept :
    rate(sampleRate),
    samplesPerBucket(sampleRate * HISTORY_BUCKET_SECONDS)
{
    jassert(sampleRate > 0.0);
}

/// Returns the finished buckets.
const ScopeHistorySeries& ScopeHistory::getSeries() const noexcept
{
    return series;
}

/// Returns the history clock, the audio time since the start or the last clear.
double ScopeHistory::nowSeconds() const noexcept
{
    return static_cast<double>(elapsedSamples) / rate;
}

/// Forgets every reading and restarts the clock.
void ScopeHistory::clear() noexcept
{
    bucket = {};
    series.clear();
    centreFrequency.reset();
    bucketIndex = 0;
    elapsedSamples = 0;
}

/// Measures one stereo sample and advances the clock by it.
/// A non-finite sample takes its time but enters no measurement.
void ScopeHistory::follow(const float left, const float right) noexcept
{
    if (std::isfinite(left) && std::isfinite(right)) {
        const auto leftValue = static_cast<double>(left);
        const auto rightValue = static_cast<double>(right);
        bucket.midPeak = std::max(bucket.midPeak, std::abs((leftValue + rightValue) * 0.5));
        bucket.sidePeak = std::max(bucket.sidePeak, std::abs((leftValue - rightValue) * 0.5));
        ++bucket.sampleCount;
        // The reciprocal of the count weights every sample of the bucket equally.
        plugin_shared::accumulateMoments(bucket.moments, 1.0 / static_cast<double>(bucket.sampleCount), left, right);
    }
    ++elapsedSamples;
    if (static_cast<double>(elapsedSamples) >= static_cast<double>(bucketIndex + 1) * samplesPerBucket) {
        finishBucket();
    }
}

/// Sets the spectral centre frequency, in Hz, of the buckets that finish from here on, or none when it is unavailable.
void ScopeHistory::setCentreFrequency(const std::optional<float> frequency) noexcept
{
    centreFrequency = frequency.has_value() && std::isfinite(*frequency) ? frequency : std::nullopt;
}

/// Adds the measured bucket to the series and starts the next one.
/// A bucket of digital silence adds nothing, whatever the centre frequency, so it leaves a gap.
void ScopeHistory::finishBucket() noexcept
{
    if (bucket.midPeak > 0.0 || bucket.sidePeak > 0.0) {
        plugin_shared::HistoryValues<SCOPE_READING_COUNT> values;
        values[MID_PEAK_READING] = peakDecibels(bucket.midPeak);
        values[SIDE_PEAK_READING] = peakDecibels(bucket.sidePeak);
        if (const float correlation = plugin_shared::readMoments(bucket.moments).correlation;
            std::isfinite(correlation))
        {
            values[CORRELATION_READING] = correlation;
        }
        values[CENTRE_FREQUENCY_READING] = centreFrequency;
        // The middle of the bucket keeps rounding from moving it to a neighbour.
        series.add(values, (static_cast<double>(bucketIndex) + 0.5) * HISTORY_BUCKET_SECONDS);
    }
    series.expire(nowSeconds());
    bucket = {};
    ++bucketIndex;
}
}  // namespace esgrove::ms_control
