/// Implements the rotation of a stereo sample into the scope plane and the reflection of the Polar sample display.

#include "scope/ScopeProjection.h"

#include <cmath>
#include <numbers>
#include <optional>

namespace esgrove::ms_control
{
/// Rotates a sample by 45 degrees, so mono is vertical, a single channel lies on the diagonal of its side,
/// and inverted polarity is horizontal. The distance from the origin is the length of the stereo sample.
/// Returns no point for a non-finite sample, or for one so large that its coordinates overflow.
std::optional<ScopePoint> projectLissajous(const float left, const float right) noexcept
{
    constexpr double scale = 1.0 / std::numbers::sqrt2;
    const auto leftValue = static_cast<double>(left);
    const auto rightValue = static_cast<double>(right);
    const ScopePoint point {
        .x = static_cast<float>((rightValue - leftValue) * scale),
        .y = static_cast<float>((leftValue + rightValue) * scale),
    };
    if (!std::isfinite(point.x) || !std::isfinite(point.y)) {
        return std::nullopt;
    }
    return point;
}

/// Returns the Lissajous point, reflected through the origin when it lies below it,
/// so both polarities of a signal share one direction in the upper half disc.
std::optional<ScopePoint> projectPolarSample(const float left, const float right) noexcept
{
    const auto point = projectLissajous(left, right);
    if (point.has_value() && point->y < 0.0F) {
        return ScopePoint {.x = -point->x, .y = -point->y};
    }
    return point;
}
}  // namespace esgrove::ms_control
