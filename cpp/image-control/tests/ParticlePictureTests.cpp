/// Tests the picture that the particle passes draw, offscreen and on the default graphics device.
/// The tests describe the picture with independent expectations, so they hold for every graphics backend.

#include "plugin-shared/tests/ParticlePictureSupport.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#include "plugin-shared/ui/Theme.h"

#include <gtest/gtest.h>

#include <juce_graphics/juce_graphics.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdlib>
#include <memory>
#include <numbers>
#include <optional>
#include <utility>
#include <vector>

namespace esgrove::image_control::test
{
using plugin_shared::Particle;
using plugin_shared::PARTICLE_CORE_SIGMA_PIXELS;
using plugin_shared::PARTICLE_SOLID_FIELD_GAIN;
using plugin_shared::PARTICLE_SOLID_HIGHLIGHT_END;
using plugin_shared::PARTICLE_SOLID_HIGHLIGHT_START;
using plugin_shared::PARTICLE_SOLID_LAYER_ALPHAS;
using plugin_shared::PARTICLE_SOLID_LAYER_COUNT;
using plugin_shared::ParticleRendererStyle;
using plugin_shared::ParticleRenderMode;
using plugin_shared::ParticleWork;
using plugin_shared::PLOT_BACKGROUND;
using plugin_shared::test::createOffscreenParticles;
using plugin_shared::test::OffscreenParticles;
using plugin_shared::test::ParticlePicture;
using plugin_shared::test::ParticlePixel;

namespace
{
constexpr int WIDTH {64};
constexpr int HEIGHT {48};
/// Largest change of an encoded channel by the noise that hides the banding, including rounding.
constexpr int NOISE_STEPS {1};

/// A look without glow, halos, or white highlights, so the energy of a pixel follows from its brightness.
constexpr ParticleRendererStyle PLAIN_STYLE {
    .exposure = 1.0F,
    .glowStrength = 0.0F,
    .haloWeight = 0.0F,
    .highlightMix = 0.0F,
};

/// Builds the work of one frame.
ParticleWork frameOf(
    std::vector<Particle> particles,
    const ParticleRenderMode mode = ParticleRenderMode::particles,
    const double fadeSeconds = 0.0,
    const double persistenceSeconds = 1.0
)
{
    return {
        .frame
        = {.plotInSurface = {}, .mode = mode, .fadeSeconds = fadeSeconds, .persistenceSeconds = persistenceSeconds},
        .particles = std::move(particles),
    };
}

/// Returns the largest difference of two values of a channel anywhere in two pictures of one size.
int largestDifference(const ParticlePicture& first, const ParticlePicture& second)
{
    EXPECT_EQ(first.pixels.size(), second.pixels.size());
    int largest = 0;
    for (std::size_t index = 0; index < std::min(first.pixels.size(), second.pixels.size()); ++index) {
        for (std::size_t channel = 0; channel < ParticlePixel {}.size(); ++channel) {
            const int difference = first.pixels.at(index).at(channel) - second.pixels.at(index).at(channel);
            largest = std::max(largest, std::abs(difference));
        }
    }
    return largest;
}

/// Expects a pixel to have a colour within the noise.
void expectColour(const ParticlePixel& pixel, const juce::Colour colour)
{
    EXPECT_NEAR(pixel[0], colour.getRed(), NOISE_STEPS);
    EXPECT_NEAR(pixel[1], colour.getGreen(), NOISE_STEPS);
    EXPECT_NEAR(pixel[2], colour.getBlue(), NOISE_STEPS);
    EXPECT_EQ(pixel[3], 255);
}

/// Decodes an sRGB value from 0 to 255 to linear light.
double linearOf(const double encoded)
{
    const double value = encoded / 255.0;
    return value <= 0.04045 ? value / 12.92 : std::pow((value + 0.055) / 1.055, 2.4);
}

/// Encodes linear light as an sRGB value from 0 to 255.
double encodedOf(const double linear)
{
    return 255.0 * (linear <= 0.0031308 ? linear * 12.92 : (1.055 * std::pow(linear, 1.0 / 2.4)) - 0.055);
}

/// Returns the light over the plot background that a red value from 0 to 255 shows, from 0 to 1.
double lightOf(const double encodedRed)
{
    const double background = linearOf(juce::Colour(PLOT_BACKGROUND).getRed());
    return (linearOf(encodedRed) - background) / (1.0 - background);
}

/// Returns the energy that a pixel of PLAIN_STYLE accumulated, which its tone curve maps to 1 − exp(−energy).
double energyOf(const ParticlePixel& pixel)
{
    return -std::log1p(-lightOf(pixel[0]));
}

/// A particle whose neighbouring pixels stay well inside the tone curve.
Particle whiteParticle(const float x, const float y)
{
    return {.x = x, .y = y, .red = 1.0F, .green = 1.0F, .blue = 1.0F};
}

/// Covers a plot with particles two pixels apart, whose sprites add up to one even energy.
std::vector<Particle> evenField(const int size, const double energy)
{
    constexpr double spacing = 2.0;
    const auto sigma = static_cast<double>(PARTICLE_CORE_SIGMA_PIXELS);
    // The sprites end at three spreads, where a square of them holds this share of the Gaussian.
    const double insideReach = std::pow(std::erf(3.0 / std::numbers::sqrt2), 2.0);
    const auto weight
        = static_cast<float>(energy * spacing * spacing / (2.0 * std::numbers::pi * sigma * sigma * insideReach));
    std::vector<Particle> particles;
    for (int row = 1; row < size; row += 2) {
        for (int column = 1; column < size; column += 2) {
            particles.push_back({
                .x = static_cast<float>(column) / static_cast<float>(size),
                .y = static_cast<float>(row) / static_cast<float>(size),
                .red = weight,
                .green = weight,
                .blue = weight,
            });
        }
    }
    return particles;
}

/// Returns the light of even solid content from 0 to 1, computed from the published look of the layers.
/// Even content has no outlines, and its sharp particles show from their highlight threshold on.
double solidLight(const double density, const double sharp)
{
    double light = 0.0;
    for (std::size_t layer = 0; layer < PARTICLE_SOLID_LAYER_COUNT; ++layer) {
        if (density > static_cast<double>(PLAIN_STYLE.solidLayerLevels.at(layer))) {
            const double shade = 0.35 + (0.65 * static_cast<double>(layer) / 3.0);
            light += (shade - light) * static_cast<double>(PARTICLE_SOLID_LAYER_ALPHAS.at(layer));
        }
    }
    const auto start = static_cast<double>(PARTICLE_SOLID_HIGHLIGHT_START);
    const auto end = static_cast<double>(PARTICLE_SOLID_HIGHLIGHT_END);
    const double step = std::clamp((sharp - start) / (end - start), 0.0, 1.0);
    return std::min(1.0, light + (sharp * step * step * (3.0 - (2.0 * step))));
}
}  // namespace

/// Draws with the passes of the default device, or skips on a machine without one.
class ParticlePictures : public testing::Test
{
protected:
    void SetUp() override
    {
        particles = createOffscreenParticles(PLAIN_STYLE);
        if (particles == nullptr) {
            GTEST_SKIP() << "No graphics device can draw the particles";
        }
    }

