/// Tests the frequency-domain scope displays with the single-tier analysis of analytical signals:
/// the directions and places of Polar level and Position histogram, their radius and height over the meter range,
/// their viewports, silence, their colours, and the spectral centre frequency of the Mid/Side history.

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/ui/gl/Particle.h"
#include "plugin-shared/ui/gl/ParticleColours.h"
#include "plugin-shared/ui/MeterRange.h"
#include "scope/ScopeColours.h"
#include "scope/ScopeHistory.h"
#include "scope/ScopeParticles.h"
#include "scope/ScopeSettings.h"
#include "scope/ScopeSpectralParticles.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <numbers>
#include <optional>
#include <rapidcheck.h>
#include <span>
#include <vector>

namespace esgrove::ms_control::test
{
using plugin_shared::LinearColour;
using plugin_shared::MeterRange;
using plugin_shared::Particle;
using plugin_shared::SpectralPoint;

namespace
{
/// Sample rate of the analyzed signals.
constexpr double SAMPLE_RATE {48'000.0};
/// Samples of each analyzed signal, two windows of the single tier, so the last frame holds only the signal.
constexpr std::size_t SIGNAL_SAMPLES {16'384};
/// Hop of the single tier at SAMPLE_RATE, in seconds.
constexpr double FRAME_SECONDS {1024.0 / SAMPLE_RATE};
/// A frequency in the centre of a transform bin, where the level of a sine reads without scalloping.
constexpr double BIN_FREQUENCY {1500.0};
/// A viewport in the middle of a wide plot, whose pixel aspect is 2:1,
/// so the half disc of Polar level fills it with a radius of half the plot height.
constexpr ScopeViewport WIDE_VIEWPORT {.x = 0.25F, .y = 0.25F, .width = 0.5F, .height = 0.5F, .plotAspect = 2.0F};
/// Both frequency-domain displays.
constexpr std::array SPECTRAL_DISPLAYS {ScopeDisplay::polarLevel, ScopeDisplay::positionHistogram};
/// Every colour scheme.
constexpr std::array SPECTRAL_COLOUR_SCHEMES {ScopeColours::level, ScopeColours::frequency, ScopeColours::phase};

/// A Polar level particle in the half disc of WIDE_VIEWPORT.
struct PolarPlace {
    /// Angle from the vertical in degrees, positive to the left.
    double degrees {0.0};
    /// Distance from the origin as a share of the radius of the half disc.
    double radius {0.0};
};

/// The channel amplitudes of a sine and the direction Polar level shows it in.
struct SineDirection {
    /// Amplitude of the left channel.
    double left {0.0};
    /// Amplitude of the right channel.
    double right {0.0};
    /// Expected angle from the vertical in degrees, positive to the left.
    double degrees {0.0};
};

/// The channel amplitudes of a sine and the place Position histogram shows it at.
struct SinePosition {
    /// Amplitude of the left channel.
    double left {0.0};
    /// Amplitude of the right channel.
    double right {0.0};
    /// Expected horizontal position as a share of the plot width.
    float across {0.0F};
};

/// Returns the points of the last single-tier frame of both channels.
std::vector<SpectralPoint> lastFrame(const std::span<const float> left, const std::span<const float> right)
{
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

/// Returns the points of a sine whose channels have the given amplitudes.
std::vector<SpectralPoint> sinePoints(
    const double leftAmplitude,
    const double rightAmplitude,
    const double frequency = BIN_FREQUENCY
)
{
    std::vector<float> left;
    std::vector<float> right;
    for (std::size_t index = 0; index < SIGNAL_SAMPLES; ++index) {
        const double value = std::sin(2.0 * std::numbers::pi * frequency * static_cast<double>(index) / SAMPLE_RATE);
        left.push_back(static_cast<float>(leftAmplitude * value));
        right.push_back(static_cast<float>(rightAmplitude * value));
    }
    return lastFrame(left, right);
}

/// Returns the particles of one frame.
std::vector<Particle> spectralParticles(
    const std::span<const SpectralPoint> points,
    const ScopeSpectralDrawing& drawing
)
{
    std::vector<Particle> particles;
    appendSpectralParticles(points, FRAME_SECONDS, drawing, particles);
    return particles;
}

/// Returns where a particle sits in the half disc of WIDE_VIEWPORT.
PolarPlace polarPlace(const Particle& particle)
{
    // Lengths in shares of the plot height.
    const double across = (0.5 - static_cast<double>(particle.x)) * 2.0;
    const double rise = 0.75 - static_cast<double>(particle.y);
    return {.degrees = std::atan2(across, rise) * 180.0 / std::numbers::pi, .radius = std::hypot(across, rise) / 0.5};
}

/// Returns the particles that are within a thousandth of the radius of the outermost one.
std::vector<PolarPlace> polarPeaks(const std::span<const Particle> particles)
{
    double largest {0.0};
    for (const auto& particle : particles) {
        largest = std::max(largest, polarPlace(particle).radius);
    }
    std::vector<PolarPlace> peaks;
    for (const auto& particle : particles) {
        if (const PolarPlace place = polarPlace(particle); place.radius > largest - 1.0e-3) {
            peaks.push_back(place);
        }
    }
    return peaks;
}

/// Returns the highest particle, the one of the loudest bin.
Particle highest(const std::span<const Particle> particles)
{
    return *std::ranges::min_element(particles, {}, &Particle::y);
}

/// Returns the colour of the particle of the loudest bin of a sine, without its weight.
LinearColour peakColour(const std::span<const SpectralPoint> points, const ScopeColours colours)
{
    const auto particle = highest(spectralParticles(
        points, {.viewport = WIDE_VIEWPORT, .display = ScopeDisplay::positionHistogram, .colours = colours}
    ));
    const auto weight = static_cast<float>(SCOPE_BIN_WEIGHT_PER_SECOND * FRAME_SECONDS);
    return {.red = particle.red / weight, .green = particle.green / weight, .blue = particle.blue / weight};
}

/// Expects two colours to agree within a tolerance per channel.
void expectSpectralColour(const LinearColour& actual, const LinearColour& expected, const float tolerance = 1.0e-3F)
{
    EXPECT_NEAR(actual.red, expected.red, tolerance);
    EXPECT_NEAR(actual.green, expected.green, tolerance);
    EXPECT_NEAR(actual.blue, expected.blue, tolerance);
}
}  // namespace

TEST(ScopeSpectralParticlesTests, PolarLevelPeaksInTheDirectionOfASine)
{
    const ScopeSpectralDrawing drawing {.viewport = WIDE_VIEWPORT, .display = ScopeDisplay::polarLevel};
    for (const auto& [left, right, degrees] :
         std::array {
             SineDirection {.left = 0.25, .right = 0.25, .degrees = 0.0},
             SineDirection {.left = 0.25, .right = 0.0, .degrees = 45.0},
             SineDirection {.left = 0.0, .right = 0.25, .degrees = -45.0},
         })
    {
        const auto peaks = polarPeaks(spectralParticles(sinePoints(left, right), drawing));
        ASSERT_FALSE(peaks.empty());
        for (const auto& peak : peaks) {
            EXPECT_NEAR(peak.degrees, degrees, 1.0);
        }
    }
}

/// A centred anti-phase sine points both ways along the horizontal, with half its weight on each side.
TEST(ScopeSpectralParticlesTests, PolarLevelSplitsACentredAntiPhaseSine)
{
    const auto particles
        = spectralParticles(sinePoints(0.25, -0.25), {.viewport = WIDE_VIEWPORT, .display = ScopeDisplay::polarLevel});
    const auto peaks = polarPeaks(particles);
    ASSERT_EQ(peaks.size() % 2, 0U);
    ASSERT_FALSE(peaks.empty());
    std::size_t leftCount {0};
    for (const auto& peak : peaks) {
        EXPECT_NEAR(std::abs(peak.degrees), 90.0, 1.0);
        leftCount += peak.degrees > 0.0 ? 1 : 0;
    }
    EXPECT_EQ(leftCount * 2, peaks.size());

    const auto mono
        = spectralParticles(sinePoints(0.25, 0.25), {.viewport = WIDE_VIEWPORT, .display = ScopeDisplay::polarLevel});
    ASSERT_EQ(particles.size(), 2 * mono.size());
    const auto outermost = [](const std::vector<Particle>& all) {
        return *std::ranges::max_element(all, {}, [](const Particle& particle) { return polarPlace(particle).radius; });
    };
    // The level colours of the two signals are the same, so only the weight differs.
    EXPECT_NEAR(outermost(particles).green * 2.0F, outermost(mono).green, 1.0e-3F);
}

TEST(ScopeSpectralParticlesTests, PositionHistogramPeaksAtThePlaceOfASine)
{
    const ScopeSpectralDrawing drawing {.viewport = WIDE_VIEWPORT, .display = ScopeDisplay::positionHistogram};
    for (const auto& [left, right, across] :
         std::array {
             SinePosition {.left = 0.25, .right = 0.25, .across = 0.5F},
             SinePosition {.left = 0.25, .right = 0.0, .across = 0.25F},
             SinePosition {.left = 0.0, .right = 0.25, .across = 0.75F},
             SinePosition {.left = 0.25, .right = -0.25, .across = 0.5F},
         })
    {
        const auto particles = spectralParticles(sinePoints(left, right), drawing);
        ASSERT_FALSE(particles.empty());
        EXPECT_NEAR(highest(particles).x, across, 1.0e-3F);
    }
}

/// The level of a bin is the power of both channels, so a full-scale sine in one channel reads 0 dB.
TEST(ScopeSpectralParticlesTests, ASineSitsAtTheMeterProportionOfItsLevel)
{
    for (const MeterRange range : {MeterRange {}, MeterRange {.minDb = -24, .maxDb = 12}}) {
        for (const float decibels : {-6.0F, -12.0F, -20.0F}) {
            for (const double frequency : {BIN_FREQUENCY, 997.0}) {
                const double amplitude = juce::Decibels::decibelsToGain(static_cast<double>(decibels));
                const auto points = sinePoints(amplitude, 0.0, frequency);
                const float expected = plugin_shared::peakMeterProportion(decibels, range);

                const auto bars = spectralParticles(
                    points, {.viewport = WIDE_VIEWPORT, .display = ScopeDisplay::positionHistogram, .meterRange = range}
                );
                ASSERT_FALSE(bars.empty());
                // A hundredth of the height, or of the radius.
                EXPECT_NEAR((0.75F - highest(bars).y) / 0.5F, expected, 0.01F);

                const auto peaks = polarPeaks(spectralParticles(
                    points, {.viewport = WIDE_VIEWPORT, .display = ScopeDisplay::polarLevel, .meterRange = range}
                ));
                ASSERT_FALSE(peaks.empty());
                EXPECT_NEAR(peaks.front().radius, expected, 0.01F);
            }
        }
    }
}

TEST(ScopeSpectralParticlesTests, BinsBelowTheRangeDrawNothingAndBinsAboveItSitAtTheEdge)
{
    constexpr MeterRange range {.minDb = -36, .maxDb = -24};
    for (const auto display : SPECTRAL_DISPLAYS) {
        const ScopeSpectralDrawing drawing {.viewport = WIDE_VIEWPORT, .display = display, .meterRange = range};
        // -40 dB, below the range.
        EXPECT_TRUE(spectralParticles(sinePoints(0.01, 0.0), drawing).empty());
        const auto loud = spectralParticles(sinePoints(1.0, 1.0), drawing);
        ASSERT_FALSE(loud.empty());
        if (display == ScopeDisplay::polarLevel) {
            EXPECT_NEAR(polarPeaks(loud).front().radius, 1.0, 1.0e-5);
        } else {
            EXPECT_NEAR(highest(loud).y, WIDE_VIEWPORT.y, 1.0e-6F);
        }
    }
}

TEST(ScopeSpectralParticlesTests, EveryParticleLiesInsideItsViewport)
{
    EXPECT_TRUE(rc::check([] {
        const auto share = [](const int lowest, const int highestValue) {
            return static_cast<float>(*rc::gen::inRange(lowest, highestValue)) * 1.0e-3F;
        };
        const ScopeSpectralDrawing drawing {
            .viewport = {
                .x = share(0, 500),
                .y = share(0, 500),
                .width = share(1, 500),
                .height = share(1, 500),
                .plotAspect = share(200, 5000),
            },
            .display = *rc::gen::elementOf(SPECTRAL_DISPLAYS),
            .colours = *rc::gen::elementOf(SPECTRAL_COLOUR_SCHEMES),
            .meterRange = *rc::gen::elementOf(std::array {MeterRange {}, MeterRange {.minDb = -60, .maxDb = -24}}),
        };
        // Independent channels with random gains reach every direction and both sides of the range.
        juce::Random random(*rc::gen::inRange(1, 1'000'000));
        const float leftGain = share(0, 4000);
        const float rightGain = share(-4000, 4000);
        std::vector<float> left;
        std::vector<float> right;
        for (std::size_t index = 0; index < SIGNAL_SAMPLES / 2; ++index) {
            left.push_back(leftGain * (random.nextFloat() * 2.0F - 1.0F));
            right.push_back(rightGain * (random.nextFloat() * 2.0F - 1.0F));
        }
        const auto& viewport = drawing.viewport;
        for (const auto& particle : spectralParticles(lastFrame(left, right), drawing)) {
            RC_ASSERT(particle.x >= viewport.x);
            RC_ASSERT(particle.x <= viewport.x + viewport.width);
            RC_ASSERT(particle.y >= viewport.y);
            RC_ASSERT(particle.y <= viewport.y + viewport.height);
        }
    }));
}

TEST(ScopeSpectralParticlesTests, SilenceGivesNoParticleAndNoCentreFrequency)
{
    const auto points = sinePoints(0.0, 0.0);
    for (const auto display : SPECTRAL_DISPLAYS) {
        EXPECT_TRUE(spectralParticles(points, {.viewport = WIDE_VIEWPORT, .display = display}).empty());
    }
    EXPECT_FALSE(spectralCentreFrequency(points).has_value());
}

TEST(ScopeSpectralParticlesTests, ParticlesAreAppended)
{
    const auto points = sinePoints(0.25, 0.25);
    std::vector<Particle> particles;
    appendSpectralParticles(points, FRAME_SECONDS, {.display = ScopeDisplay::polarLevel}, particles);
    const std::size_t polar = particles.size();
    appendSpectralParticles(points, FRAME_SECONDS, {.display = ScopeDisplay::positionHistogram}, particles);
    EXPECT_GT(polar, 0U);
    EXPECT_EQ(particles.size(), 2 * polar);
}

TEST(ScopeSpectralParticlesTests, EachColourSchemeColoursABinFromItsOwnProperty)
{
    // The level colour of a bin is that of a sample of the same level.
    ScopeColouring colouring(SAMPLE_RATE);
    expectSpectralColour(
        peakColour(sinePoints(0.1, 0.0), ScopeColours::level), colouring.process(0.1F, 0.0F).front().colour
    );

    // 1500 Hz is this share of the logarithmic axis from 20 Hz to 20 kHz.
    const auto share = static_cast<float>(std::log(BIN_FREQUENCY / 20.0) / std::log(1000.0));
    expectSpectralColour(
        peakColour(sinePoints(0.1, 0.1), ScopeColours::frequency), plugin_shared::frequencyColour(share)
    );

    expectSpectralColour(peakColour(sinePoints(0.1, 0.1), ScopeColours::phase), plugin_shared::phaseColour(1.0F));
    expectSpectralColour(peakColour(sinePoints(0.1, -0.1), ScopeColours::phase), plugin_shared::phaseColour(-1.0F));
}

TEST(ScopeSpectralParticlesTests, TheCentreFrequencyOfASineReachesTheHistory)
{
    const auto centre = spectralCentreFrequency(sinePoints(0.5, 0.25, 1000.0));
    ASSERT_TRUE(centre.has_value());
    EXPECT_NEAR(centre.value_or(0.0F), 1000.0F, 10.0F);

    ScopeHistory history(SAMPLE_RATE);
    history.setCentreFrequency(centre);
    for (int sample = 0; sample < 2400; ++sample) {
        history.follow(0.5F, 0.25F);
    }
    ASSERT_EQ(history.getSeries().size(), 1U);
    EXPECT_NEAR(history.getSeries().bucket(0).readings.at(CENTRE_FREQUENCY_READING).last, 1000.0F, 10.0F);
}

/// Two tones of equal power an octave to each side of 1 kHz average to it on the logarithmic axis,
/// while their mean in Hz would be 1250 Hz.
TEST(ScopeSpectralParticlesTests, TheCentreFrequencyIsAPowerWeightedLogarithmicMean)
{
    const std::array points {
        SpectralPoint {.frequency = 500.0F, .level = 0.1F},
        SpectralPoint {.frequency = 2000.0F, .level = 0.1F},
    };
    EXPECT_NEAR(spectralCentreFrequency(points).value_or(0.0F), 1000.0F, 0.01F);

    const std::array weighted {
        SpectralPoint {.frequency = 100.0F, .level = 0.3F},
        SpectralPoint {.frequency = 1600.0F, .level = 0.1F},
    };
    EXPECT_NEAR(spectralCentreFrequency(weighted).value_or(0.0F), 200.0F, 0.01F);
}
}  // namespace esgrove::ms_control::test
