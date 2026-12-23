/// Declares the time-weighted, centered stereo moments that ImageControl and MS Control measure their signals with,
/// and the correlation and Side to Mid width readings derived from them.
/// The audio thread accumulates the moments without allocating or locking.

#pragma once

namespace esgrove::plugin_shared
{
/// One meter's correlation and measured width, read independently rather than as a synchronized pair.
struct StereoReading final {
    /// Signed correlation, or NaN when unavailable.
    float correlation {0.0F};
    /// Side to Mid RMS ratio, or NaN when unavailable and infinity when only Side has power.
    float width {0.0F};
};

/// Exponentially weighted channel moments of one stereo signal.
struct CorrelationMoments {
    /// Mean of the left channel.
    double leftMean {0.0};
    /// Mean of the right channel.
    double rightMean {0.0};
    /// Second moment of the left channel.
    double leftPower {0.0};
    /// Second moment of the right channel.
    double rightPower {0.0};
    /// Cross moment of the two channels.
    double crossPower {0.0};
};

[[nodiscard]] StereoReading readMoments(const CorrelationMoments& moments) noexcept;
[[nodiscard]] double correlationSampleWeight(double sampleRate) noexcept;
[[nodiscard]] double exponentialSampleWeight(double sampleRate, double seconds) noexcept;
void accumulateMoments(CorrelationMoments& moments, double sampleWeight, float left, float right) noexcept;
}  // namespace esgrove::plugin_shared
