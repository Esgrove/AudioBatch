/// Tests the Direct3D passes of the particle renderer offscreen on WARP, the software device of Windows,
/// so the results do not depend on a graphics card:
/// the plot background, the place and the fade of particles, clearing, resizing, the solid layers, and extreme sizes.

#include "plugin-shared/ui/particles/direct3d/Direct3DParticlePasses.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DParticleTimer.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DSupport.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#include "plugin-shared/ui/Theme.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>
#include <juce_graphics/juce_graphics.h>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <d3d11sdklayers.h>
#include <iterator>
#include <optional>
#include <span>
#include <stdexcept>
#include <thread>
#include <utility>
#include <vector>

namespace esgrove::image_control::test
{
using plugin_shared::ComPtr;
using plugin_shared::createParticleDevice;
using plugin_shared::Direct3DParticlePasses;
using plugin_shared::Direct3DParticleTimer;
using plugin_shared::Particle;
using plugin_shared::ParticleRenderMode;
using plugin_shared::ParticleWork;

namespace
{
/// Side of the square plot of most tests, odd so that it has a pixel in its centre.
constexpr int PLOT_SIDE {129};
/// Index of the centre pixel along one side.
constexpr int PLOT_CENTRE {PLOT_SIDE / 2};
/// Largest difference that rounding and the dithering noise cause, in levels of a channel.
constexpr int NOISE_LEVELS {2};
/// Persistence of the fade tests, in seconds.
constexpr double PERSISTENCE_SECONDS {0.5};

/// The pixels of a drawn plot.
struct Picture {
    std::vector<juce::Colour> pixels;
    int width {0};
    int height {0};

    /// Returns a pixel, counted from the top left.
    [[nodiscard]] juce::Colour at(const int column, const int row) const
    {
        return pixels.at(
            (static_cast<std::size_t>(row) * static_cast<std::size_t>(width)) + static_cast<std::size_t>(column)
        );
    }

    /// Returns the position of the brightest pixel.
    [[nodiscard]] juce::Point<int> brightest() const
    {
        const auto found = std::ranges::max_element(pixels, {}, [](const juce::Colour colour) {
            return colour.getRed() + colour.getGreen() + colour.getBlue();
        });
        const auto index = static_cast<int>(std::ranges::distance(pixels.begin(), found));
        return {index % width, index / width};
    }
};

/// Returns the largest difference of a channel between two colours.
int difference(const juce::Colour first, const juce::Colour second)
{
    return std::max({
        std::abs(first.getRed() - second.getRed()),
        std::abs(first.getGreen() - second.getGreen()),
        std::abs(first.getBlue() - second.getBlue()),
    });
}

/// Returns the largest difference of a channel between two pictures of the same size.
int largestDifference(const Picture& first, const Picture& second)
{
    int largest = 0;
    for (std::size_t index = 0; index < first.pixels.size(); ++index) {
        largest = std::max(largest, difference(first.pixels.at(index), second.pixels.at(index)));
    }
    return largest;
}

/// Returns a red particle in the centre of the plot.
Particle centreParticle(const float strength)
{
    return {.x = 0.5F, .y = 0.5F, .red = strength, .green = strength * 0.1F, .blue = strength * 0.1F};
}

/// Returns the work of a frame that shows particles.
ParticleWork workOf(std::vector<Particle> particles, const ParticleRenderMode mode = ParticleRenderMode::particles)
{
    ParticleWork work;
    work.frame.mode = mode;
    work.frame.persistenceSeconds = PERSISTENCE_SECONDS;
    work.particles = std::move(particles);
    return work;
}

/// Creates the software device, with the debug layer where it is installed.
ComPtr<ID3D11Device> createSoftwareDevice()
{
    auto device = createParticleDevice(D3D_DRIVER_TYPE_WARP, D3D11_CREATE_DEVICE_DEBUG);
    if (device == nullptr) {
        device = createParticleDevice(D3D_DRIVER_TYPE_WARP);
    }
    if (device == nullptr) {
        throw std::runtime_error("Windows did not create its software device");
    }
    return device;
}

/// Draws plots offscreen with one device, and checks that Direct3D has nothing to complain about.
class OffscreenPlot final
{
public:
    /// Creates the software device and its passes, and fails the test when the passes are not ready.
    OffscreenPlot() : device(createSoftwareDevice()), passes(device, plugin_shared::ParticleRendererStyle {})
    {
        // The debug layer collects messages only where it is installed.
        static_cast<void>(device.As(&messages));
        EXPECT_TRUE(passes.isReady());
    }

