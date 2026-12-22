/// Tests the message-thread StereoHistory buckets with injected elapsed time:
/// aggregation, expiry, gaps, span selection, clearing, and the bounded footprint.

#include "dsp/BandCorrelation.h"
#include "Parameters.h"
#include "ui/StereoHistory.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>

#include <cmath>
#include <cstddef>
#include <limits>

namespace esgrove::image_control::test
{
namespace
{
/// Unavailable correlation and width, as the processor reports silence.
constexpr float UNAVAILABLE {std::numeric_limits<float>::quiet_NaN()};
/// Refresh step of a 144 Hz display, in seconds.
constexpr double FRAME_SECONDS {1.0 / 144.0};

/// Pushes the same reading to every meter.
void pushAll(StereoHistory& history, const float correlation, const float width, const double elapsedSeconds)
{
    BandCorrelations correlations {};
    correlations.fill(correlation);
    MeasuredWidths widths {};
    widths.fill(width);
    history.push(correlations, widths, {.correlation = correlation, .width = width}, elapsedSeconds);
}
}  // namespace

TEST(StereoHistory, ReadingsInOneBucketKeepTheirExtremaAndLastValue)
{
    StereoHistory history;
    pushAll(history, 0.5F, 1.0F, 0.0);
    pushAll(history, -0.25F, 1.5F, 0.01);
    pushAll(history, 0.1F, 0.75F, 0.01);
    for (std::size_t meter = 0; meter < METER_COUNT; ++meter) {
        const auto& series = history.series(meter);
        ASSERT_EQ(series.size(), 1U);
        const auto& bucket = series.bucket(0);
        EXPECT_TRUE(juce::exactlyEqual(bucket.readings.at(CORRELATION_READING).minimum, -0.25F));
        EXPECT_TRUE(juce::exactlyEqual(bucket.readings.at(CORRELATION_READING).maximum, 0.5F));
        EXPECT_TRUE(juce::exactlyEqual(bucket.readings.at(CORRELATION_READING).last, 0.1F));
        EXPECT_TRUE(juce::exactlyEqual(bucket.readings.at(WIDTH_READING).minimum, 0.75F));
        EXPECT_TRUE(juce::exactlyEqual(bucket.readings.at(WIDTH_READING).maximum, 1.5F));
        EXPECT_TRUE(juce::exactlyEqual(bucket.readings.at(WIDTH_READING).last, 0.75F));
    }
    pushAll(history, 0.0F, 1.0F, HISTORY_BUCKET_SECONDS);
    EXPECT_EQ(history.series(0).size(), 2U);
}

TEST(StereoHistory, BucketsExpireOnlyOnceTheyEndBeforeTheLongestSpan)
{
    StereoHistory history;
    pushAll(history, 1.0F, 0.0F, 0.0);
    pushAll(history, 0.0F, 1.0F, MAX_HISTORY_SECONDS);
    // The first bucket ends one bucket after the clock started, so it is still inside the span.
    ASSERT_EQ(history.series(FULL_BAND_METER).size(), 2U);
    EXPECT_TRUE(
        juce::exactlyEqual(history.series(FULL_BAND_METER).bucket(0).readings.at(CORRELATION_READING).last, 1.0F)
    );
    // Two bucket steps clear the boundary whatever the rounding of the accumulated clock.
    pushAll(history, 0.0F, 1.0F, 2.0 * HISTORY_BUCKET_SECONDS);
    ASSERT_EQ(history.series(FULL_BAND_METER).size(), 2U);
    EXPECT_TRUE(
        juce::exactlyEqual(history.series(FULL_BAND_METER).bucket(0).readings.at(CORRELATION_READING).last, 0.0F)
    );
}

TEST(StereoHistory, UnavailableReadingsLeaveGapsAndPartialReadingsKeepTheirValue)
{
    StereoHistory history;
    BandCorrelations correlations {};
    correlations.fill(UNAVAILABLE);
    MeasuredWidths widths {};
    widths.fill(UNAVAILABLE);
    // A one-sided band has a width but no correlation, and only Side power is an infinite width.
    correlations[2] = UNAVAILABLE;
    widths[2] = 1.0F;
    widths[3] = std::numeric_limits<float>::infinity();
    history.push(correlations, widths, {.correlation = UNAVAILABLE, .width = UNAVAILABLE}, 0.0);
    EXPECT_EQ(history.series(0).size(), 0U);
    EXPECT_EQ(history.series(FULL_BAND_METER).size(), 0U);
    ASSERT_EQ(history.series(2).size(), 1U);
    EXPECT_FALSE(history.series(2).bucket(0).readings.at(CORRELATION_READING).available);
    EXPECT_TRUE(history.series(2).bucket(0).readings.at(WIDTH_READING).available);
    ASSERT_EQ(history.series(3).size(), 1U);
    EXPECT_TRUE(std::isinf(history.series(3).bucket(0).readings.at(WIDTH_READING).maximum));

    // Readings either side of a silent stretch stay in separate buckets with nothing between them.
    pushAll(history, 0.5F, 1.0F, 1.0);
    pushAll(history, UNAVAILABLE, UNAVAILABLE, 1.0);
    pushAll(history, 0.5F, 1.0F, 1.0);
    ASSERT_EQ(history.series(0).size(), 2U);
    EXPECT_NEAR(
        history.series(0).bucket(1).startSeconds - history.series(0).bucket(0).startSeconds, 2.0, HISTORY_BUCKET_SECONDS
    );
}

TEST(StereoHistory, SpanChangesReselectRetainedBucketsWithoutClearing)
{
    StereoHistory history;
    for (int frame = 0; frame < static_cast<int>(MAX_HISTORY_SECONDS / FRAME_SECONDS); ++frame) {
        pushAll(history, 0.0F, 1.0F, FRAME_SECONDS);
    }
    const auto& series = history.series(1);
    const std::size_t retained = series.size();
    for (const double span : HISTORY_SPAN_CHOICES) {
        const std::size_t shown = retained - series.firstIndexWithin(history.nowSeconds(), span);
        EXPECT_NEAR(static_cast<double>(shown) * HISTORY_BUCKET_SECONDS, span, 2.0 * HISTORY_BUCKET_SECONDS) << span;
        EXPECT_EQ(series.size(), retained);
    }
    // The newest bucket still contains the current time, and a time after every bucket selects none.
    EXPECT_EQ(series.firstIndexWithin(history.nowSeconds(), 0.0), retained - 1);
    EXPECT_EQ(series.firstIndexWithin(history.nowSeconds() + 1.0, 0.0), retained);
}

TEST(StereoHistory, InvalidStepsAndExplicitClearsForgetEverything)
{
    for (const double step : {-0.1, MAX_HISTORY_SECONDS + 0.1, std::numeric_limits<double>::infinity(), std::nan("")}) {
        SCOPED_TRACE(step);
        StereoHistory history;
        pushAll(history, 0.5F, 1.0F, 0.0);
        pushAll(history, 0.5F, 1.0F, 1.0);
        ASSERT_EQ(history.series(0).size(), 2U);
        pushAll(history, -0.5F, 0.5F, step);
        ASSERT_EQ(history.series(0).size(), 1U);
        EXPECT_TRUE(juce::exactlyEqual(history.series(0).bucket(0).readings.at(CORRELATION_READING).last, -0.5F));
        EXPECT_DOUBLE_EQ(history.nowSeconds(), 0.0);
    }
    StereoHistory history;
    pushAll(history, 0.5F, 1.0F, 0.0);
    pushAll(history, 0.5F, 1.0F, 2.0);
    history.clear();
    for (std::size_t meter = 0; meter < METER_COUNT; ++meter) {
        EXPECT_EQ(history.series(meter).size(), 0U);
    }
    EXPECT_DOUBLE_EQ(history.nowSeconds(), 0.0);
}

TEST(StereoHistory, LongRunsAtHighRefreshRatesStayWithinTheirCapacity)
{
    static_assert(sizeof(StereoHistory) < std::size_t {256} * 1024, "History must stay a small fixed allocation");
    StereoHistory history;
    for (int frame = 0; frame < static_cast<int>(10.0 * MAX_HISTORY_SECONDS / FRAME_SECONDS); ++frame) {
        pushAll(history, frame % 2 == 0 ? 0.5F : -0.5F, 1.0F, FRAME_SECONDS);
        ASSERT_LE(history.series(0).size(), StereoHistorySeries::CAPACITY);
    }
    EXPECT_GE(history.series(0).size(), StereoHistorySeries::CAPACITY - 2);
}
}  // namespace esgrove::image_control::test
