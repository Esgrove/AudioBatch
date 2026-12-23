/// Declares StereoPositionCurve, the S-curve from the level difference between the channels to a stereo position,
/// with the limits and defaults of its two settings, and the position of a pair of channel magnitudes.

#pragma once

namespace esgrove::plugin_shared
{
/// Default level difference drawn half way from the centre to the edge, in dB.
constexpr double DEFAULT_PAN_MIDPOINT_DB {12.0};
/// Smallest pan midpoint, in dB.
constexpr double MIN_PAN_MIDPOINT_DB {3.0};
/// Largest pan midpoint, in dB.
constexpr double MAX_PAN_MIDPOINT_DB {24.0};
/// Default level difference from which content is drawn at the edge, in dB.
constexpr double DEFAULT_PAN_EDGE_DB {32.0};
/// Smallest pan edge, in dB.
constexpr double MIN_PAN_EDGE_DB {12.0};
/// Largest pan edge, in dB.
constexpr double MAX_PAN_EDGE_DB {60.0};
/// Smallest distance between the pan midpoint and the pan edge, in dB, which keeps the curve rising.
constexpr double MIN_PAN_CURVE_GAP_DB {3.0};

/// The S-curve from the level difference between the channels to the stereo position.
///
/// A difference of d dB draws at tanh((d / scale)^exponent) of the way from the centre to the edge,
/// towards the louder channel.
/// The scale and exponent follow in closed form from two settings:
/// the midpoint, the difference drawn half way to the edge,
/// and the edge, the difference drawn 99% of the way there,
/// so only nearly fully panned content reaches the edge.
/// Below the midpoint the curve rises gently, and above it it flattens towards the edge,
/// the steeper the closer the two settings are.
/// The edge always stays at least MIN_PAN_CURVE_GAP_DB above the midpoint.
class StereoPositionCurve
{
public:
    StereoPositionCurve();
    StereoPositionCurve(double midpointSetting, double edgeSetting);

    [[nodiscard]] float edge() const noexcept;
    [[nodiscard]] float midpoint() const noexcept;
    [[nodiscard]] float position(float differenceDecibels) const;

    [[nodiscard]] bool operator==(const StereoPositionCurve& other) const;

private:
    /// Level difference drawn 99% of the way to the edge, in dB.
    float edgeDecibels {0.0F};
    /// Exponent of the curve, which sets how sharply it turns at the midpoint.
    float exponent {1.0F};
    /// Level difference drawn half way to the edge, in dB.
    float midpointDecibels {0.0F};
    /// Level difference the exponent applies to, in dB.
    float scaleDecibels {1.0F};
};

[[nodiscard]] float positionFromMagnitudes(float leftMagnitude, float rightMagnitude, const StereoPositionCurve& curve);
}  // namespace esgrove::plugin_shared
