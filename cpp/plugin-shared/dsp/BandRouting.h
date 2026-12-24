/// BandRouting applies gliding L/R switches directly in the Mid/Side domain, including recovery.
#pragma once

#include "plugin-shared/dsp/SmoothedGain.h"

namespace esgrove::plugin_shared
{
/// Host switches on one stereo band, before its trims.
struct BandRouting final {
    bool swap {false};
    bool invertLeft {false};
    bool invertRight {false};

    /// Compares cached switches without converting them to gains.
    bool operator==(const BandRouting&) const = default;
};

/// Ordinary signals and the rotated Side consumed by recovery.
struct RoutedBand final {
    float mid;
    float side;
    float quadratureSide;
};

/// Independent linear switch weights, from zero (off) to one (on).
struct RoutingWeights final {
    float swap {0.0F};
    float invertLeft {0.0F};
    float invertRight {0.0F};

    /// Only unequal inversion weights mix Mid into Side. Swap alone only scales Side.
    [[nodiscard]] bool mixesMidIntoSide() const noexcept
    {
        return !juce::exactlyEqual(invertLeft, invertRight);
    }

    /// Tests exact neutrality so the delayed-input shortcut never masks a glide.
    [[nodiscard]] bool neutral() const noexcept
    {
        return juce::exactlyEqual(swap, 0.0F) && juce::exactlyEqual(invertLeft, 0.0F)
            && juce::exactlyEqual(invertRight, 0.0F);
    }

    /// Swap scales Side alone.
    /// The half-sum and half-difference of the subsequent L/R signs mix Mid and Side,
    /// and the same matrix acts on the two quadrature signals.
    [[nodiscard]] RoutedBand apply(float mid, float side, float quadratureMid, float quadratureSide) const noexcept
    {
        if (neutral()) {
            return {mid, side, quadratureSide};
        }
        const float sideScale = 1.0F - 2.0F * swap;
        const float same = 1.0F - invertLeft - invertRight;
        const float cross = invertRight - invertLeft;
        return {
            same * mid + cross * (sideScale * side),
            cross * mid + same * (sideScale * side),
            cross * quadratureMid + same * (sideScale * quadratureSide)
        };
    }
};

/// One set of routing glides per band, advanced only by the audio thread.
struct RoutingGlides final {
    SmoothedGain swap;
    SmoothedGain invertLeft;
    SmoothedGain invertRight;

    /// Reads the matrix weights without changing their position.
    [[nodiscard]] RoutingWeights current() const noexcept
    {
        return {swap.getCurrentValue(), invertLeft.getCurrentValue(), invertRight.getCurrentValue()};
    }

    /// Advances all three switches once for the next band sample.
    [[nodiscard]] RoutingWeights next() noexcept
    {
        return {swap.getNextValue(), invertLeft.getNextValue(), invertRight.getNextValue()};
    }

    /// A glide can leave equal weights before a delayed retarget brings them back together.
    [[nodiscard]] bool mayMixMidIntoSide() const noexcept
    {
        return invertLeft.isSmoothing() || invertRight.isSmoothing() || current().mixesMidIntoSide();
    }

    /// Includes pending mid-partition automation.
    [[nodiscard]] bool moving() const noexcept
    {
        return swap.isSmoothing() || invertLeft.isSmoothing() || invertRight.isSmoothing();
    }

    /// Starts each changed switch at the host block boundary within a partition.
    void set(const BandRouting& routing, int delay = 0) noexcept
    {
        swap.setTargetValueAfter(routing.swap ? 1.0F : 0.0F, delay);
        invertLeft.setTargetValueAfter(routing.invertLeft ? 1.0F : 0.0F, delay);
        invertRight.setTargetValueAfter(routing.invertRight ? 1.0F : 0.0F, delay);
    }
};
}  // namespace esgrove::plugin_shared
