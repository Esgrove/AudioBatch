/// Tests how wide the scope draws a signal: its particles go through the passes of the renderer offscreen,
/// with the look of the scope, and the tests measure the picture.

#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/tests/ParticlePictureSupport.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#include "plugin-shared/ui/Theme.h"
#include "scope/ScopeEngine.h"
#include "scope/ScopeParticles.h"
#include "scope/ScopeSettings.h"

#include <gtest/gtest.h>

#include <juce_audio_basics/juce_audio_basics.h>
#include <juce_graphics/juce_graphics.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdlib>
#include <numbers>
#include <utility>
#include <vector>

namespace esgrove::ms_control::test
{
using plugin_shared::ParticleRenderMode;
using plugin_shared::test::createOffscreenParticles;
using plugin_shared::test::ParticlePicture;

namespace
{
/// Sample rate of the signals.
constexpr double SAMPLE_RATE {48'000.0};
/// Samples of the persistence, which hold the energy that a steady signal keeps in a fading picture.
constexpr auto SAMPLE_COUNT {static_cast<std::size_t>(plugin_shared::DEFAULT_PERSISTENCE_SECONDS * SAMPLE_RATE)};
/// Frequency of the signals, which shares no short period with the sample rate.
constexpr double SINE_FREQUENCY {997.0};
/// Side of the square plot in logical pixels, as high as the one that the particle weights were chosen in.
constexpr int PLOT_SIDE {static_cast<int>(REFERENCE_PLOT_HEIGHT)};
/// Smallest difference of a channel from the background that is visible, above the noise that hides banding.
constexpr int VISIBLE_DIFFERENCE {8};

/// The display scales that the look has to hold at.
constexpr std::array SCALES {1.0F, 1.5F, 2.0F};
/// The renderings that draw particles.
constexpr std::array MODES {ParticleRenderMode::particles, ParticleRenderMode::solid};
/// Levels of the signals in dBFS, loudest first.
constexpr std::array LEVELS {0.0, -10.0, -20.0, -30.0};

/// Draws a steady stereo sine and returns the picture, or an empty one without a device that can draw it.
/// The Side has a share of the amplitude of the Mid, a quarter of a period apart, and 0 is mono.
ParticlePicture pictureOf(
    const double midDecibels,
    const double sideShare,
    const ParticleRenderMode mode,
    const float scale,
    const ScopeTrace trace = ScopeTrace::dots
)
{
    const auto particles = createOffscreenParticles(SCOPE_RENDERER_STYLE);
    if (particles == nullptr) {
        ADD_FAILURE() << "No device can draw the picture";
        return {};
    }
    std::vector<float> left(SAMPLE_COUNT);
    std::vector<float> right(SAMPLE_COUNT);
    const double amplitude = juce::Decibels::decibelsToGain(midDecibels);
    for (std::size_t index = 0; index < SAMPLE_COUNT; ++index) {
        const double phase = 2.0 * std::numbers::pi * SINE_FREQUENCY * static_cast<double>(index) / SAMPLE_RATE;
        const double middle = amplitude * std::sin(phase);
        const double difference = amplitude * sideShare * std::cos(phase);
        left.at(index) = static_cast<float>(middle + difference);
        right.at(index) = static_cast<float>(middle - difference);
    }
    ScopeParticleBuilder builder(SAMPLE_RATE);
    const auto drawn = builder.build(left, right, {.trace = trace});
    const plugin_shared::ParticleWork work {
        .frame = {.plotInSurface = {}, .mode = mode},
        .particles = {drawn.begin(), drawn.end()},
    };
    const int side = juce::roundToInt(static_cast<float>(PLOT_SIDE) * scale);
    auto picture = particles->draw(work, side, side, scale);
    EXPECT_TRUE(picture.has_value());
    return std::move(picture).value_or(ParticlePicture {});
}

/// Returns how far the picture reaches from the vertical centre line on either side, in logical pixels,
/// in the row through the origin, where a signal of any level draws.
double reachOf(const ParticlePicture& picture, const float scale)
{
    const juce::Colour background(plugin_shared::PLOT_BACKGROUND);
    double reach = 0.0;
    const double centre = picture.width * 0.5;
    for (int column = 0; column < picture.width; ++column) {
        const auto& pixel = picture.at(column, picture.height / 2);
        const int difference = std::max({
            std::abs(pixel[0] - background.getRed()),
            std::abs(pixel[1] - background.getGreen()),
            std::abs(pixel[2] - background.getBlue()),
        });
        if (difference > VISIBLE_DIFFERENCE) {
            reach = std::max(reach, std::abs(column + 0.5 - centre) + 0.5);
        }
    }
    return reach / static_cast<double>(scale);
}
}  // namespace

TEST(ScopePicture, MonoStaysAThinLineAtEveryLevel)
{
    for (const auto mode : MODES) {
        for (const float scale : SCALES) {
            for (const auto trace : {ScopeTrace::dots, ScopeTrace::connected}) {
                std::vector<double> reaches;
                reaches.reserve(LEVELS.size());
                for (const double level : LEVELS) {
                    reaches.push_back(reachOf(pictureOf(level, 0.0, mode, scale, trace), scale));
                }
                const auto [narrowest, widest] = std::ranges::minmax(reaches);
                EXPECT_GT(narrowest, 0.0);
                EXPECT_LE(widest, 6.0);
                EXPECT_LE(widest - narrowest, 1.5);
            }
        }
    }
}

TEST(ScopePicture, SideWidensTheLine)
{
    for (const auto mode : MODES) {
        for (const float scale : SCALES) {
            for (const double side : {0.03, 0.1}) {
                const double mono = reachOf(pictureOf(-3.0, 0.0, mode, scale), scale);
                const double wide = reachOf(pictureOf(-3.0, side, mode, scale), scale);
                EXPECT_GT(wide, mono + 2.0);
            }
        }
    }
}
}  // namespace esgrove::ms_control::test
