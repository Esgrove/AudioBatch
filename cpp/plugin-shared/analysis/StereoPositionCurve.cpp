/// Implements StereoPositionCurve: its coefficients from the midpoint and edge settings,
/// and the position of a level difference and of a pair of channel magnitudes.

#include "plugin-shared/analysis/StereoPositionCurve.h"

#include <juce_core/juce_core.h>

#include <algorithm>
#include <cmath>

namespace esgrove::plugin_shared
{
namespace
{
/// Share of the way to the edge where the stereo position curve draws its midpoint.
constexpr double CURVE_MIDPOINT_POSITION {0.5};
/// Share of the way to the edge where the stereo position curve draws its edge setting.
/// Just below 1, so the curve can reach it with a finite level difference.
constexpr double CURVE_EDGE_POSITION {0.99};
/// Decibels per decade of an amplitude ratio.
constexpr float DECIBELS_PER_AMPLITUDE_DECADE {20.0F};
}  // namespace

/// Creates the curve of the default pan midpoint and edge.
StereoPositionCurve::StereoPositionCurve() : StereoPositionCurve(DEFAULT_PAN_MIDPOINT_DB, DEFAULT_PAN_EDGE_DB) {}

/// Creates the curve that draws the midpoint setting half way to the edge, and the edge setting 99% of the way there.
/// Both are clamped to their setting ranges, and the edge to at least MIN_PAN_CURVE_GAP_DB above the midpoint.
/// From tanh((m / s)^p) = 1/2 and tanh((e / s)^p) = 0.99 follow
/// p = ln(atanh(0.99) / atanh(1/2)) / ln(e / m) and s = m / atanh(1/2)^(1/p).
StereoPositionCurve::StereoPositionCurve(const double midpointSetting, const double edgeSetting)
{
    const double midpoint = std::clamp(midpointSetting, MIN_PAN_MIDPOINT_DB, MAX_PAN_MIDPOINT_DB);
    const double edge
        = std::clamp(edgeSetting, std::max(MIN_PAN_EDGE_DB, midpoint + MIN_PAN_CURVE_GAP_DB), MAX_PAN_EDGE_DB);
    const double midpointArgument = std::atanh(CURVE_MIDPOINT_POSITION);
    const double curveExponent
        = std::log(std::atanh(CURVE_EDGE_POSITION) / midpointArgument) / std::log(edge / midpoint);
    midpointDecibels = static_cast<float>(midpoint);
    edgeDecibels = static_cast<float>(edge);
    exponent = static_cast<float>(curveExponent);
    scaleDecibels = static_cast<float>(midpoint / std::pow(midpointArgument, 1.0 / curveExponent));
}

/// Compares the curve settings and their derived coefficients within floating-point rounding precision.
bool StereoPositionCurve::operator==(const StereoPositionCurve& other) const
{
    return juce::approximatelyEqual(edgeDecibels, other.edgeDecibels)
        && juce::approximatelyEqual(exponent, other.exponent)
        && juce::approximatelyEqual(midpointDecibels, other.midpointDecibels)
        && juce::approximatelyEqual(scaleDecibels, other.scaleDecibels);
}

/// Returns the level difference drawn 99% of the way to the edge, in dB.
float StereoPositionCurve::edge() const noexcept
{
    return edgeDecibels;
}

/// Returns the level difference drawn half way to the edge, in dB.
float StereoPositionCurve::midpoint() const noexcept
{
    return midpointDecibels;
}

/// Returns the share of the way from the centre to the edge, from 0 to 1,
/// where a level difference between the channels in dB is drawn. The sign of the difference is ignored.
float StereoPositionCurve::position(const float differenceDecibels) const
{
    return std::tanh(std::pow(std::abs(differenceDecibels) / scaleDecibels, exponent));
}

/// Returns the stereo position of a bin from its channel magnitudes:
/// the level difference in dB through the curve, towards the louder channel.
/// Content in only one channel sits at that channel's edge, and silence in the centre.
float positionFromMagnitudes(const float leftMagnitude, const float rightMagnitude, const StereoPositionCurve& curve)
{
    if (rightMagnitude <= 0.0F) {
        return leftMagnitude > 0.0F ? 1.0F : 0.0F;
    }
    if (leftMagnitude <= 0.0F) {
        return -1.0F;
    }
    const float difference = DECIBELS_PER_AMPLITUDE_DECADE * std::log10(leftMagnitude / rightMagnitude);
    const float share = curve.position(difference);
    return difference < 0.0F ? -share : share;
}
}  // namespace esgrove::plugin_shared
