/// Declares the projections of the stereo scope's sample displays, Lissajous and Polar sample.
/// They map one stereo sample to a point around the plot's origin, with `x` to the right and `y` up,
/// before the gain and the viewport.

#pragma once

#include <numbers>
#include <optional>

namespace esgrove::ms_control
{
/// Distance from the origin to the edge of the plot after the gain.
/// A full-scale mono signal has this distance, so it reaches the edge at 0 dB.
constexpr float SCOPE_PLOT_RADIUS {std::numbers::sqrt2_v<float>};

/// One sample in the scope plane.
struct ScopePoint final {
    /// Position from left to right. Negative when the left channel dominates an in-phase signal.
    float x {0.0F};
    /// Position from bottom to top, the in-phase direction.
    float y {0.0F};
};

[[nodiscard]] std::optional<ScopePoint> projectLissajous(float left, float right) noexcept;
[[nodiscard]] std::optional<ScopePoint> projectPolarSample(float left, float right) noexcept;
}  // namespace esgrove::ms_control