    /// Fails the test for every warning and error of the debug layer.
    ~OffscreenPlot()
    {
        const auto count = messages != nullptr ? messages->GetNumStoredMessages() : 0;
        for (UINT64 index = 0; index < count; ++index) {
            SIZE_T size {0};
            static_cast<void>(messages->GetMessage(index, nullptr, &size));
            // The message has its text behind it, so it needs more memory than its type has.
            std::vector<D3D11_MESSAGE> message((size / sizeof(D3D11_MESSAGE)) + 1);
            if (FAILED(messages->GetMessage(index, message.data(), &size))) {
                ADD_FAILURE() << "Cannot read a message of the debug layer";
            } else if (message.front().Severity <= D3D11_MESSAGE_SEVERITY_WARNING) {
                ADD_FAILURE() << message.front().pDescription;
            }
        }
    }

    OffscreenPlot(const OffscreenPlot&) = delete;
    OffscreenPlot(OffscreenPlot&&) = delete;
    OffscreenPlot& operator=(const OffscreenPlot&) = delete;
    OffscreenPlot& operator=(OffscreenPlot&&) = delete;

    /// Returns the device.
    [[nodiscard]] ID3D11Device& getDevice() const
    {
        return *device.Get();
    }

    /// Returns the context that the passes draw with.
    [[nodiscard]] ID3D11DeviceContext& getContext() const
    {
        return passes.getContext();
    }

    /// Returns whether the passes draw a plot of this size.
    /// Only their textures follow it, so the output is a single pixel.
    [[nodiscard]] bool canDraw(const ParticleWork& work, const juce::Point<int> size)
    {
        const auto target = createOutput({1, 1});
        return passes.draw(work, *target.Get(), size, 1.0F);
    }

    /// Draws one frame and returns its pixels. The passes must be able to draw it.
    Picture draw(const ParticleWork& work, const juce::Point<int> size, const float scale = 1.0F)
    {
        const auto target = createOutput(size);
        EXPECT_TRUE(passes.draw(work, *target.Get(), size, scale));

        ComPtr<ID3D11Resource> output;
        target->GetResource(output.GetAddressOf());
        const CD3D11_TEXTURE2D_DESC description(
            DXGI_FORMAT_B8G8R8A8_UNORM,
            static_cast<UINT>(size.x),
            static_cast<UINT>(size.y),
            1,
            1,
            0,
            D3D11_USAGE_STAGING,
            D3D11_CPU_ACCESS_READ
        );
        ComPtr<ID3D11Texture2D> readable;
        auto& context = passes.getContext();
        D3D11_MAPPED_SUBRESOURCE mapped {};
        if (FAILED(device->CreateTexture2D(&description, nullptr, readable.GetAddressOf()))) {
            throw std::runtime_error("Cannot create a readable texture");
        }
        context.CopyResource(readable.Get(), output.Get());
        if (FAILED(context.Map(readable.Get(), 0, D3D11_MAP_READ, 0, &mapped))) {
            throw std::runtime_error("Cannot read the drawn pixels");
        }
        Picture picture {.pixels = {}, .width = size.x, .height = size.y};
        picture.pixels.reserve(static_cast<std::size_t>(size.x) * static_cast<std::size_t>(size.y));
        const std::span bytes(
            static_cast<const std::uint8_t*>(mapped.pData), mapped.RowPitch * static_cast<std::size_t>(size.y)
        );
        for (std::size_t row = 0; std::cmp_less(row, size.y); ++row) {
            for (std::size_t column = 0; std::cmp_less(column, size.x); ++column) {
                const auto pixel = bytes.subspan((row * mapped.RowPitch) + (column * 4), 4);
                picture.pixels.emplace_back(pixel[2], pixel[1], pixel[0], pixel[3]);
            }
        }
        context.Unmap(readable.Get(), 0);
        return picture;
    }

