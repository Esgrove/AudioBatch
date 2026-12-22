/// Tests the stereo scope's projections and gain against analytical signals:
/// the Lissajous and Polar sample directions, the fixed gains, the automatic gain's level, hold, and timing,
/// non-finite samples, and RapidCheck properties of the rotation, the channel swap, the gain bounds, and block splits.

#include "scope/ScopeGain.h"
#include "scope/ScopeProjection.h"
#include "scope/ScopeSettings.h"

#include <gtest/gtest.h>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <limits>
#include <numbers>
#include <rapidcheck.h>
#include <span>
#include <utility>
#include <vector>

namespace esgrove::ms_control::test
{
namespace
{
/// Largest coordinate error of an analytical point.
constexpr float POINT_TOLERANCE {1.0e-6F};
/// Largest automatic gain, 30 dB as a linear factor.
constexpr float LARGEST_GAIN {31.622'777F};
/// Sample values on both sides of zero, including full scale.
constexpr std::array<float, 6> SAMPLE_VALUES {-1.0F, -0.5F, -0.01F, 0.01F, 0.5F, 1.0F};
/// Sample rate of the gain tests.
constexpr double SAMPLE_RATE {48'000.0};
/// Non-finite sample values.
constexpr float INFINITE {std::numeric_limits<float>::infinity()};
constexpr float NOT_A_NUMBER {std::numeric_limits<float>::quiet_NaN()};

/// Returns the Lissajous point of a sample, or NaN coordinates, which fail every comparison, when it has none.
ScopePoint lissajousPoint(const float left, const float right)
{
    return projectLissajous(left, right).value_or(ScopePoint {.x = NOT_A_NUMBER, .y = NOT_A_NUMBER});
}

/// Returns a linear gain in decibels.
float toDecibels(const float gain)
{
    return 20.0F * std::log10(gain);
}

/// Follows one mono sample as the scope does, skipping a sample without a point.
void followMono(ScopeGain& gain, const float sample)
{
    if (const auto point = projectLissajous(sample, sample)) {
        gain.follow(*point);
    }
}

/// Follows a mono 1 kHz sine for a duration, starting at phase zero.
void followSine(ScopeGain& gain, const double sampleRate, const double amplitude, const double seconds)
{
    const auto samples = static_cast<int>(std::lround(seconds * sampleRate));
    for (int sample = 0; sample < samples; ++sample) {
        const double phase = 2.0 * std::numbers::pi * 1000.0 * sample / sampleRate;
        followMono(gain, static_cast<float>(amplitude * std::sin(phase)));
    }
}

/// Returns the automatic gain in dB after a mono 1 kHz sine of the given amplitude has settled.
float settledSineGain(const double amplitude)
{
    ScopeGain gain(SAMPLE_RATE);
    followSine(gain, SAMPLE_RATE, amplitude, 1.0);
    return toDecibels(gain.getGain(ScopeGainChoice::automatic));
}

/// Generates an audio sample of up to 12 dB over full scale.
float generateSample()
{
    return static_cast<float>(*rc::gen::inRange(-4'000'000, 4'000'001)) * 1.0e-6F;
}

/// Generates any finite float, from subnormal values to the largest ones.
float generateFinite()
{
    return *rc::gen::suchThat(
        rc::gen::map(rc::gen::arbitrary<std::uint32_t>(), [](const auto bits) { return std::bit_cast<float>(bits); }),
        [](const float value) { return std::isfinite(value); }
    );
}
}  // namespace

TEST(ScopeProjectionTests, MonoIsAVerticalLine)
{
    for (const float sample : SAMPLE_VALUES) {
        const auto point = lissajousPoint(sample, sample);
        EXPECT_NEAR(point.x, 0.0F, POINT_TOLERANCE);
        EXPECT_NEAR(point.y, sample * std::numbers::sqrt2_v<float>, POINT_TOLERANCE);
    }
}

TEST(ScopeProjectionTests, FullScaleMonoReachesThePlotRadius)
{
    const auto point = lissajousPoint(1.0F, 1.0F);
    EXPECT_NEAR(point.y, SCOPE_PLOT_RADIUS, POINT_TOLERANCE);
}

TEST(ScopeProjectionTests, SingleChannelsAreTheDiagonalsWithLeftOnTheLeft)
{
    for (const float sample : SAMPLE_VALUES) {
        const float share = sample / std::numbers::sqrt2_v<float>;
        const auto left = lissajousPoint(sample, 0.0F);
        EXPECT_NEAR(left.x, -share, POINT_TOLERANCE);
        EXPECT_NEAR(left.y, share, POINT_TOLERANCE);
        const auto right = lissajousPoint(0.0F, sample);
        EXPECT_NEAR(right.x, share, POINT_TOLERANCE);
        EXPECT_NEAR(right.y, share, POINT_TOLERANCE);
    }
}

TEST(ScopeProjectionTests, InvertedPolarityIsHorizontal)
{
    for (const float sample : SAMPLE_VALUES) {
        const auto point = lissajousPoint(sample, -sample);
        EXPECT_NEAR(point.x, -sample * std::numbers::sqrt2_v<float>, POINT_TOLERANCE);
        EXPECT_NEAR(point.y, 0.0F, POINT_TOLERANCE);
    }
}

TEST(ScopeProjectionTests, PolarSampleReflectsTheLowerHalfThroughTheOrigin)
{
    EXPECT_TRUE(rc::check([] {
        const float left = generateSample();
        const float right = generateSample();
        const auto lissajous = projectLissajous(left, right);
        const auto polar = projectPolarSample(left, right);
        RC_ASSERT(lissajous.has_value());
        RC_ASSERT(polar.has_value());
        RC_ASSERT(polar->y >= 0.0F);
        const float sign = lissajous->y < 0.0F ? -1.0F : 1.0F;
        RC_ASSERT(std::abs(polar->x - sign * lissajous->x) <= 0.0F);
        RC_ASSERT(std::abs(polar->y - sign * lissajous->y) <= 0.0F);
    }));
}

TEST(ScopeProjectionTests, NonFiniteSamplesGiveNoPoint)
{
    for (const float invalid : {NOT_A_NUMBER, INFINITE, -INFINITE}) {
        for (const auto& [left, right] : {std::pair {invalid, 0.5F}, {0.5F, invalid}, {invalid, invalid}}) {
            EXPECT_FALSE(projectLissajous(left, right).has_value());
            EXPECT_FALSE(projectPolarSample(left, right).has_value());
        }
    }
}

TEST(ScopeProjectionTests, RotationPreservesEnergy)
{
    EXPECT_TRUE(rc::check([] {
        const float left = generateSample();
        const float right = generateSample();
        const auto point = projectLissajous(left, right);
        RC_ASSERT(point.has_value());
        const double before = std::pow(static_cast<double>(left), 2) + std::pow(static_cast<double>(right), 2);
        const double after = std::pow(static_cast<double>(point->x), 2) + std::pow(static_cast<double>(point->y), 2);
        RC_ASSERT(
            std::abs(after - before) <= before * 4.0 * static_cast<double>(std::numeric_limits<float>::epsilon())
        );
    }));
}

TEST(ScopeProjectionTests, SwappingTheChannelsMirrorsX)
{
    EXPECT_TRUE(rc::check([] {
        const float first = generateSample();
        const float second = generateSample();
        const auto point = lissajousPoint(first, second);
        const auto swapped = lissajousPoint(second, first);
        RC_ASSERT(std::abs(swapped.x + point.x) <= 0.0F);
        RC_ASSERT(std::abs(swapped.y - point.y) <= 0.0F);
    }));
}

TEST(ScopeGainTests, FixedGainsIgnoreTheSignal)
{
    ScopeGain gain(SAMPLE_RATE);
    followSine(gain, SAMPLE_RATE, 0.1, 0.1);
    const auto decibelsOf = [&gain](const ScopeGainChoice choice) { return toDecibels(gain.getGain(choice)); };
    EXPECT_NEAR(decibelsOf(ScopeGainChoice::decibels0), 0.0F, 1.0e-4F);
    EXPECT_NEAR(decibelsOf(ScopeGainChoice::decibels6), 6.0F, 1.0e-4F);
    EXPECT_NEAR(decibelsOf(ScopeGainChoice::decibels12), 12.0F, 1.0e-4F);
    EXPECT_NEAR(decibelsOf(ScopeGainChoice::decibels18), 18.0F, 1.0e-4F);
    EXPECT_NEAR(decibelsOf(ScopeGainChoice::decibels24), 24.0F, 1.0e-4F);
}

/// The level of a steady sine is its peak, so the gain brings the peak to 90% of the radius.
TEST(ScopeGainTests, AutomaticGainBringsASineToNinetyPercent)
{
    for (const double amplitude : {0.5, 0.25, 0.1, 0.05}) {
        const auto expected = static_cast<float>(20.0 * std::log10(0.9 / amplitude));
        EXPECT_NEAR(settledSineGain(amplitude), expected, 0.2F) << "amplitude " << amplitude;
    }
}

TEST(ScopeGainTests, AutomaticGainStopsAtItsBounds)
{
    EXPECT_NEAR(settledSineGain(1.0), 0.0F, 1.0e-4F);
    EXPECT_NEAR(settledSineGain(4.0), 0.0F, 1.0e-4F);
    EXPECT_NEAR(settledSineGain(0.005), 30.0F, 1.0e-4F);
}

/// A steady value has a peak and an RMS of its distance, so the level settles at (1 + sqrt(2)) / 2 times the distance,
/// and after it stops the level falls by one time constant in 1.5 seconds.
TEST(ScopeGainTests, LevelFollowsTheAttackAndReleaseTimes)
{
    constexpr double value {0.5};
    const double settledLevel = value * (1.0 + std::numbers::sqrt2) * 0.5;
    const auto gainOf = [](const double level) { return static_cast<float>(20.0 * std::log10(0.9 / level)); };

    ScopeGain gain(SAMPLE_RATE);
    const auto attackSamples = static_cast<int>(0.01 * SAMPLE_RATE);
    for (int sample = 0; sample < attackSamples; ++sample) {
        followMono(gain, static_cast<float>(value));
    }
    const double risen = 1.0 - std::exp(-1.0);
    const double attackLevel = value * (risen + std::numbers::sqrt2 * std::sqrt(risen)) * 0.5;
    EXPECT_NEAR(toDecibels(gain.getGain(ScopeGainChoice::automatic)), gainOf(attackLevel), 0.01F);

    for (int sample = 0; sample < static_cast<int>(SAMPLE_RATE); ++sample) {
        followMono(gain, static_cast<float>(value));
    }
    EXPECT_NEAR(toDecibels(gain.getGain(ScopeGainChoice::automatic)), gainOf(settledLevel), 0.01F);

    for (int sample = 0; sample < static_cast<int>(1.5 * SAMPLE_RATE); ++sample) {
        followMono(gain, 0.0F);
    }
    // The 10 ms mean square decays before the RMS envelope is free to fall, which delays the release slightly.
    EXPECT_NEAR(toDecibels(gain.getGain(ScopeGainChoice::automatic)), gainOf(settledLevel * std::exp(-1.0)), 0.1F);
}

TEST(ScopeGainTests, HoldsWhileTheLevelIsFarBelowTheRadius)
{
    ScopeGain silent(SAMPLE_RATE);
    followSine(silent, SAMPLE_RATE, 0.0, 1.0);
    EXPECT_NEAR(silent.getGain(ScopeGainChoice::automatic), 1.0F, 1.0e-6F);
    // 0.0009 is 61 dB below the radius and 0.0011 is 59 dB below it.
    followSine(silent, SAMPLE_RATE, 0.0009, 1.0);
    EXPECT_NEAR(silent.getGain(ScopeGainChoice::automatic), 1.0F, 1.0e-6F);
    followSine(silent, SAMPLE_RATE, 0.0011, 1.0);
    EXPECT_NEAR(silent.getGain(ScopeGainChoice::automatic), LARGEST_GAIN, 1.0e-4F);
}

TEST(ScopeGainTests, NonFiniteSamplesLeaveTheGainUnchanged)
{
    ScopeGain gain(SAMPLE_RATE);
    followSine(gain, SAMPLE_RATE, 0.25, 0.5);
    const float before = gain.getGain(ScopeGainChoice::automatic);
    for (const float invalid : {NOT_A_NUMBER, INFINITE, -INFINITE}) {
        followMono(gain, invalid);
        gain.follow({.x = invalid, .y = 0.0F});
        gain.follow({.x = 0.0F, .y = invalid});
    }
    EXPECT_NEAR(gain.getGain(ScopeGainChoice::automatic), before, 0.0F);
    followSine(gain, SAMPLE_RATE, 0.25, 0.5);
    EXPECT_NEAR(toDecibels(gain.getGain(ScopeGainChoice::automatic)), toDecibels(before), 0.1F);
}

TEST(ScopeGainTests, FollowsTheSameCurveInSecondsAtEverySampleRate)
{
    constexpr double lowRate {44'100.0};
    constexpr double highRate {96'000.0};
    ScopeGain low(lowRate);
    ScopeGain high(highRate);
    // Each 10 ms step holds whole cycles of the sine, so its phase continues across the steps.
    constexpr double step {0.01};
    for (int index = 0; index < 300; ++index) {
        const double amplitude = index < 50 ? 0.5 : 0.05;
        followSine(low, lowRate, amplitude, step);
        followSine(high, highRate, amplitude, step);
        ASSERT_NEAR(
            toDecibels(low.getGain(ScopeGainChoice::automatic)),
            toDecibels(high.getGain(ScopeGainChoice::automatic)),
            0.1F
        ) << "after "
          << (index + 1) * step << " seconds";
    }
}

/// Reading the gain after every block, as the display does once per frame, gives what reading it only at the end does.
TEST(ScopeGainTests, IsTheSameForAnyBlockSplit)
{
    EXPECT_TRUE(rc::check([] {
        constexpr std::size_t samples {4096};
        std::vector<float> signal(samples);
        for (std::size_t index = 0; index < samples; ++index) {
            const double phase = 2.0 * std::numbers::pi * 1000.0 * static_cast<double>(index) / SAMPLE_RATE;
            const double amplitude = index < samples / 2 ? 0.5 : 0.05;
            signal[index] = static_cast<float>(amplitude * std::sin(phase));
        }
        ScopeGain whole(SAMPLE_RATE);
        for (const float sample : signal) {
            followMono(whole, sample);
        }
        ScopeGain split(SAMPLE_RATE);
        float last {0.0F};
        std::span<const float> remaining(signal);
        while (!remaining.empty()) {
            const auto block = std::min(*rc::gen::inRange<std::size_t>(1, 1025), remaining.size());
            for (const float sample : remaining.first(block)) {
                followMono(split, sample);
            }
            last = split.getGain(ScopeGainChoice::automatic);
            remaining = remaining.subspan(block);
        }
        RC_ASSERT(std::abs(last - whole.getGain(ScopeGainChoice::automatic)) <= 0.0F);
    }));
}

TEST(ScopeGainTests, StaysWithinItsBoundsForAnyFiniteInput)
{
    EXPECT_TRUE(rc::check([] {
        ScopeGain gain(SAMPLE_RATE);
        const auto count = *rc::gen::inRange(1, 200);
        for (int index = 0; index < count; ++index) {
            if (const auto point = projectLissajous(generateFinite(), generateFinite())) {
                gain.follow(*point);
            }
            const float current = gain.getGain(ScopeGainChoice::automatic);
            RC_ASSERT(current >= 1.0F);
            RC_ASSERT(current <= LARGEST_GAIN * 1.000'001F);
        }
    }));
}
}  // namespace esgrove::ms_control::test
