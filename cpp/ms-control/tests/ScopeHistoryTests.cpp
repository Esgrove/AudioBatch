/// Tests the stereo scope's Mid/Side history against analytical signals:
/// the peaks, the correlation, the centre frequency, the gaps of silence, the clock, non-finite samples,
/// and a RapidCheck property of block splits.

#include "plugin-shared/ui/HistorySeries.h"
#include "scope/ScopeHistory.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <limits>
#include <memory>
#include <numbers>
#include <optional>
#include <rapidcheck.h>

namespace esgrove::ms_control::test
{
using plugin_shared::HISTORY_BUCKET_SECONDS;
using plugin_shared::HistoryReading;

namespace
{
/// Sample rate of the tests that do not compare rates.
constexpr double SAMPLE_RATE {48'000.0};
/// Samples in one bucket at SAMPLE_RATE.
constexpr int BUCKET_SAMPLES {2400};

/// Follows a 1 kHz tone with the given Mid and Side amplitudes, a quarter cycle apart.
void followTone(
    ScopeHistory& history,
    const double mid,
    const double side,
    const int samples,
    const double sampleRate = SAMPLE_RATE
)
{
    for (int sample = 0; sample < samples; ++sample) {
        const double phase = 2.0 * std::numbers::pi * 1000.0 * sample / sampleRate;
        const double midValue = mid * std::sin(phase);
        const double sideValue = side * std::cos(phase);
        history.follow(static_cast<float>(midValue + sideValue), static_cast<float>(midValue - sideValue));
    }
}

/// Follows digital silence.
void followSilence(ScopeHistory& history, const int samples)
{
    for (int sample = 0; sample < samples; ++sample) {
        history.follow(0.0F, 0.0F);
    }
}

/// Returns one reading of a bucket, counted from the oldest.
const HistoryReading& readingOf(const ScopeHistory& history, const std::size_t bucket, const std::size_t reading)
{
    return history.getSeries().bucket(bucket).readings.at(reading);
}

/// Returns whether two histories hold the same buckets, bit for bit.
bool identical(const ScopeHistory& first, const ScopeHistory& second)
{
    if (first.getSeries().size() != second.getSeries().size()) {
        return false;
    }
    for (std::size_t index = 0; index < first.getSeries().size(); ++index) {
        const auto& one = first.getSeries().bucket(index);
        const auto& other = second.getSeries().bucket(index);
        const bool sameReadings = std::ranges::equal(
            one.readings, other.readings, [](const HistoryReading& left, const HistoryReading& right) {
                return left.available == right.available && juce::exactlyEqual(left.minimum, right.minimum)
                    && juce::exactlyEqual(left.maximum, right.maximum) && juce::exactlyEqual(left.last, right.last);
            }
        );
        if (!sameReadings || !juce::exactlyEqual(one.startSeconds, other.startSeconds)) {
            return false;
        }
    }
    return true;
}
}  // namespace

TEST(ScopeHistoryTests, ReadsTheMidAndSidePeaksOfATone)
{
    // Whole and fractional bucket lengths, with one second of audio at each rate.
    for (const double sampleRate : {22'050.0, 44'100.0, 48'000.0, 96'000.0}) {
        ScopeHistory history(sampleRate);
        followTone(history, 0.5, 0.05, static_cast<int>(sampleRate), sampleRate);
        ASSERT_EQ(history.getSeries().size(), 20U) << sampleRate;
        EXPECT_NEAR(history.nowSeconds(), 1.0, 1.0e-9);
        for (std::size_t bucket = 0; bucket < 20; ++bucket) {
            EXPECT_NEAR(
                history.getSeries().bucket(bucket).startSeconds,
                static_cast<double>(bucket) * HISTORY_BUCKET_SECONDS,
                1.0e-9
            );
            EXPECT_NEAR(readingOf(history, bucket, MID_PEAK_READING).last, -6.02F, 0.1F);
            EXPECT_NEAR(readingOf(history, bucket, SIDE_PEAK_READING).last, -26.02F, 0.1F);
        }
    }
}

TEST(ScopeHistoryTests, ReadsTheCorrelationOfEachBucket)
{
    ScopeHistory history(SAMPLE_RATE);
    followTone(history, 0.5, 0.0, BUCKET_SAMPLES);
    followTone(history, 0.0, 0.5, BUCKET_SAMPLES);
    // Equal Mid and Side a quarter cycle apart are channels a quarter cycle apart.
    followTone(history, 0.5, 0.5, BUCKET_SAMPLES);
    ASSERT_EQ(history.getSeries().size(), 3U);
    EXPECT_NEAR(readingOf(history, 0, CORRELATION_READING).last, 1.0F, 1.0e-3F);
    EXPECT_NEAR(readingOf(history, 1, CORRELATION_READING).last, -1.0F, 1.0e-3F);
    EXPECT_NEAR(readingOf(history, 2, CORRELATION_READING).last, 0.0F, 1.0e-3F);
    // A signal without Side has no Side level to draw, and one without Mid no Mid level.
    EXPECT_FALSE(readingOf(history, 0, SIDE_PEAK_READING).available);
    EXPECT_FALSE(readingOf(history, 1, MID_PEAK_READING).available);
}

TEST(ScopeHistoryTests, ASingleChannelHasPeaksButNoCorrelation)
{
    ScopeHistory history(SAMPLE_RATE);
    for (int sample = 0; sample < BUCKET_SAMPLES; ++sample) {
        history.follow(sample % 2 == 0 ? 0.5F : -0.5F, 0.0F);
    }
    ASSERT_EQ(history.getSeries().size(), 1U);
    EXPECT_NEAR(readingOf(history, 0, MID_PEAK_READING).last, -12.04F, 0.01F);
    EXPECT_NEAR(readingOf(history, 0, SIDE_PEAK_READING).last, -12.04F, 0.01F);
    EXPECT_FALSE(readingOf(history, 0, CORRELATION_READING).available);
}

TEST(ScopeHistoryTests, SilenceLeavesAGap)
{
    ScopeHistory history(SAMPLE_RATE);
    // The centre frequency stays set, and must not fill the silence.
    history.setCentreFrequency(1000.0F);
    followTone(history, 0.5, 0.1, BUCKET_SAMPLES);
    followSilence(history, BUCKET_SAMPLES);
    followTone(history, 0.5, 0.1, BUCKET_SAMPLES);
    ASSERT_EQ(history.getSeries().size(), 2U);
    const auto bins = plugin_shared::historyBins(history.getSeries(), history.nowSeconds(), 5.0, 200);
    ASSERT_EQ(bins.size(), 2U);
    EXPECT_TRUE(bins.back().afterGap);
    EXPECT_NEAR(bins.back().startSeconds, 2.0 * HISTORY_BUCKET_SECONDS, 1.0e-9);
}

TEST(ScopeHistoryTests, SilenceExpiresOldReadings)
{
    ScopeHistory history(SAMPLE_RATE);
    followTone(history, 0.5, 0.1, BUCKET_SAMPLES);
    followSilence(history, static_cast<int>(61.0 * SAMPLE_RATE));
    EXPECT_EQ(history.getSeries().size(), 0U);
}

TEST(ScopeHistoryTests, TheCentreFrequencyIsOptional)
{
    ScopeHistory history(SAMPLE_RATE);
    for (const std::optional<float> frequency :
         {std::optional<float> {}, std::optional {440.0F}, std::optional {std::numeric_limits<float>::quiet_NaN()}})
    {
        history.setCentreFrequency(frequency);
        followTone(history, 0.5, 0.1, BUCKET_SAMPLES);
    }
    ASSERT_EQ(history.getSeries().size(), 3U);
    EXPECT_FALSE(readingOf(history, 0, CENTRE_FREQUENCY_READING).available);
    EXPECT_NEAR(readingOf(history, 1, CENTRE_FREQUENCY_READING).last, 440.0F, 1.0e-3F);
    EXPECT_FALSE(readingOf(history, 2, CENTRE_FREQUENCY_READING).available);
}

TEST(ScopeHistoryTests, NonFiniteSamplesOnlyTakeTime)
{
    constexpr float infinite {std::numeric_limits<float>::infinity()};
    constexpr float notANumber {std::numeric_limits<float>::quiet_NaN()};
    ScopeHistory history(SAMPLE_RATE);
    followTone(history, 0.5, 0.05, BUCKET_SAMPLES / 2);
    for (int sample = 0; sample < BUCKET_SAMPLES / 4; ++sample) {
        history.follow(infinite, 0.9F);
        history.follow(0.9F, notANumber);
    }
    ASSERT_EQ(history.getSeries().size(), 1U);
    EXPECT_NEAR(readingOf(history, 0, MID_PEAK_READING).last, -6.02F, 0.1F);
    EXPECT_NEAR(readingOf(history, 0, SIDE_PEAK_READING).last, -26.02F, 0.1F);
    EXPECT_TRUE(readingOf(history, 0, CORRELATION_READING).available);

    // A bucket without any finite sample is a gap, and the next one is clean.
    for (int sample = 0; sample < BUCKET_SAMPLES; ++sample) {
        history.follow(notANumber, -infinite);
    }
    EXPECT_EQ(history.getSeries().size(), 1U);
    followTone(history, 0.25, 0.05, BUCKET_SAMPLES);
    ASSERT_EQ(history.getSeries().size(), 2U);
    EXPECT_NEAR(readingOf(history, 1, MID_PEAK_READING).last, -12.04F, 0.1F);
}

TEST(ScopeHistoryTests, ClearStartsAgain)
{
    ScopeHistory history(SAMPLE_RATE);
    history.setCentreFrequency(1000.0F);
    followTone(history, 0.9, 0.9, BUCKET_SAMPLES + 100);
    history.clear();
    EXPECT_EQ(history.getSeries().size(), 0U);
    EXPECT_NEAR(history.nowSeconds(), 0.0, 1.0e-12);

    ScopeHistory fresh(SAMPLE_RATE);
    followTone(history, 0.5, 0.1, 2 * BUCKET_SAMPLES);
    followTone(fresh, 0.5, 0.1, 2 * BUCKET_SAMPLES);
    EXPECT_EQ(fresh.getSeries().size(), 2U);
    EXPECT_TRUE(identical(history, fresh));
}

/// The display reads the clock and the series after every block, and passes the centre frequency again.
TEST(ScopeHistoryTests, IsTheSameForAnyBlockSplit)
{
    EXPECT_TRUE(rc::check([] {
        const auto whole = std::make_unique<ScopeHistory>(SAMPLE_RATE);
        const auto split = std::make_unique<ScopeHistory>(SAMPLE_RATE);
        whole->setCentreFrequency(500.0F);
        int blockEnd {0};
        for (int sample = 0; sample < 4 * BUCKET_SAMPLES; ++sample) {
            if (sample == blockEnd) {
                split->setCentreFrequency(500.0F);
                RC_ASSERT(split->getSeries().size() == static_cast<std::size_t>(sample / BUCKET_SAMPLES));
                blockEnd += *rc::gen::inRange(1, 2049);
            }
            const auto left = static_cast<float>(0.5 * std::sin(0.05 * sample));
            const auto right = static_cast<float>(0.3 * std::sin(0.07 * sample));
            whole->follow(left, right);
            split->follow(left, right);
        }
        RC_ASSERT(whole->getSeries().size() == 4U);
        RC_ASSERT(identical(*whole, *split));
    }));
}
}  // namespace esgrove::ms_control::test
