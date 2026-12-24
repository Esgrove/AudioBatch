/// Tests the shape of the spectrogram's position profile: rounded hills instead of spikes,
/// positions that move without jumps, and curves that never overshoot their bins.

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "ui/PositionProfile.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <utility>
#include <vector>

namespace esgrove::image_control::test
{
namespace
{
/// Returns the reach of the curve for points of one level at the given positions.
PositionProfile reachOf(const std::vector<float>& positions)
{
    std::vector<plugin_shared::SpectralPoint> points;
    points.reserve(positions.size());
    for (const float position : positions) {
        points.push_back({.frequency = 1000.0F, .position = position, .level = 0.25F, .coherence = 1.0F});
    }
    PositionProfileAccumulator accumulator;
    accumulator.addFrame(points, {.tierIndex = 0, .frameSeconds = 0.1});
    return positionProfileShares(accumulator.profile(), 36.0);
}

/// Returns the largest difference between two curves at any bin.
float largestChange(const PositionProfile& first, const PositionProfile& second)
{
    float change = 0.0F;
    for (std::size_t bin = 0; bin < POSITION_PROFILE_BINS; ++bin) {
        change = std::max(change, std::abs(first.at(bin) - second.at(bin)));
    }
    return change;
}
}  // namespace

/// Content at one position draws a rounded hill around it, which no bin leaves in one step.
TEST(PositionProfile, OnePositionDrawsARoundedHill)
{
    for (const float position : {0.0F, 0.31F, -0.77F}) {
        const auto reach = reachOf({position});
        for (std::size_t bin = 1; bin < POSITION_PROFILE_BINS; ++bin) {
            EXPECT_LT(std::abs(reach.at(bin) - reach.at(bin - 1)), 0.32F) << position << " at " << bin;
        }
        EXPECT_FLOAT_EQ(std::ranges::max(reach), 1.0F);
        EXPECT_LE(std::ranges::count_if(reach, [](const float share) { return share > 0.0F; }), 14);
    }
}

/// Ticks stand 12 dB apart, or 24 dB where that crowds them, and labels keep to where they fit.
TEST(PositionProfile, TicksDivideTheRangeAndLabelWhereThereIsRoom)
{
    using Levels = std::vector<std::pair<double, bool>>;
    const auto levels = [](const double range, const float width) {
        Levels result;
        for (const auto& tick : positionProfileTicks(range, width)) {
            EXPECT_NEAR(tick.share, 1.0 + tick.decibels / range, 1.0e-6);
            result.emplace_back(tick.decibels, tick.labelled);
        }
        return result;
    };
    EXPECT_EQ(levels(24.0, 54.0F), (Levels {{-12.0, true}}));
    EXPECT_EQ(levels(36.0, 54.0F), (Levels {{-12.0, false}, {-24.0, true}}));
    EXPECT_EQ(levels(36.0, 90.0F), (Levels {{-12.0, true}, {-24.0, true}}));
    EXPECT_EQ(levels(48.0, 54.0F), (Levels {{-12.0, false}, {-24.0, true}, {-36.0, false}}));
    EXPECT_EQ(levels(60.0, 54.0F), (Levels {{-24.0, true}, {-48.0, true}}));
    EXPECT_EQ(levels(48.0, 24.0F), (Levels {{-24.0, true}}));
    EXPECT_TRUE(levels(60.0, 12.0F).empty());
}

/// The curve through any shares stays between the values of the neighbouring bins, so it cannot overshoot.
TEST(PositionProfile, CurvesNeverLeaveTheRangeOfTheirNeighbours)
{
    juce::Random random(1);
    for (int round = 0; round < 50; ++round) {
        PositionProfile shares {};
        for (float& share : shares) {
            share = std::max(0.0F, random.nextFloat() * 1.5F - 0.5F);
        }
        const auto slopes = positionProfileSlopes(shares);
        for (std::size_t bin = 0; bin + 1 < POSITION_PROFILE_BINS; ++bin) {
            const auto [low, high] = std::minmax(shares.at(bin), shares.at(bin + 1));
            for (int step = 0; step <= 8; ++step) {
                const float along = static_cast<float>(step) / 8.0F;
                const float rest = 1.0F - along;
                const float value = (1.0F + 2.0F * along) * rest * rest * shares.at(bin)
                    + along * rest * rest * slopes.at(bin) + along * along * (3.0F - 2.0F * along) * shares.at(bin + 1)
                    - along * along * rest * slopes.at(bin + 1);
                EXPECT_GE(value, low - 1.0e-5F);
                EXPECT_LE(value, high + 1.0e-5F);
            }
        }
    }
}

/// A slow pan moves the hill in small steps instead of jumping from bin to bin.
TEST(PositionProfile, SlowPansMoveWithoutJumps)
{
    constexpr float quarterBin {0.5F / 127.0F};
    auto previous = reachOf({-0.5F});
    for (int step = 1; step <= 200; ++step) {
        const auto next = reachOf({-0.5F + static_cast<float>(step) * quarterBin});
        EXPECT_LT(largestChange(previous, next), 0.2F) << step;
        previous = next;
    }
}
}  // namespace esgrove::image_control::test