    /// Draws one frame into the usual square plot.
    Picture drawSquare(const ParticleWork& work)
    {
        return draw(work, {PLOT_SIDE, PLOT_SIDE});
    }

private:
    /// Creates an output of the format of the window.
    [[nodiscard]] ComPtr<ID3D11RenderTargetView> createOutput(const juce::Point<int> size) const
    {
        const CD3D11_TEXTURE2D_DESC description(
            DXGI_FORMAT_B8G8R8A8_UNORM,
            static_cast<UINT>(size.x),
            static_cast<UINT>(size.y),
            1,
            1,
            D3D11_BIND_RENDER_TARGET
        );
        ComPtr<ID3D11Texture2D> texture;
        ComPtr<ID3D11RenderTargetView> target;
        if (FAILED(device->CreateTexture2D(&description, nullptr, texture.GetAddressOf()))
            || FAILED(device->CreateRenderTargetView(texture.Get(), nullptr, target.GetAddressOf())))
        {
            throw std::runtime_error("Cannot create an output");
        }
        return target;
    }

    /// Software device of the test.
    ComPtr<ID3D11Device> device;
    /// Messages of the debug layer, or null where it is not installed.
    ComPtr<ID3D11InfoQueue> messages;
    /// Passes under test.
    Direct3DParticlePasses passes;
};
}  // namespace

TEST(Direct3DParticles, EmptyPictureIsThePlotWithRoundedCorners)
{
    OffscreenPlot plot;
    const auto picture = plot.drawSquare(workOf({}));
    const auto background = juce::Colour(plugin_shared::PLOT_BACKGROUND);
    const auto panel = juce::Colour(plugin_shared::activePalette().panel);
    EXPECT_LE(difference(picture.at(PLOT_CENTRE, PLOT_CENTRE), background), NOISE_LEVELS);
    // The middle of an edge belongs to the plot, and the corners to the panel.
    EXPECT_LE(difference(picture.at(PLOT_CENTRE, 1), background), NOISE_LEVELS);
    for (const int column : {0, PLOT_SIDE - 1}) {
        for (const int row : {0, PLOT_SIDE - 1}) {
            EXPECT_LE(difference(picture.at(column, row), panel), NOISE_LEVELS);
        }
    }
    EXPECT_TRUE(std::ranges::all_of(picture.pixels, &juce::Colour::isOpaque));
}

TEST(Direct3DParticles, ParticleLandsAtItsPlaceInItsColour)
{
    OffscreenPlot plot;
    constexpr int column = 32;
    constexpr int row = 90;
    auto particle = centreParticle(1.0F);
    particle.x = (static_cast<float>(column) + 0.5F) / static_cast<float>(PLOT_SIDE);
    particle.y = (static_cast<float>(row) + 0.5F) / static_cast<float>(PLOT_SIDE);
    const auto picture = plot.drawSquare(workOf({particle}));
    EXPECT_EQ(picture.brightest(), juce::Point<int>(column, row));
    const auto centre = picture.at(column, row);
    EXPECT_GT(centre.getRed(), centre.getGreen() + 50);
    // A particle without a spread is round, so it looks the same in all four directions.
    for (int distance = 1; distance <= 6; ++distance) {
        const auto right = picture.at(column + distance, row);
        EXPECT_LE(difference(right, picture.at(column - distance, row)), NOISE_LEVELS);
        EXPECT_LE(difference(right, picture.at(column, row + distance)), NOISE_LEVELS);
        EXPECT_LE(difference(right, picture.at(column, row - distance)), NOISE_LEVELS);
    }
}

TEST(Direct3DParticles, SpreadWidensAParticleOnlyAcross)
{
    OffscreenPlot plot;
    auto particle = centreParticle(1.0F);
    particle.spread = 4.0F / static_cast<float>(PLOT_SIDE);
    particle.emphasis = 0.0F;
    const auto picture = plot.drawSquare(workOf({particle}));
    EXPECT_GT(
        picture.at(PLOT_CENTRE + 5, PLOT_CENTRE).getRed(), picture.at(PLOT_CENTRE, PLOT_CENTRE + 5).getRed() + 20
    );
}

TEST(Direct3DParticles, FadeFollowsThePersistence)
{
    OffscreenPlot plot;
    constexpr double seconds = 0.35;
    static_cast<void>(plot.drawSquare(workOf({centreParticle(0.8F)})));
    auto later = workOf({});
    later.frame.fadeSeconds = seconds;
    const auto faded = plot.drawSquare(later);

    // Light adds up linearly, so the faded particle equals one that is weaker by the same factor from the start.
    const auto factor = static_cast<float>(std::exp(-seconds / PERSISTENCE_SECONDS));
    auto weaker = workOf({centreParticle(0.8F * factor)});
    weaker.clear = true;
    EXPECT_LE(largestDifference(faded, plot.drawSquare(weaker)), NOISE_LEVELS);
}

TEST(Direct3DParticles, ManyShortFadesEqualOneLongFade)
{
    OffscreenPlot plot;
    constexpr int steps = 100;
    auto start = workOf({centreParticle(0.8F)});
    start.clear = true;
    static_cast<void>(plot.drawSquare(start));
    auto step = workOf({});
    step.frame.fadeSeconds = PERSISTENCE_SECONDS / steps;
    Picture shortSteps;
    for (int index = 0; index < steps; ++index) {
        shortSteps = plot.drawSquare(step);
    }
    static_cast<void>(plot.drawSquare(start));
    step.frame.fadeSeconds = PERSISTENCE_SECONDS;
    EXPECT_LE(largestDifference(shortSteps, plot.drawSquare(step)), NOISE_LEVELS);
}

TEST(Direct3DParticles, ClearRemovesThePicture)
{
    OffscreenPlot plot;
    const auto empty = plot.drawSquare(workOf({}));
    EXPECT_GT(largestDifference(empty, plot.drawSquare(workOf({centreParticle(1.0F)}))), 50);
    auto clear = workOf({});
    clear.clear = true;
    EXPECT_LE(largestDifference(empty, plot.drawSquare(clear)), 0);
}

TEST(Direct3DParticles, ResizeKeepsThePicture)
{
    OffscreenPlot plot;
    auto particle = centreParticle(1.0F);
    particle.x = 0.25F;
    particle.y = 0.75F;
    static_cast<void>(plot.drawSquare(workOf({particle})));
    const auto place = plot.draw(workOf({}), {301, 201}).brightest();
    EXPECT_NEAR(static_cast<float>(place.x), 0.25F * 301.0F, 2.0F);
    EXPECT_NEAR(static_cast<float>(place.y), 0.75F * 201.0F, 2.0F);
}

TEST(Direct3DParticles, BackgroundModeIgnoresTheParticles)
{
    OffscreenPlot plot;
    const auto empty = plot.drawSquare(workOf({}));
    static_cast<void>(plot.drawSquare(workOf({centreParticle(1.0F)})));
    const auto background = plot.drawSquare(workOf({centreParticle(1.0F)}, ParticleRenderMode::background));
    EXPECT_EQ(largestDifference(empty, background), 0);
}

TEST(Direct3DParticles, SolidLayersFollowTheDensity)
{
    OffscreenPlot plot;
    // A smooth hill of density, so the layers lie inside each other from the edge to the centre.
    std::vector<Particle> hill;
    constexpr int side = 61;
    for (int row = 0; row < side; ++row) {
        for (int column = 0; column < side; ++column) {
            const float across = (static_cast<float>(column) - 30.0F) / 30.0F;
            const float down = (static_cast<float>(row) - 30.0F) / 30.0F;
            auto particle = centreParticle(0.2F * std::exp(-4.0F * ((across * across) + (down * down))));
            particle.x = 0.5F + (across * 0.4F);
            particle.y = 0.5F + (down * 0.4F);
            particle.emphasis = 0.0F;
            hill.push_back(particle);
        }
    }
    const auto picture = plot.drawSquare(workOf(hill, ParticleRenderMode::solid));

    // The outlines are brighter than the layers on both of their sides, so each one is a peak on the way in.
    // The weak green channel shows them all, while the red one is at its limit in the innermost layer.
    int outlines = 0;
    for (int column = 2; column < PLOT_CENTRE; ++column) {
        const auto before = picture.at(column - 2, PLOT_CENTRE).getGreen();
        const auto here = picture.at(column, PLOT_CENTRE).getGreen();
        const auto after = picture.at(column + 2, PLOT_CENTRE).getGreen();
        if (here > before + 4 && here > after + 4 && here >= picture.at(column - 1, PLOT_CENTRE).getGreen()
            && here > picture.at(column + 1, PLOT_CENTRE).getGreen())
        {
            ++outlines;
        }
    }
    EXPECT_EQ(outlines, static_cast<int>(plugin_shared::PARTICLE_SOLID_LAYER_COUNT));
    EXPECT_GT(
        picture.at(PLOT_CENTRE, PLOT_CENTRE).getRed(), juce::Colour(plugin_shared::PLOT_BACKGROUND).getRed() + 50
    );
}

/// The width of an outline follows how fast the density changes at each pixel, not at its block of four,
/// which would treat the upper and the lower half of a particle differently.
TEST(Direct3DParticles, SolidOutlinesAreTheSameUpsideDown)
{
    constexpr int side = 64;
    OffscreenPlot plot;
    const auto picture = plot.draw(workOf({centreParticle(1.0F)}, ParticleRenderMode::solid), {side, side}, 2.0F);
    int largest = 0;
    for (int row = 0; row < side / 2; ++row) {
        for (int column = 0; column < side; ++column) {
            const int above = picture.at(column, row).getGreen();
            const int below = picture.at(column, side - 1 - row).getGreen();
            largest = std::max(largest, std::abs(above - below));
        }
    }
    // The display noise and the precision of the texture filter differ by one step each.
    EXPECT_LE(largest, 2);
}

TEST(Direct3DParticles, ScaleEnlargesTheParticles)
{
    OffscreenPlot plot;
    const auto work = workOf({centreParticle(1.0F)});
    const auto normal = plot.drawSquare(work);
    auto cleared = work;
    cleared.clear = true;
    const auto enlarged = plot.draw(cleared, {PLOT_SIDE, PLOT_SIDE}, 2.0F);
    EXPECT_GT(
        enlarged.at(PLOT_CENTRE + 4, PLOT_CENTRE).getRed(), normal.at(PLOT_CENTRE + 4, PLOT_CENTRE).getRed() + 20
    );
}

TEST(Direct3DParticles, UnusableSizesDoNotBlockLaterOnes)
{
    OffscreenPlot plot;
    const auto work = workOf({centreParticle(1.0F)});
    static_cast<void>(plot.draw(work, {1, 1}));
    static_cast<void>(plot.draw(work, {PLOT_SIDE, 1}));
    for (const juce::Point<int> size : {juce::Point<int> {0, 0}, {0, 0}, {-1, 5}, {5, 0}}) {
        EXPECT_FALSE(plot.canDraw(work, size));
    }
    EXPECT_EQ(plot.drawSquare(work).brightest(), juce::Point<int>(PLOT_CENTRE, PLOT_CENTRE));
}

TEST(Direct3DParticles, ManyParticlesFitIntoTheInstanceBuffer)
{
    OffscreenPlot plot;
    // More than the smallest buffer, then fewer again. The same light from more particles gives the same picture.
    const auto few = plot.drawSquare(workOf({centreParticle(0.5F)}));
    auto many = workOf(std::vector<Particle>(10'000, centreParticle(0.5F / 10'000.0F)));
    many.clear = true;
    EXPECT_LE(largestDifference(few, plot.drawSquare(many)), NOISE_LEVELS);
}

TEST(Direct3DParticles, TimerMeasuresFramesInOrder)
{
    OffscreenPlot plot;
    Direct3DParticleTimer timer(plot.getDevice(), plot.getContext());
    EXPECT_FALSE(timer.takeMilliseconds().has_value());
    timer.begin();
    static_cast<void>(plot.drawSquare(workOf({centreParticle(1.0F)})));
    timer.end();
    plot.getContext().Flush();
    std::optional<double> milliseconds;
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(10);
    while (!milliseconds.has_value() && std::chrono::steady_clock::now() < deadline) {
        milliseconds = timer.takeMilliseconds();
        std::this_thread::sleep_for(std::chrono::milliseconds(1));
    }
    EXPECT_TRUE(milliseconds.has_value());
    EXPECT_FALSE(timer.takeMilliseconds().has_value());
}

TEST(Direct3DParticlePasses, MissingDeviceIsNotReady)
{
    const Direct3DParticlePasses passes(nullptr, {});
    EXPECT_FALSE(passes.isReady());
}
}  // namespace esgrove::image_control::test
