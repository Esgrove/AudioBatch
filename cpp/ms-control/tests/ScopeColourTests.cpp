/// Tests the stereo scope's colours against analytical signals:
/// the band split and its band colours, the short-term correlation of the phase colours,
/// the level ramp and the alert colour of both themes, non-finite samples, and a RapidCheck property of block splits.

#include "plugin-shared/tests/ThemeTestSupport.h"
#include "plugin-shared/ui/particles/ParticleColours.h"
#include "plugin-shared/ui/Theme.h"
#include "scope/ScopeColours.h"
#include "scope/ScopeSettings.h"

#include <gtest/gtest.h>

#include <juce_audio_basics/juce_audio_basics.h>
#include <juce_core/juce_core.h>
#include <juce_graphics/juce_graphics.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <limits>
#include <numbers>
#include <rapidcheck.h>
#include <utility>
#include <vector>

namespace esgrove::ms_control::test
{
using plugin_shared::LinearColour;

namespace
{
/// Sample rate of the tests that do not compare rates.
constexpr double SAMPLE_RATE {48'000.0};
/// Largest channel error of an analytical colour.
constexpr float COLOUR_TOLERANCE {1.0e-3F};
/// Every colour scheme.
constexpr std::array ALL_COLOURS {ScopeColours::level, ScopeColours::frequency, ScopeColours::phase};
/// Non-finite sample values.
constexpr float INFINITE {std::numeric_limits<float>::infinity()};
constexpr float NOT_A_NUMBER {std::numeric_limits<float>::quiet_NaN()};

/// Returns a colouring that uses the given scheme from its first sample.
ScopeColouring makeColouring(const ScopeColours colours, const double sampleRate = SAMPLE_RATE)
{
    ScopeColouring colouring(sampleRate);
    colouring.setColours(colours);
    return colouring;
}

/// Returns one sample of a sine that starts at phase zero.
float sine(const int sample, const double frequency, const double amplitude, const double sampleRate = SAMPLE_RATE)
{
    return static_cast<float>(amplitude * std::sin(2.0 * std::numbers::pi * frequency * sample / sampleRate));
}

/// Returns what a colouring draws for one sample as a copy that outlives the next call.
std::vector<ColouredSample> processed(ScopeColouring& colouring, const float left, const float right)
{
    const auto samples = colouring.process(left, right);
    return {samples.begin(), samples.end()};
}

/// Returns the only colour of a sample. Fails and returns black when the sample gives another number of colours.
LinearColour onlyColour(ScopeColouring& colouring, const float left, const float right)
{
    const auto samples = colouring.process(left, right);
    EXPECT_EQ(samples.size(), 1U);
    return samples.size() == 1 ? samples.front().colour : LinearColour {};
}

/// Returns the phase colour after 100 ms of a 1 kHz sine with the given channel amplitudes.
LinearColour settledPhaseColour(const double leftAmplitude, const double rightAmplitude)
{
    auto colouring = makeColouring(ScopeColours::phase);
    LinearColour colour;
    for (int sample = 0; sample < 4800; ++sample) {
        colour = onlyColour(colouring, sine(sample, 1000.0, leftAmplitude), sine(sample, 1000.0, rightAmplitude));
    }
    return colour;
}

/// Checks every channel of a colour.
void expectColour(const LinearColour& actual, const LinearColour& expected, const float tolerance = COLOUR_TOLERANCE)
{
    EXPECT_NEAR(actual.red, expected.red, tolerance);
    EXPECT_NEAR(actual.green, expected.green, tolerance);
    EXPECT_NEAR(actual.blue, expected.blue, tolerance);
}

/// Returns whether two results draw the same samples in the same colours, bit for bit.
bool identical(const std::vector<ColouredSample>& first, const std::vector<ColouredSample>& second)
{
    return std::ranges::equal(first, second, [](const ColouredSample& one, const ColouredSample& other) {
        return juce::exactlyEqual(one.left, other.left) && juce::exactlyEqual(one.right, other.right)
            && juce::exactlyEqual(one.colour.red, other.colour.red)
            && juce::exactlyEqual(one.colour.green, other.colour.green)
            && juce::exactlyEqual(one.colour.blue, other.colour.blue);
    });
}
}  // namespace

TEST(ScopeColourTests, SinesFallIntoTheirBands)
{
    constexpr std::array<double, SCOPE_BAND_COUNT> frequencies {60.0, 1000.0, 10'000.0};
    for (const double sampleRate : {44'100.0, 48'000.0, 96'000.0}) {
        for (std::size_t expected = 0; expected < frequencies.size(); ++expected) {
            auto colouring = makeColouring(ScopeColours::frequency, sampleRate);
            std::array<double, SCOPE_BAND_COUNT> energies {};
            const double frequency = frequencies.at(expected);
            for (int sample = 0; sample < static_cast<int>(sampleRate); ++sample) {
                const auto samples = colouring.process(
                    sine(sample, frequency, 0.5, sampleRate), sine(sample, frequency, -0.25, sampleRate)
                );
                ASSERT_EQ(samples.size(), SCOPE_BAND_COUNT);
                for (std::size_t band = 0; band < SCOPE_BAND_COUNT; ++band) {
                    energies.at(band) += std::pow(static_cast<double>(samples[band].left), 2)
                        + std::pow(static_cast<double>(samples[band].right), 2);
                }
            }
            const double total = energies[0] + energies[1] + energies[2];
            EXPECT_GE(energies.at(expected), 0.9 * total) << frequency << " Hz at " << sampleRate;
            // The bands keep the level of the sine and the ratio of its channels.
            EXPECT_NEAR(energies.at(expected) / sampleRate, 0.5 * (0.25 + 0.0625), 0.02);
        }
    }
}

TEST(ScopeColourTests, BandColoursAddToWhite)
{
    auto colouring = makeColouring(ScopeColours::frequency);
    const auto samples = colouring.process(0.5F, 0.5F);
    ASSERT_EQ(samples.size(), SCOPE_BAND_COUNT);
    LinearColour sum;
    for (const auto& sample : samples) {
        sum.red += sample.colour.red;
        sum.green += sample.colour.green;
        sum.blue += sample.colour.blue;
    }
    expectColour(sum, {.red = 1.0F, .green = 1.0F, .blue = 1.0F}, 1.0e-6F);
    // Each band leads the channel of its palette colour: red bass, green mids, and blue highs.
    EXPECT_GT(samples[0].colour.red, 0.5F);
    EXPECT_GT(samples[1].colour.green, 0.5F);
    EXPECT_GT(samples[2].colour.blue, 0.5F);
}

TEST(ScopeColourTests, PhaseColoursFollowThePolarity)
{
    expectColour(settledPhaseColour(0.5, 0.5), plugin_shared::phaseColour(1.0F));
    expectColour(settledPhaseColour(0.5, -0.5), plugin_shared::phaseColour(-1.0F));
    // A single channel and silence have no correlation.
    expectColour(settledPhaseColour(0.5, 0.0), plugin_shared::phaseColour(0.0F));
    expectColour(settledPhaseColour(0.0, 0.0), plugin_shared::phaseColour(0.0F));
}

/// One time constant after a polarity flip the old polarity still weighs 1/e, so the correlation is 2/e - 1.
TEST(ScopeColourTests, PhaseColoursFollowWithinTenMilliseconds)
{
    auto colouring = makeColouring(ScopeColours::phase);
    LinearColour colour;
    for (int sample = 0; sample < 5280; ++sample) {
        const float left = sine(sample, 1000.0, 0.5);
        colour = onlyColour(colouring, left, sample < 4800 ? left : -left);
    }
    expectColour(colour, plugin_shared::phaseColour(static_cast<float>(2.0 / std::numbers::e - 1.0)), 0.02F);
}

TEST(ScopeColourTests, SamplesFromMinusOneDecibelHaveTheAlertColourOfTheTheme)
{
    for (const auto theme : {plugin_shared::Theme::dark, plugin_shared::Theme::light}) {
        const plugin_shared::test::ScopedTheme scopedTheme(theme);
        const juce::Colour alert(plugin_shared::paletteOf(theme).alert);
        const LinearColour expected {
            .red = alert.getFloatRed(),
            .green = alert.getFloatGreen(),
            .blue = alert.getFloatBlue(),
        };
        auto colouring = makeColouring(ScopeColours::level);
        // -1 dBFS is 0.89125.
        for (const auto& [left, right] : {std::pair {0.892F, 0.0F}, {0.0F, -0.892F}, {1.0F, 1.0F}, {-4.0F, 0.1F}}) {
            expectColour(plugin_shared::toSrgb(onlyColour(colouring, left, right)), expected);
        }
        const auto below = plugin_shared::toSrgb(onlyColour(colouring, 0.89F, 0.89F));
        EXPECT_GT(std::abs(below.green - expected.green), 0.1F);
    }
}

TEST(ScopeColourTests, LevelColoursRunFromBlueThroughGreenToAmber)
{
    auto colouring = makeColouring(ScopeColours::level);
    const LinearColour quietest = plugin_shared::fromSrgb({.red = 0.08F, .green = 0.1F, .blue = 0.35F});
    expectColour(onlyColour(colouring, 0.0F, 0.0F), quietest, 1.0e-6F);
    expectColour(onlyColour(colouring, 0.001F, 0.0F), quietest);
    expectColour(
        onlyColour(colouring, 0.0F, -0.89F), plugin_shared::fromSrgb({.red = 1.0F, .green = 0.72F, .blue = 0.08F})
    );
    const auto quiet = onlyColour(colouring, juce::Decibels::decibelsToGain(-42.0F), 0.0F);
    EXPECT_GT(quiet.blue, quiet.green);
    EXPECT_GT(quiet.green, quiet.red);
    const auto middle = onlyColour(colouring, juce::Decibels::decibelsToGain(-16.0F), 0.0F);
    EXPECT_GT(middle.green, middle.red);
    EXPECT_GT(middle.green, middle.blue);
    const auto loud = onlyColour(colouring, juce::Decibels::decibelsToGain(-6.0F), 0.0F);
    EXPECT_GT(loud.red, loud.green);
    EXPECT_GT(loud.green, loud.blue);
}

/// Levels 6 dB apart have clearly different colours over the range of music.
TEST(ScopeColourTests, TypicalLevelsHaveDistinctColours)
{
    auto colouring = makeColouring(ScopeColours::level);
    LinearColour previous = onlyColour(colouring, juce::Decibels::decibelsToGain(-42.0F), 0.0F);
    for (const float decibels : {-36.0F, -30.0F, -24.0F, -18.0F, -12.0F, -6.0F}) {
        const auto colour = onlyColour(colouring, juce::Decibels::decibelsToGain(decibels), 0.0F);
        const float difference = std::abs(colour.red - previous.red) + std::abs(colour.green - previous.green)
            + std::abs(colour.blue - previous.blue);
        EXPECT_GT(difference, 0.25F) << decibels << " dB";
        previous = colour;
    }
}

TEST(ScopeColourTests, NonFiniteSamplesDrawNothingAndLeaveNoTrace)
{
    for (const auto colours : ALL_COLOURS) {
        auto clean = makeColouring(colours);
        auto disturbed = makeColouring(colours);
        for (int sample = 0; sample < 2000; ++sample) {
            if (sample % 100 == 50) {
                for (const float invalid : {NOT_A_NUMBER, INFINITE, -INFINITE}) {
                    EXPECT_TRUE(disturbed.process(invalid, 0.5F).empty());
                    EXPECT_TRUE(disturbed.process(0.5F, invalid).empty());
                }
            }
            const float left = sine(sample, 300.0, 0.95);
            const float right = sine(sample, 500.0, 0.5);
            ASSERT_TRUE(identical(processed(clean, left, right), processed(disturbed, left, right)));
        }
    }
}

TEST(ScopeColourTests, ANewSchemeStartsWithoutHistory)
{
    for (const auto colours : {ScopeColours::frequency, ScopeColours::phase}) {
        auto fresh = makeColouring(colours);
        auto switched = makeColouring(colours);
        for (int sample = 0; sample < 100; ++sample) {
            EXPECT_FALSE(switched.process(0.8F, -0.8F).empty());
        }
        switched.setColours(ScopeColours::level);
        switched.setColours(colours);
        EXPECT_TRUE(identical(processed(fresh, 0.1F, 0.2F), processed(switched, 0.1F, 0.2F)));
    }
}

/// The display selects the scheme once per refresh, so a block boundary is a repeated selection of the same scheme.
TEST(ScopeColourTests, AreTheSameForAnyBlockSplit)
{
    EXPECT_TRUE(rc::check([] {
        for (const auto colours : ALL_COLOURS) {
            auto whole = makeColouring(colours);
            auto split = makeColouring(colours);
            int blockEnd {0};
            for (int sample = 0; sample < 2048; ++sample) {
                if (sample == blockEnd) {
                    split.setColours(colours);
                    blockEnd += *rc::gen::inRange(1, 513);
                }
                const float left = sine(sample, 300.0, 0.95);
                const float right = sine(sample, 5000.0, 0.5);
                RC_ASSERT(identical(processed(whole, left, right), processed(split, left, right)));
            }
        }
    }));
}
}  // namespace esgrove::ms_control::test
