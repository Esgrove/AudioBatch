/// Tests the shared HistorySeries and historyBins for other numbers of readings than ImageControl's two:
/// per-reading extrema, gaps, expiry, and bins that stay fixed on the history clock.

#include "plugin-shared/ui/HistorySeries.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <optional>

namespace esgrove::image_control::test
{
using plugin_shared::HISTORY_BUCKET_SECONDS;
using plugin_shared::historyBins;
using plugin_shared::HistoryReading;
using plugin_shared::HistorySeries;
using plugin_shared::HistoryValues;
using plugin_shared::MAX_HISTORY_SECONDS;

namespace
{
/// Number of readings of the widest series the tests use.
constexpr std::size_t FOUR_READINGS {4};
/// Refresh step of a 144 Hz display, in seconds.
constexpr double FRAME_SECONDS {1.0 / 144.0};

/// Checks every field of a reading bit for bit.
void expectReading(const HistoryReading& actual, const HistoryReading& expected)
{
    EXPECT_EQ(actual.available, expected.available);
    EXPECT_TRUE(juce::exactlyEqual(actual.minimum, expected.minimum));
    EXPECT_TRUE(juce::exactlyEqual(actual.maximum, expected.maximum));
    EXPECT_TRUE(juce::exactlyEqual(actual.last, expected.last));
}

/// Fills a series at 144 Hz with a different waveform per reading,
/// and checks that every bin keeps its place and readings while time advances by a second.
template<std::size_t ReadingCount>
void expectBinsFixedOnTheHistoryClock()
{
    // A 30 second span over 200 columns puts three buckets in each bin.
    constexpr double span {30.0};
    constexpr int columns {200};
    constexpr int warmUpFrames {40 * 144};

    HistorySeries<ReadingCount> series;
    const auto addFrame = [&series](const int frame) {
        const double now = frame * FRAME_SECONDS;
        HistoryValues<ReadingCount> values;
        for (std::size_t reading = 0; reading < ReadingCount; ++reading) {
            values[reading] = std::sin(static_cast<float>(frame) * 0.05F + static_cast<float>(reading));
        }
        series.expire(now);
        series.add(values, now);
        return now;
    };
    for (int frame = 0; frame < warmUpFrames; ++frame) {
        addFrame(frame);
    }
    auto previous = historyBins(series, (warmUpFrames - 1) * FRAME_SECONDS, span, columns);
    ASSERT_GE(previous.size(), 150U);
    for (int frame = warmUpFrames; frame < warmUpFrames + 144; ++frame) {
        const double now = addFrame(frame);
        const auto current = historyBins(series, now, span, columns);
        std::size_t compared = 0;
        for (const auto& bin : current) {
            // Only bins fully inside both frames hold the same buckets in both.
            if (bin.startSeconds < now - span + 1.0 || bin.endSeconds > now - 1.0) {
                continue;
            }
            const auto match = std::ranges::find_if(previous, [&bin](const auto& other) {
                return juce::exactlyEqual(other.startSeconds, bin.startSeconds);
            });
            ASSERT_NE(match, previous.end()) << bin.startSeconds;
            EXPECT_TRUE(juce::exactlyEqual(match->endSeconds, bin.endSeconds));
            for (std::size_t reading = 0; reading < ReadingCount; ++reading) {
                expectReading(match->readings.at(reading), bin.readings.at(reading));
            }
            ++compared;
        }
        EXPECT_GE(compared, 150U);
        previous = current;
    }
}
}  // namespace

TEST(HistorySeries, EachOfFourReadingsKeepsItsExtremaAndLatestValue)
{
    HistorySeries<FOUR_READINGS> series;
    series.add({0.0F, 10.0F, -1.0F, 5.0F}, 0.0);
    series.add({2.0F, 8.0F, -3.0F, 5.0F}, 0.01);
    series.add({1.0F, 9.0F, -2.0F, 5.0F}, 0.02);
    ASSERT_EQ(series.size(), 1U);
    const auto& readings = series.bucket(0).readings;
    expectReading(readings.at(0), {.minimum = 0.0F, .maximum = 2.0F, .last = 1.0F, .available = true});
    expectReading(readings.at(1), {.minimum = 8.0F, .maximum = 10.0F, .last = 9.0F, .available = true});
    expectReading(readings.at(2), {.minimum = -3.0F, .maximum = -1.0F, .last = -2.0F, .available = true});
    expectReading(readings.at(3), {.minimum = 5.0F, .maximum = 5.0F, .last = 5.0F, .available = true});
}

TEST(HistorySeries, UnavailableReadingsLeaveGaps)
{
    HistorySeries<FOUR_READINGS> series;
    series.add({1.0F, std::nullopt, std::nullopt, 2.0F}, 0.0);
    series.add({std::nullopt, std::nullopt, 3.0F, std::nullopt}, 0.01);
    // A moment without any reading adds no bucket.
    series.add({}, 1.0);
    ASSERT_EQ(series.size(), 1U);
    const auto& readings = series.bucket(0).readings;
    expectReading(readings.at(0), {.minimum = 1.0F, .maximum = 1.0F, .last = 1.0F, .available = true});
    EXPECT_FALSE(readings.at(1).available);
    expectReading(readings.at(2), {.minimum = 3.0F, .maximum = 3.0F, .last = 3.0F, .available = true});
    expectReading(readings.at(3), {.minimum = 2.0F, .maximum = 2.0F, .last = 2.0F, .available = true});

    series.add({std::nullopt, 4.0F, std::nullopt, std::nullopt}, 2.0);
    const auto bins = historyBins(series, 2.0, 5.0, 200);
    ASSERT_EQ(bins.size(), 2U);
    EXPECT_FALSE(bins.front().afterGap);
    EXPECT_TRUE(bins.back().afterGap);
    EXPECT_FALSE(bins.back().readings.at(0).available);
    EXPECT_TRUE(bins.back().readings.at(1).available);
}

TEST(HistorySeries, BucketsExpireAfterTheLongestSpan)
{
    HistorySeries<FOUR_READINGS> series;
    series.add({1.0F, 1.0F, 1.0F, 1.0F}, 0.0);
    // The bucket ends one bucket after the clock started, so it is still inside the span.
    series.expire(MAX_HISTORY_SECONDS);
    EXPECT_EQ(series.size(), 1U);
    series.expire(MAX_HISTORY_SECONDS + 2.0 * HISTORY_BUCKET_SECONDS);
    EXPECT_EQ(series.size(), 0U);
}

TEST(HistorySeries, BinsOfOneReadingStayFixedOnTheHistoryClock)
{
    expectBinsFixedOnTheHistoryClock<1>();
}

TEST(HistorySeries, BinsOfFourReadingsStayFixedOnTheHistoryClock)
{
    expectBinsFixedOnTheHistoryClock<FOUR_READINGS>();
}
}  // namespace esgrove::image_control::test