    /// Draws a frame, or returns nothing when the backend cannot draw the size.
    [[nodiscard]] std::optional<ParticlePicture> tryDraw(
        const ParticleWork& work,
        const int width,
        const int height,
        const float scale = 1.0F
    ) const
    {
        return particles->draw(work, width, height, scale);
    }

    /// Draws a frame and expects the backend to manage it.
    [[nodiscard]] ParticlePicture draw(
        const ParticleWork& work,
        const int width = WIDTH,
        const int height = HEIGHT,
        const float scale = 1.0F
    ) const
    {
        const auto picture = tryDraw(work, width, height, scale);
        EXPECT_TRUE(picture.has_value());
        return picture.value_or(ParticlePicture {});
    }

private:
    /// The passes under test, which keep their picture between the frames.
    std::unique_ptr<OffscreenParticles> particles;
};

TEST_F(ParticlePictures, EmptyPictureIsTheRoundedPlotOverThePanel)
{
    const auto picture = draw(frameOf({}));
    const juce::Colour panel(plugin_shared::activePalette().panel);
    const juce::Colour background(PLOT_BACKGROUND);
    for (const int x : {0, WIDTH - 1}) {
        for (const int y : {0, HEIGHT - 1}) {
            expectColour(picture.at(x, y), panel);
        }
    }
    expectColour(picture.at(WIDTH / 2, HEIGHT / 2), background);
    expectColour(picture.at(WIDTH / 2, 0), background);
    expectColour(picture.at(WIDTH / 2, HEIGHT - 1), background);
    expectColour(picture.at(0, HEIGHT / 2), background);
    expectColour(picture.at(WIDTH - 1, HEIGHT / 2), background);
}

/// The particle sits on the corner between four pixels, so the pixels around it mirror each other.
TEST_F(ParticlePictures, ParticleLandsAtItsPlaceWithItsColour)
{
    constexpr int centreX = 16;
    constexpr int centreY = 12;
    auto particle = whiteParticle(0.25F, 0.25F);
    particle.green = 0.5F;
    particle.blue = 0.0F;
    const auto picture = draw(frameOf({particle}));
    for (int row = 0; row < 4; ++row) {
        for (int column = 0; column < 4; ++column) {
            const auto& corner = picture.at(centreX + column, centreY + row);
            for (const auto& mirrored :
                 {
                     picture.at(centreX - 1 - column, centreY + row),
                     picture.at(centreX + column, centreY - 1 - row),
                     picture.at(centreX - 1 - column, centreY - 1 - row),
                 })
            {
                for (std::size_t channel = 0; channel < 3; ++channel) {
                    EXPECT_NEAR(corner.at(channel), mirrored.at(channel), 2 * NOISE_STEPS);
                }
            }
            const double distanceSquared = std::pow(column + 0.5, 2.0) + std::pow(row + 0.5, 2.0);
            const auto sigma = static_cast<double>(PARTICLE_CORE_SIGMA_PIXELS);
            if (column < 3 && row < 3) {
                EXPECT_NEAR(energyOf(corner), std::exp(-distanceSquared / (2.0 * sigma * sigma)), 0.02);
            }
        }
    }
    const auto& brightest = picture.at(centreX, centreY);
    EXPECT_NEAR(linearOf(brightest[1]) / linearOf(brightest[0]), 0.5, 0.02);
    EXPECT_NEAR(brightest[2], juce::Colour(PLOT_BACKGROUND).getBlue(), NOISE_STEPS);
    expectColour(picture.at(WIDTH - centreX, HEIGHT - centreY), juce::Colour(PLOT_BACKGROUND));
}

TEST_F(ParticlePictures, FadeFollowsThePersistence)
{
    const double before = energyOf(draw(frameOf({whiteParticle(0.5F, 0.5F)})).at(WIDTH / 2, HEIGHT / 2));
    const auto faded = draw(frameOf({}, ParticleRenderMode::particles, 0.6, 0.8));
    EXPECT_NEAR(energyOf(faded.at(WIDTH / 2, HEIGHT / 2)), before * std::exp(-0.6 / 0.8), 0.01);
}

TEST_F(ParticlePictures, ManyShortFadesEqualOneLongFade)
{
    const auto start = frameOf({whiteParticle(0.5F, 0.5F)});
    static_cast<void>(draw(start));
    const auto once = draw(frameOf({}, ParticleRenderMode::particles, 0.5));

    auto restart = start;
    restart.clear = true;
    static_cast<void>(draw(restart));
    for (int step = 0; step < 49; ++step) {
        static_cast<void>(draw(frameOf({}, ParticleRenderMode::particles, 0.01)));
    }
    const auto often = draw(frameOf({}, ParticleRenderMode::particles, 0.01));
    EXPECT_LE(largestDifference(once, often), 1);
}

TEST_F(ParticlePictures, FramesAddUp)
{
    const auto half = [](const float x) {
        auto particle = whiteParticle(x, 0.5F);
        particle.red = particle.green = particle.blue = 0.5F;
        return particle;
    };
    static_cast<void>(draw(frameOf({half(0.5F)})));
    const auto twice = draw(frameOf({half(0.5F)}));
    auto once = frameOf({whiteParticle(0.5F, 0.5F)});
    once.clear = true;
    EXPECT_LE(largestDifference(twice, draw(once)), 1);
}

TEST_F(ParticlePictures, ClearRemovesThePicture)
{
    const auto empty = draw(frameOf({}));
    EXPECT_GT(largestDifference(empty, draw(frameOf({whiteParticle(0.5F, 0.5F)}))), 100);
    auto clear = frameOf({});
    clear.clear = true;
    EXPECT_EQ(largestDifference(empty, draw(clear)), 0);
    EXPECT_EQ(largestDifference(empty, draw(frameOf({}))), 0);
}

/// The scaled picture spreads over more pixels, so only the place and the peak of a wide field stay.
TEST_F(ParticlePictures, ResizeKeepsThePicture)
{
    std::vector<Particle> cluster;
    for (const auto& particle : evenField(WIDTH, 0.8)) {
        if (particle.x < 0.5F && particle.y < 0.5F) {
            cluster.push_back(particle);
        }
    }
    const auto small = draw(frameOf(cluster), WIDTH, WIDTH);
    const auto large = draw(frameOf({}), 2 * WIDTH, 2 * WIDTH);
    EXPECT_NEAR(large.at(WIDTH / 2, WIDTH / 2)[0], small.at(WIDTH / 4, WIDTH / 4)[0], 2);
    expectColour(large.at(3 * WIDTH / 2, 3 * WIDTH / 2), juce::Colour(PLOT_BACKGROUND));
    const auto back = draw(frameOf({}, ParticleRenderMode::background), WIDTH, WIDTH);
    expectColour(back.at(WIDTH / 4, WIDTH / 4), juce::Colour(PLOT_BACKGROUND));
    const auto shown = draw(frameOf({}), WIDTH, WIDTH);
    EXPECT_NEAR(shown.at(WIDTH / 4, WIDTH / 4)[0], small.at(WIDTH / 4, WIDTH / 4)[0], 2);
}

/// An even field between two levels fills exactly the layers below it.
TEST_F(ParticlePictures, SolidLayersStackInOrder)
{
    const auto& levels = PLAIN_STYLE.solidLayerLevels;
    constexpr int centre = WIDTH / 2;
    double previous = -1.0;
    for (std::size_t filled = 0; filled <= levels.size(); ++filled) {
        SCOPED_TRACE(filled);
        const double lower = filled == 0 ? 0.0 : static_cast<double>(levels.at(filled - 1));
        const double upper = filled == levels.size() ? 0.8 : static_cast<double>(levels.at(filled));
        const double density = 0.5 * (lower + upper);
        const double energy = -std::log1p(-density) / static_cast<double>(PARTICLE_SOLID_FIELD_GAIN);
        auto work = frameOf(evenField(WIDTH, energy), ParticleRenderMode::solid);
        work.clear = true;
        const auto picture = draw(work, WIDTH, WIDTH);
        double brightness = 0.0;
        for (int row = centre - 2; row < centre + 2; ++row) {
            for (int column = centre - 2; column < centre + 2; ++column) {
                brightness += static_cast<double>(picture.at(column, row)[0]) / 16.0;
            }
        }
        const double background = linearOf(juce::Colour(PLOT_BACKGROUND).getRed());
        const double light = solidLight(density, -std::expm1(-energy));
        EXPECT_NEAR(brightness, encodedOf(background + (light * (1.0 - background))), 2.0);
        EXPECT_GT(brightness, previous);
        previous = brightness;
    }
}

TEST_F(ParticlePictures, BackgroundModeIgnoresTheParticles)
{
    const auto empty = draw(frameOf({}));
    const auto background = draw(frameOf({whiteParticle(0.5F, 0.5F)}, ParticleRenderMode::background));
    EXPECT_EQ(largestDifference(empty, background), 0);
    EXPECT_EQ(largestDifference(empty, draw(frameOf({}))), 0);
}

TEST_F(ParticlePictures, ScaleGrowsTheParticles)
{
    const auto work = frameOf({whiteParticle(0.5F, 0.5F)});
    const auto small = draw(work, WIDTH, HEIGHT);
    const auto large = draw(
        {
            .frame = {.plotInSurface = {}, .mode = ParticleRenderMode::particles, .sizeScale = 1.5F},
            .particles = {whiteParticle(0.5F, 0.5F)},
            .clear = true,
        },
        2 * WIDTH,
        2 * HEIGHT,
        2.0F
    );
    // The spread is three times as wide, so three times the distance has the same energy.
    EXPECT_NEAR(energyOf(large.at(WIDTH + 4, HEIGHT + 1)), energyOf(small.at((WIDTH / 2) + 1, HEIGHT / 2)), 0.02);
}

TEST_F(ParticlePictures, ExtremeSizesDoNotBlockLaterSizes)
{
    for (const auto mode : {ParticleRenderMode::particles, ParticleRenderMode::solid}) {
        EXPECT_EQ(draw(frameOf({whiteParticle(0.5F, 0.5F)}, mode), 1, 1).pixels.size(), 1U);
        const auto kept = draw(frameOf({whiteParticle(0.5F, 0.5F)}, mode));
        for (int attempt = 0; attempt < 2; ++attempt) {
            EXPECT_FALSE(tryDraw(frameOf({}, mode), 100'000, 1).has_value());
        }
        EXPECT_EQ(largestDifference(kept, draw(frameOf({}, mode))), 0);
    }
}
}  // namespace esgrove::image_control::test
