/// Implements time-weighted, centered stereo correlation and measured width.
/// Correlation is invalid when either measured channel lacks power, and width when neither Mid nor Side has it,
/// so one-sided stereo has width 1 and no correlation.

#include "plugin-shared/dsp/StereoMoments.h"

#include <algorithm>
#include <cmath>
#include <limits>

namespace esgrove::plugin_shared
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

/// Returns the normalized centered covariance, bounded to the mathematical correlation range,
/// and the Side to Mid RMS ratio derived from the same centered moments.
/// Correlation needs power in both channels, while width needs power in Mid or Side.
StereoReading readMoments(const CorrelationMoments& moments) noexcept
{
    const double leftVariance = std::max(0.0, moments.leftPower - moments.leftMean * moments.leftMean);
    const double rightVariance = std::max(0.0, moments.rightPower - moments.rightMean * moments.rightMean);
    const double covariance = moments.crossPower - moments.leftMean * moments.rightMean;
    float correlation = std::numeric_limits<float>::quiet_NaN();
    if (leftVariance > MIN_CORRELATION_POWER && rightVariance > MIN_CORRELATION_POWER) {
        const double value = covariance / std::sqrt(leftVariance * rightVariance);
        if (std::isfinite(value)) {
            correlation = static_cast<float>(std::clamp(value, -1.0, 1.0));
        }
    }
    return {.correlation = correlation, .width = measuredWidth(leftVariance, rightVariance, covariance)};
}

/// Returns the weight of one new sample in the moments of the correlation meters,
/// so the integration time does not depend on the sample rate or the block size.
double correlationSampleWeight(const double sampleRate) noexcept
{
    return exponentialSampleWeight(sampleRate, CORRELATION_SECONDS);
}

/// Returns the weight of one new sample in an exponential average with the given time constant.
double exponentialSampleWeight(const double sampleRate, const double seconds) noexcept
{
    return -std::expm1(-1.0 / (sampleRate * seconds));
}

/// Accumulates one stereo sample. A non-finite sample clears the moments, so it cannot poison later readings.
void accumulateMoments(
    CorrelationMoments& moments,
    const double sampleWeight,
    const float left,
    const float right
) noexcept
{
    if (!std::isfinite(left) || !std::isfinite(right)) {
        moments = {};
        return;
    }
    const auto leftValue = static_cast<double>(left);
    const auto rightValue = static_cast<double>(right);
    moments.leftMean += sampleWeight * (leftValue - moments.leftMean);
    moments.rightMean += sampleWeight * (rightValue - moments.rightMean);
    moments.leftPower += sampleWeight * (leftValue * leftValue - moments.leftPower);
    moments.rightPower += sampleWeight * (rightValue * rightValue - moments.rightPower);
    moments.crossPower += sampleWeight * (leftValue * rightValue - moments.crossPower);
}
}  // namespace esgrove::plugin_shared
