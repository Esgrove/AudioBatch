/// Tests the position histogram of the stereo scope with the single-tier analysis of analytical signals:
/// the place, level, and colour readings of sines, the averaging over the persistence, and its total power.

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "scope/ScopeHistogram.h"

#include <gtest/gtest.h>

#include <juce_audio_basics/juce_audio_basics.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <iterator>
#include <numbers>
#include <rapidcheck.h>
#include <span>
#include <vector>

namespace esgrove::ms_control::test
{
using plugin_shared::SpectralPoint;

namespace
{
/// Sample rate of the analyzed signals.
constexpr double SAMPLE_RATE {48'000.0};
/// Samples of each analyzed signal, two windows of the single tier, so the last frame holds only the signal.
constexpr std::size_t SIGNAL_SAMPLES {16'384};
/// Hop of the single tier at SAMPLE_RATE, in seconds.
constexpr double FRAME_SECONDS {1024.0 / SAMPLE_RATE};

/// The channel amplitudes of a sine and the place of its peak.
struct SinePlace final {
    /// Amplitude of the left channel.
    double left {0.0};
    /// Amplitude of the right channel.
    double right {0.0};
    /// Expected index of the highest place.
    std::size_t place {0};
};

/// Returns the points of the last frame of a sine whose channels have the given amplitudes.
std::vector<SpectralPoint> sineFrame(const double leftAmplitude, const double rightAmplitude, const double frequency)
{
    std::vector<float> left;
    std::vector<float> right;
    for (std::size_t index = 0; index < SIGNAL_SAMPLES; ++index) {
        const double value = std::sin(2.0 * std::numbers::pi * frequency * static_cast<double>(index) / SAMPLE_RATE);
        left.push_back(static_cast<float>(leftAmplitude * value));
        right.push_back(static_cast<float>(rightAmplitude * value));
    }
    plugin_shared::SpatialAnalyzer analyzer(plugin_shared::SINGLE_TIER_LAYOUTS);
    analyzer.prepare(SAMPLE_RATE);
    std::vector<SpectralPoint> latest;
    analyzer.setFrameCallback(
        [&latest](const std::span<const SpectralPoint> points, const plugin_shared::SpectralFrameInfo& /*frame*/) {
            latest.assign(points.begin(), points.end());
        }
    );
    analyzer.pushSamples(left, right);
    return latest;
}

/// Returns the settled places of one repeated frame.
ScopeHistogramBins settledBins(const std::span<const SpectralPoint> points)
{
    ScopeHistogram histogram;
    // One step much longer than the persistence reaches the average.
    histogram.addFrame(points, 100.0);
    return histogram.getBins();
}

/// Returns the index of the highest place.
std::size_t highestPlace(const ScopeHistogramBins& bins)
{
    const auto highest = std::ranges::max_element(bins, {}, &ScopeHistogramBin::level);
    return static_cast<std::size_t>(std::ranges::distance(bins.begin(), highest));
}
}  // namespace

/// Full left is the first place, the centre the middle one, and full right the last one.
TEST(ScopeHistogramTests, PeaksAtThePlaceOfASine)
{
    for (const auto& [left, right, place] :
         std::array {
             SinePlace {.left = 0.25, .right = 0.0, .place = 0},
             SinePlace {.left = 0.25, .right = 0.25, .place = SCOPE_HISTOGRAM_BINS / 2},
             SinePlace {.left = 0.25, .right = -0.25, .place = SCOPE_HISTOGRAM_BINS / 2},
             SinePlace {.left = 0.0, .right = 0.25, .place = SCOPE_HISTOGRAM_BINS - 1},
         })
    {
        EXPECT_EQ(highestPlace(settledBins(sineFrame(left, right, 1500.0))), place);
    }
    // A sine that is louder on the left peaks between the centre and the left edge.
    const auto panned = highestPlace(settledBins(sineFrame(0.25, 0.125, 1500.0)));
    EXPECT_GT(panned, 0U);
    EXPECT_LT(panned, SCOPE_HISTOGRAM_BINS / 2);
}

/// A sine in one channel reads its peak level, wherever its frequency lies between the transform bins.
TEST(ScopeHistogramTests, ASineReadsItsLevel)
{
    for (const double decibels : {0.0, -12.0, -40.0}) {
        for (const double frequency : {1500.0, 997.0}) {
            const auto bins = settledBins(sineFrame(juce::Decibels::decibelsToGain(decibels), 0.0, frequency));
            EXPECT_NEAR(10.0 * std::log10(static_cast<double>(bins.front().level)), decibels, 0.05);
            EXPECT_NEAR(static_cast<double>(bins.front().frequency), frequency, 2.0);
        }
    }
}

TEST(ScopeHistogramTests, ReadsThePhaseOfTheContent)
{
    constexpr auto centre = SCOPE_HISTOGRAM_BINS / 2;
    EXPECT_NEAR(settledBins(sineFrame(0.25, 0.25, 1500.0)).at(centre).coherence, 1.0F, 1.0e-3F);
    EXPECT_NEAR(settledBins(sineFrame(0.25, -0.25, 1500.0)).at(centre).coherence, -1.0F, 1.0e-3F);
}

/// After one persistence the level has fallen by the factor e, and as much of a new level is reached.
TEST(ScopeHistogramTests, AveragesOverThePersistence)
{
    const auto points = sineFrame(0.25, 0.25, 1500.0);
    const float settled = std::ranges::max(settledBins(points), {}, &ScopeHistogramBin::level).level;
    for (const double persistence : {0.05, 0.3, 3.0}) {
        ScopeHistogram histogram;
        histogram.setPersistence(persistence);
        const auto highest
            = [&histogram] { return std::ranges::max(histogram.getBins(), {}, &ScopeHistogramBin::level).level; };
        histogram.addFrame(points, persistence);
        EXPECT_NEAR(highest() / settled, 1.0F - std::exp(-1.0F), 1.0e-4F);
        const float before = highest();
        histogram.decay(persistence);
        EXPECT_NEAR(highest() / before, std::exp(-1.0F), 1.0e-4F);
        // A silent frame fades like the time it covers.
        const float faded = highest();
        histogram.addFrame({}, FRAME_SECONDS);
        EXPECT_NEAR(highest() / faded, std::exp(-static_cast<float>(FRAME_SECONDS / persistence)), 1.0e-4F);
        histogram.clear();
        EXPECT_FLOAT_EQ(highest(), 0.0F);
    }
}

/// Any content gives finite readings inside the ranges of its points, on both edges and everywhere between.
TEST(ScopeHistogramTests, ReadingsStayWithinTheirContent)
{
    EXPECT_TRUE(rc::check([] {
        const auto share = [](const int lowest, const int highest) {
            return static_cast<float>(*rc::gen::inRange(lowest, highest + 1)) * 1.0e-3F;
        };
        std::vector<SpectralPoint> points(*rc::gen::inRange<std::size_t>(1, 20));
        double total {0.0};
        for (auto& point : points) {
            point = {
                .frequency = 20.0F + share(0, 1000) * 19'980.0F,
                .position = share(-1000, 1000),
                .level = share(1, 2000),
                .coherence = share(-1000, 1000),
            };
            total += static_cast<double>(point.level);
        }
        const auto [lowest, highest] = std::ranges::minmax(points, {}, &SpectralPoint::frequency);
        double sum {0.0};
        for (const auto& bin : settledBins(points)) {
            RC_ASSERT(std::isfinite(bin.level) && bin.level >= 0.0F);
            RC_ASSERT(std::abs(bin.coherence) <= 1.0F + 1.0e-5F);
            if (bin.level > 0.0F) {
                RC_ASSERT(bin.frequency >= lowest.frequency * 0.9999F && bin.frequency <= highest.frequency * 1.0001F);
            }
            sum += static_cast<double>(bin.level);
        }
        RC_ASSERT(sum > 0.0);
        RC_ASSERT(sum <= total * 2.0);
    }));
}
}  // namespace esgrove::ms_control::test
