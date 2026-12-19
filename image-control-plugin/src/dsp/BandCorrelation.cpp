/// Implements time-weighted, centered stereo correlation and measured width
/// without allocating or locking during audio processing.
/// Readings are published once per convolution partition.
/// Correlation is invalid when either measured channel lacks power, and width when neither Mid nor Side has it.
/// The imager measures mono input in both channels, while one-sided stereo has width 1 and no correlation.

#include "dsp/BandCorrelation.h"

#include "Parameters.h"

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstddef>
#include <limits>

namespace esgrove::image_control
{
namespace
{
/// Integration time of the channel moments, in seconds.
constexpr double CORRELATION_SECONDS {0.15};
/// Minimum centered channel power for a meaningful reading, equivalent to -100 dBFS RMS.
constexpr double MIN_CORRELATION_POWER {1.0e-10};

/// Returns the Side to Mid RMS ratio from centered channel variances and their covariance.
/// Mid and Side are the half sum and half difference of the channels, so their variances are quarter sums.
/// Returns positive infinity when only Side has power, and NaN when neither Mid nor Side has it.
float measuredWidth(const double leftVariance, const double rightVariance, const double covariance) noexcept
{
    const double channelPower = leftVariance + rightVariance;
    const double midVariance = std::max(0.0, (channelPower + 2.0 * covariance) * 0.25);
    const double sideVariance = std::max(0.0, (channelPower - 2.0 * covariance) * 0.25);
    if (midVariance > MIN_CORRELATION_POWER) {
        const double width = std::sqrt(sideVariance / midVariance);
        return std::isfinite(width) ? static_cast<float>(width) : std::numeric_limits<float>::quiet_NaN();
    }
    if (sideVariance > MIN_CORRELATION_POWER) {
        return std::numeric_limits<float>::infinity();
    }
    return std::numeric_limits<float>::quiet_NaN();
}
}  // namespace

/// Starts every meter as unavailable.
BandCorrelation::BandCorrelation()
{
    static_assert(std::atomic<float>::is_always_lock_free);
    reset();
}

/// Returns the latest independent meter readings without touching audio-thread-owned state.
BandCorrelations BandCorrelation::readings() const noexcept
{
    BandCorrelations result {};
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        result[band] = published[band].load(std::memory_order_relaxed);
    }
    return result;
}

/// Precomputes the sample weight so the integration time does not depend on sample rate or block size.
void BandCorrelation::prepare(const double sampleRate) noexcept
{
    sampleWeight = -std::expm1(-1.0 / (sampleRate * CORRELATION_SECONDS));
    reset();
}

/// Publishes normalized centered covariance, bounded to the mathematical correlation range,
/// and the Side to Mid RMS ratio derived from the same centered moments.
/// Correlation needs power in both channels, while width needs power in Mid or Side,
/// so a one-sided band has width 1 and no correlation.
void BandCorrelation::publish() noexcept
{
    for (std::size_t band = 0; band < METER_COUNT; ++band) {
        const auto& state = moments[band];
        const double leftVariance = std::max(0.0, state.leftPower - state.leftMean * state.leftMean);
        const double rightVariance = std::max(0.0, state.rightPower - state.rightMean * state.rightMean);
        const double covariance = state.crossPower - state.leftMean * state.rightMean;
        float result = std::numeric_limits<float>::quiet_NaN();
        if (leftVariance > MIN_CORRELATION_POWER && rightVariance > MIN_CORRELATION_POWER) {
            const double correlation = covariance / std::sqrt(leftVariance * rightVariance);
            if (std::isfinite(correlation)) {
                result = static_cast<float>(std::clamp(correlation, -1.0, 1.0));
            }
        }
        published[band].store(result, std::memory_order_relaxed);
        publishedWidths[band].store(measuredWidth(leftVariance, rightVariance, covariance), std::memory_order_relaxed);
    }
}

/// Accumulates a processed band sample, or a full-band sample at FULL_BAND_METER,
/// before output gain, Delta, and Mono.
void BandCorrelation::push(const std::size_t meter, const float left, const float right) noexcept
{
    auto& state = moments[meter];
    if (!std::isfinite(left) || !std::isfinite(right)) {
        state = {};
        return;
    }
    const auto leftValue = static_cast<double>(left);
    const auto rightValue = static_cast<double>(right);
    state.leftMean += sampleWeight * (leftValue - state.leftMean);
    state.rightMean += sampleWeight * (rightValue - state.rightMean);
    state.leftPower += sampleWeight * (leftValue * leftValue - state.leftPower);
    state.rightPower += sampleWeight * (rightValue * rightValue - state.rightPower);
    state.crossPower += sampleWeight * (leftValue * rightValue - state.crossPower);
}

/// Clears signal history while preserving the prepared integration rate.
void BandCorrelation::reset() noexcept
{
    moments = {};
    for (auto& reading : published) {
        reading.store(std::numeric_limits<float>::quiet_NaN(), std::memory_order_relaxed);
    }
    for (auto& reading : publishedWidths) {
        reading.store(std::numeric_limits<float>::quiet_NaN(), std::memory_order_relaxed);
    }
}

/// Returns the latest full-band correlation and width without touching audio-thread-owned state.
StereoReading BandCorrelation::fullBandReading() const noexcept
{
    return {
        .correlation = published[FULL_BAND_METER].load(std::memory_order_relaxed),
        .width = publishedWidths[FULL_BAND_METER].load(std::memory_order_relaxed),
    };
}

/// Returns the latest independent width readings without touching audio-thread-owned state.
MeasuredWidths BandCorrelation::widthReadings() const noexcept
{
    MeasuredWidths result {};
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        result[band] = publishedWidths[band].load(std::memory_order_relaxed);
    }
    return result;
}
}  // namespace esgrove::image_control
