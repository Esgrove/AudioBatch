/// Tests the particles of the time-domain scope displays:
/// their places in the viewport against analytical signals, their weights across sample rates, traces,
/// and the particle limit, their colours, and non-finite samples.

#include "plugin-shared/ui/particles/Particle.h"
#include "plugin-shared/ui/particles/ParticleColours.h"
#include "scope/ScopeColours.h"
#include "scope/ScopeParticles.h"
#include "scope/ScopeSettings.h"

#include <gtest/gtest.h>

#include <array>
#include <cmath>
#include <cstddef>
#include <limits>
#include <numbers>
#include <rapidcheck.h>
#include <span>
#include <vector>

namespace esgrove::ms_control::test
{
using plugin_shared::LinearColour;
using plugin_shared::Particle;

namespace
{
/// Sample rate of the tests that do not compare rates.
constexpr double SAMPLE_RATE {48'000.0};
/// Largest position error of an analytical particle, as a share of the plot.
constexpr float PLACE_TOLERANCE {1.0e-5F};
/// Both time-domain displays.
constexpr std::array DISPLAYS {ScopeDisplay::lissajous, ScopeDisplay::polarSample};
/// Both traces.
constexpr std::array TRACES {ScopeTrace::dots, ScopeTrace::connected};
/// Every colour scheme.
constexpr std::array COLOUR_SCHEMES {ScopeColours::level, ScopeColours::frequency, ScopeColours::phase};
/// A viewport in the middle of a wide plot, whose pixel aspect is 2:1.
constexpr ScopeViewport WIDE_VIEWPORT {.x = 0.25F, .y = 0.25F, .width = 0.5F, .height = 0.5F, .plotAspect = 2.0F};
/// An infinite sample value.
constexpr float INFINITE {std::numeric_limits<float>::infinity()};
/// A sample value that is not a number.
constexpr float NOT_A_NUMBER {std::numeric_limits<float>::quiet_NaN()};

/// Both channels of a test signal.
struct Signal {
    std::vector<float> left;
    std::vector<float> right;
};

/// Returns a sine whose channels have the given amplitudes.
Signal sine(
    const double leftAmplitude,
    const double rightAmplitude,
    const std::size_t samples = 4800,
    const double frequency = 1000.0,
    const double sampleRate = SAMPLE_RATE
)
{
    Signal signal;
    for (std::size_t index = 0; index < samples; ++index) {
        const double value = std::sin(2.0 * std::numbers::pi * frequency * static_cast<double>(index) / sampleRate);
        signal.left.push_back(static_cast<float>(leftAmplitude * value));
        signal.right.push_back(static_cast<float>(rightAmplitude * value));
    }
    return signal;
}

/// Returns the particles that a new builder makes of a signal.
std::vector<Particle> particlesOf(
    const Signal& signal,
    const ScopeDrawing& drawing,
    const ScopeColours colours = ScopeColours::level,
    const double sampleRate = SAMPLE_RATE
)
{
    ScopeParticleBuilder builder(sampleRate);
    builder.setColours(colours);
    const auto particles = builder.build(signal.left, signal.right, drawing);
    return {particles.begin(), particles.end()};
}

/// Returns the sum of the colour channels of all particles, which the weights scale.
double totalWeight(const std::span<const Particle> particles)
{
    double total {0.0};
    for (const auto& particle : particles) {
        total += static_cast<double>(particle.red) + static_cast<double>(particle.green)
            + static_cast<double>(particle.blue);
    }
    return total;
}

/// Returns a random share of the plot.
float generateShare(const int lowest, const int highest)
{
    return static_cast<float>(*rc::gen::inRange(lowest, highest)) * 1.0e-3F;
}
}  // namespace

TEST(ScopeParticlesTests, EveryParticleLiesInsideItsViewport)
{
    EXPECT_TRUE(rc::check([] {
        const ScopeDrawing drawing {
            .viewport = {
                .x = generateShare(0, 500),
                .y = generateShare(0, 500),
                .width = generateShare(1, 500),
                .height = generateShare(1, 500),
                .plotAspect = generateShare(200, 5000),
            },
            .display = *rc::gen::elementOf(DISPLAYS),
            .trace = *rc::gen::elementOf(TRACES),
            .gain = generateShare(1000, 30'000),
        };
        Signal signal;
        const auto count = *rc::gen::inRange(1, 600);
        for (int index = 0; index < count; ++index) {
            signal.left.push_back(generateShare(-2000, 2001));
            signal.right.push_back(generateShare(-2000, 2001));
        }
        const auto& viewport = drawing.viewport;
        for (const auto& particle : particlesOf(signal, drawing, *rc::gen::elementOf(COLOUR_SCHEMES))) {
            RC_ASSERT(particle.x >= viewport.x);
            RC_ASSERT(particle.x <= viewport.x + viewport.width);
            RC_ASSERT(particle.y >= viewport.y);
            RC_ASSERT(particle.y <= viewport.y + viewport.height);
        }
    }));
}

/// The wide viewport is as high in pixels as half its width,
/// so Lissajous uses a square in its middle and Polar sample all of it.
TEST(ScopeParticlesTests, MonoSingleChannelAndInvertedSignalsKeepTheirDirections)
{
    for (const auto display : DISPLAYS) {
        const bool polar = display == ScopeDisplay::polarSample;
        const float originY = polar ? 0.75F : 0.5F;
        const ScopeDrawing drawing {.viewport = WIDE_VIEWPORT, .display = display};
        // Returns a particle's offset from the origin in shares of the plot height, with `y` up.
        const auto across = [](const Particle& particle) { return (particle.x - 0.5F) * 2.0F; };
        const auto rise = [originY](const Particle& particle) { return originY - particle.y; };

        const auto mono = particlesOf(sine(0.5, 0.5), drawing);
        const auto left = particlesOf(sine(0.5, 0.0), drawing);
        const auto right = particlesOf(sine(0.0, 0.5), drawing);
        const auto inverted = particlesOf(sine(0.5, -0.5), drawing);
        for (const auto& particles : {mono, left, right, inverted}) {
            ASSERT_EQ(particles.size(), 4800U);
        }
        for (std::size_t index = 0; index < mono.size(); ++index) {
            EXPECT_NEAR(across(mono[index]), 0.0F, PLACE_TOLERANCE);
            EXPECT_NEAR(rise(left[index]), -across(left[index]), PLACE_TOLERANCE);
            EXPECT_NEAR(rise(right[index]), across(right[index]), PLACE_TOLERANCE);
            EXPECT_NEAR(rise(inverted[index]), 0.0F, PLACE_TOLERANCE);
        }
    }
}

/// A full-scale mono sample reaches the top of the display, a square or a half disc fitted to the viewport.
TEST(ScopeParticlesTests, FullScaleReachesTheEdgeOfTheDisplay)
{
    const Signal full {.left = {1.0F, -1.0F}, .right = {1.0F, 1.0F}};
    for (const auto display : DISPLAYS) {
        const auto particles = particlesOf(
            full,
            {.viewport = {.x = 0.0F, .y = 0.0F, .width = 1.0F, .height = 1.0F, .plotAspect = 4.0F}, .display = display}
        );
        ASSERT_EQ(particles.size(), 2U);
        EXPECT_NEAR(particles[0].x, 0.5F, PLACE_TOLERANCE);
        EXPECT_NEAR(particles[0].y, 0.0F, PLACE_TOLERANCE);
        // The inverted sample lies one display radius to the side, a quarter or half of the plot height.
        const bool polar = display == ScopeDisplay::polarSample;
        EXPECT_NEAR(std::abs(particles[1].x - 0.5F), polar ? 0.25F : 0.125F, PLACE_TOLERANCE);
        EXPECT_NEAR(particles[1].y, polar ? 1.0F : 0.5F, PLACE_TOLERANCE);
    }
}

/// A connected Polar sample trace that leaves the upper half comes back on the other side along the bottom edge.
TEST(ScopeParticlesTests, ConnectedTraceFillsSegmentsAndFoldsThePolarSample)
{
    const Signal mono {.left = {0.0F, 0.5F}, .right = {0.0F, 0.5F}};
    const auto trace = particlesOf(mono, {.trace = ScopeTrace::connected});
    ASSERT_EQ(trace.size(), 10U);
    for (std::size_t index = 2; index < trace.size(); ++index) {
        EXPECT_NEAR(trace[index - 1].y - trace[index].y, trace[1].y - trace[2].y, PLACE_TOLERANCE);
    }
    EXPECT_NEAR(trace[9].y, 0.25F, PLACE_TOLERANCE);

    const Signal crossing {.left = {-0.5F, -0.4F}, .right = {0.4F, 0.5F}};
    const auto folded = particlesOf(crossing, {.display = ScopeDisplay::polarSample, .trace = ScopeTrace::connected});
    ASSERT_GT(folded.size(), 2U);
    for (const auto& particle : folded) {
        EXPECT_GT(std::abs(particle.x - 0.5F), 0.2F);
    }
}

TEST(ScopeParticlesTests, TotalWeightFollowsAudioTimeAtEverySampleRateAndTrace)
{
    for (const auto colours : COLOUR_SCHEMES) {
        std::vector<double> totals;
        for (const double sampleRate : {44'100.0, 48'000.0, 96'000.0}) {
            for (const auto trace : TRACES) {
                const auto signal = sine(0.5, 0.25, static_cast<std::size_t>(sampleRate), 100.0, sampleRate);
                // Blocks of one display refresh stay below the particle limit.
                ScopeParticleBuilder builder(sampleRate);
                builder.setColours(colours);
                const auto block = static_cast<std::size_t>(sampleRate) / 100;
                double total {0.0};
                for (std::size_t start = 0; start < signal.left.size(); start += block) {
                    total += totalWeight(builder.build(
                        std::span(signal.left).subspan(start, block),
                        std::span(signal.right).subspan(start, block),
                        {.trace = trace}
                    ));
                }
                totals.push_back(total);
            }
        }
        for (const double total : totals) {
            EXPECT_NEAR(total, totals.front(), 0.01 * totals.front());
        }
    }
}

/// A constant full-scale signal keeps one level colour, so the total weight of one second of it is known.
TEST(ScopeParticlesTests, OneSecondOfOneColourWeighsTheNamedWeight)
{
    const Signal signal {.left = std::vector<float>(48'000, 1.0F), .right = std::vector<float>(48'000, 1.0F)};
    ScopeColouring colouring(SAMPLE_RATE);
    const auto colour = colouring.process(1.0F, 1.0F).front().colour;
    const double channels
        = static_cast<double>(colour.red) + static_cast<double>(colour.green) + static_cast<double>(colour.blue);
    ScopeParticleBuilder builder(SAMPLE_RATE);
    double total {0.0};
    for (std::size_t start = 0; start < signal.left.size(); start += 480) {
        total += totalWeight(
            builder.build(std::span(signal.left).subspan(start, 480), std::span(signal.right).subspan(start, 480), {})
        );
    }
    EXPECT_NEAR(total, SCOPE_PARTICLE_WEIGHT_PER_SECOND * channels, 0.01 * total);
}

/// A pane has the same weight for its area at every size, so the grid is as bright as a single display.
TEST(ScopeParticlesTests, WeightsFollowTheAreaOfTheDisplay)
{
    const auto signal = sine(0.5, 0.5, 480);
    for (const auto display : DISPLAYS) {
        const auto weight = [&signal, display](const ScopeViewport& viewport) {
            return totalWeight(particlesOf(signal, {.viewport = viewport, .display = display}));
        };
        const double whole = weight({});
        EXPECT_NEAR(weight({.width = 0.5F, .height = 0.5F}) / whole, 0.25, 1.0e-3);
        EXPECT_NEAR(weight({.plotHeight = 2.0F * REFERENCE_PLOT_HEIGHT}) / whole, 4.0, 1.0e-3);
    }
}

TEST(ScopeParticlesTests, MoreSamplesThanTheLimitKeepTheTotalWeight)
{
    const auto signal = sine(0.5, 0.25, 50'000, 997.0);
    for (const auto colours : COLOUR_SCHEMES) {
        for (const auto trace : TRACES) {
            const auto limited = particlesOf(signal, {.trace = trace}, colours);
            EXPECT_LE(limited.size(), MAX_SCOPE_PARTICLES);

            ScopeParticleBuilder builder(SAMPLE_RATE);
            builder.setColours(colours);
            double whole {0.0};
            for (std::size_t start = 0; start < signal.left.size(); start += 500) {
                whole += totalWeight(builder.build(
                    std::span(signal.left).subspan(start, 500),
                    std::span(signal.right).subspan(start, 500),
                    {.trace = trace}
                ));
            }
            EXPECT_NEAR(totalWeight(limited), whole, 0.01 * whole);
        }
    }
}

TEST(ScopeParticlesTests, ColourSchemesColourTheParticles)
{
    const auto weight = static_cast<float>(SCOPE_PARTICLE_WEIGHT_PER_SECOND / SAMPLE_RATE);
    const auto expectColour = [weight](const Particle& particle, const LinearColour& colour) {
        EXPECT_NEAR(particle.red, colour.red * weight, 1.0e-6F);
        EXPECT_NEAR(particle.green, colour.green * weight, 1.0e-6F);
        EXPECT_NEAR(particle.blue, colour.blue * weight, 1.0e-6F);
    };

    // In-phase and inverted sines have the ends of the phase colours.
    expectColour(particlesOf(sine(0.5, 0.5), {}, ScopeColours::phase).back(), plugin_shared::phaseColour(1.0F));
    expectColour(particlesOf(sine(0.5, -0.5), {}, ScopeColours::phase).back(), plugin_shared::phaseColour(-1.0F));

    // Each frequency sample draws the three bands, whose colours add to white.
    const auto bands = particlesOf(sine(0.5, 0.5), {}, ScopeColours::frequency);
    ASSERT_EQ(bands.size(), 4800 * SCOPE_BAND_COUNT);
    LinearColour sum;
    for (const auto& particle : std::span(bands).last(SCOPE_BAND_COUNT)) {
        sum.red += particle.red;
        sum.green += particle.green;
        sum.blue += particle.blue;
    }
    EXPECT_NEAR(sum.red, weight, 1.0e-6F);
    EXPECT_NEAR(sum.green, weight, 1.0e-6F);
    EXPECT_NEAR(sum.blue, weight, 1.0e-6F);

    // The level colour is the one the colouring gives for the same sample.
    ScopeColouring colouring(SAMPLE_RATE);
    const Signal one {.left = {0.1F}, .right = {-0.3F}};
    expectColour(particlesOf(one, {}).front(), colouring.process(0.1F, -0.3F).front().colour);
}

TEST(ScopeParticlesTests, NonFiniteSamplesGiveNoParticleAndBreakTheTrace)
{
    const Signal signal {
        .left = {-0.5F, NOT_A_NUMBER, 0.5F, INFINITE, -0.5F},
        .right = {-0.5F, 0.5F, 0.5F, 0.5F, -INFINITE},
    };
    for (const auto colours : COLOUR_SCHEMES) {
        const auto particles = particlesOf(signal, {.trace = ScopeTrace::connected}, colours);
        EXPECT_EQ(particles.size(), colours == ScopeColours::frequency ? 2 * SCOPE_BAND_COUNT : 2U);
    }
    EXPECT_TRUE(particlesOf({}, {}).empty());
}
}  // namespace esgrove::ms_control::test
