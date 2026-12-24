/// Tests the Direct3D presenter of the particle renderer in real windows, on WARP, the software device of Windows:
/// drawing and resizing, windows that come and go, hidden plots, themes, lost devices, and its end at any time.

#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/tests/ThemeTestSupport.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DParticlePasses.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DParticlePresenter.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DSupport.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#include "plugin-shared/ui/Theme.h"

#include <gtest/gtest.h>

#include <juce_gui_basics/juce_gui_basics.h>

#include <atomic>
#include <chrono>
#include <memory>
#include <span>
#include <thread>
#include <utility>

namespace esgrove::image_control::test
{
using plugin_shared::ComPtr;
using plugin_shared::Direct3DParticlePresenter;
using plugin_shared::ParticleRenderMode;

namespace
{
/// Longest wait for something that the render thread does.
constexpr std::chrono::seconds TIMEOUT {10};
/// Time in which a render thread with work to do would have drawn it.
constexpr std::chrono::milliseconds QUIET_TIME {150};

/// Creates the software device.
ComPtr<ID3D11Device> createSoftwareDevice()
{
    return plugin_shared::createParticleDevice(D3D_DRIVER_TYPE_WARP);
}

/// Polls a condition until it holds or the time is up, and returns whether it holds.
template<typename Condition>
bool waitUntil(const Condition& condition)
{
    const auto deadline = std::chrono::steady_clock::now() + TIMEOUT;
    while (!condition()) {
        if (std::chrono::steady_clock::now() > deadline) {
            return false;
        }
        std::this_thread::sleep_for(std::chrono::milliseconds(1));
    }
    return true;
}

/// A component with a presenter that draws particles in it, as an editor does.
class PresentedPlot final
{
public:
    /// Sizes the component and attaches a presenter that creates its devices with the factory.
    explicit PresentedPlot(plugin_shared::ParticleDeviceFactory deviceFactory = createSoftwareDevice) :
        factory(std::move(deviceFactory))
    {
        surface.setBounds(100, 100, 300, 200);
        surface.setOpaque(true);
        attach();
    }

    /// Creates the presenter.
    void attach()
    {
        presenter = std::make_unique<Direct3DParticlePresenter>(
            surface, queue, status, plugin_shared::ParticleRendererStyle {}, factory
        );
    }

    /// Destroys the presenter.
    void detach()
    {
        presenter.reset();
    }

    /// Opens a window for the component.
    void openWindow()
    {
        plugin_shared::test::showOnDesktop(surface);
        surface.setVisible(true);
    }

    /// Submits a frame with a particle and places it without a request,
    /// as an editor does while the renderer is unavailable or its picture stands still.
    void follow(const ParticleRenderMode mode = ParticleRenderMode::particles)
    {
        const plugin_shared::Particle particle {.x = 0.5F, .y = 0.5F, .red = 1.0F, .green = 1.0F, .blue = 1.0F};
        queue.submitParticles(std::span(&particle, 1), false);
        const plugin_shared::ParticleFrame frame {
            .plotInSurface = surface.getLocalBounds().toFloat().reduced(10.0F),
            .mode = mode,
            .fadeSeconds = 0.01,
        };
        queue.submitFrame(frame);
        presenter->place(frame);
    }

    /// Submits a frame with a particle and requests it, as an editor does at every display refresh of a moving picture.
    void refresh(const ParticleRenderMode mode = ParticleRenderMode::particles)
    {
        follow(mode);
        presenter->requestFrame();
    }

    /// Refreshes until a number of further frames is drawn, and returns whether they were.
    bool drawFrames(const int count)
    {
        const int target = status.renderedFrames.load() + count;
        return waitUntil([this, target] {
            refresh();
            return status.renderedFrames.load() >= target;
        });
    }

    /// Returns how many frames were drawn.
    [[nodiscard]] int frameCount() const
    {
        return status.renderedFrames.load();
    }

    /// Returns whether the presenter reports that it cannot draw.
    [[nodiscard]] bool isUnavailable() const
    {
        return status.unavailable.load();
    }

    /// Returns the component of the plot.
    [[nodiscard]] juce::Component& getSurface()
    {
        return surface;
    }

private:
    /// Creates the devices of the presenter.
    plugin_shared::ParticleDeviceFactory factory;
    /// Component of the plot.
    juce::Component surface;
    /// Work of the presenter.
    plugin_shared::ParticleQueue queue;
    /// Results of the presenter.
    plugin_shared::ParticleStatus status;
    /// Presenter under test. Declared last, because it uses the others.
    std::unique_ptr<Direct3DParticlePresenter> presenter;
};
}  // namespace

TEST(Direct3DPresenter, DrawsWhileTheWindowChangesItsSizeAndScale)
{
    PresentedPlot plot;
    plot.openWindow();
    ASSERT_TRUE(plot.drawFrames(5));
    for (const int width : {301, 640, 21, 480}) {
        plot.getSurface().setSize(width, 220);
        EXPECT_TRUE(plot.drawFrames(2)) << width;
    }
    plot.getSurface().setTransform(juce::AffineTransform::scale(1.5F));
    EXPECT_TRUE(plot.drawFrames(2));
    EXPECT_FALSE(plot.isUnavailable());
}

TEST(Direct3DPresenter, EndsAtAnyTime)
{
    PresentedPlot plot;
    // Without a window, before the first request.
    plot.detach();
    plot.openWindow();
    for (int round = 0; round < 10; ++round) {
        // While the device is being created, and right after a frame was requested.
        plot.attach();
        plot.refresh();
        plot.detach();
    }
    plot.attach();
    ASSERT_TRUE(plot.drawFrames(3));
    plot.refresh();
    plot.detach();
    const int frames = plot.frameCount();
    std::this_thread::sleep_for(QUIET_TIME);
    EXPECT_EQ(plot.frameCount(), frames);
}

TEST(Direct3DPresenter, FollowsTheComponentIntoAnotherWindow)
{
    PresentedPlot plot;
    plot.refresh();
    std::this_thread::sleep_for(QUIET_TIME);
    EXPECT_EQ(plot.frameCount(), 0);
    for (int round = 0; round < 3; ++round) {
        plot.openWindow();
        EXPECT_TRUE(plot.drawFrames(2));
        plot.getSurface().removeFromDesktop();
        plot.refresh();
    }
    // The window goes away without another refresh before the presenter does.
    plot.openWindow();
    ASSERT_TRUE(plot.drawFrames(2));
    plot.getSurface().removeFromDesktop();
    plot.detach();
}

TEST(Direct3DPresenter, HiddenPlotDrawsNothing)
{
    PresentedPlot plot;
    plot.openWindow();
    ASSERT_TRUE(plot.drawFrames(3));
    plot.refresh(ParticleRenderMode::hidden);
    // A frame that began before the plot was hidden can still end.
    std::this_thread::sleep_for(QUIET_TIME);
    const int frames = plot.frameCount();
    for (int round = 0; round < 10; ++round) {
        plot.refresh(ParticleRenderMode::hidden);
        std::this_thread::sleep_for(QUIET_TIME / 10);
    }
    EXPECT_EQ(plot.frameCount(), frames);
    EXPECT_FALSE(plot.isUnavailable());
    EXPECT_TRUE(plot.drawFrames(2));
}

TEST(Direct3DPresenter, RetriesTheDeviceBeforeItGivesUp)
{
    // The creation fails twice, and the third attempt of the same frame succeeds.
    std::atomic<int> failures {2};
    PresentedPlot plot([&failures] {
        return failures.fetch_sub(1) > 0 ? ComPtr<ID3D11Device> {} : createSoftwareDevice();
    });
    plot.openWindow();
    plot.refresh();
    EXPECT_TRUE(waitUntil([&plot] { return plot.frameCount() == 1; }));
    plot.refresh();
    EXPECT_FALSE(plot.isUnavailable());
}

TEST(Direct3DPresenter, MissingDeviceIsReportedUntilItReturns)
{
    std::atomic<bool> working {false};
    PresentedPlot plot([&working] { return working ? createSoftwareDevice() : ComPtr<ID3D11Device> {}; });
    plot.openWindow();
    EXPECT_TRUE(waitUntil([&plot] {
        plot.refresh();
        return plot.isUnavailable();
    }));
    EXPECT_EQ(plot.frameCount(), 0);
    working = true;
    EXPECT_TRUE(plot.drawFrames(2));
    plot.refresh();
    EXPECT_FALSE(plot.isUnavailable());
}

TEST(Direct3DPresenter, LostDeviceReturnsWithoutARequest)
{
    // The frame that the first placement requests uses up its three attempts.
    std::atomic<int> creations {0};
    PresentedPlot plot([&creations] {
        return creations.fetch_add(1) < 3 ? ComPtr<ID3D11Device> {} : createSoftwareDevice();
    });
    plot.openWindow();
    ASSERT_TRUE(waitUntil([&plot] {
        plot.follow();
        return plot.isUnavailable();
    }));
    EXPECT_EQ(plot.frameCount(), 0);
    EXPECT_EQ(creations.load(), 3);
    EXPECT_TRUE(waitUntil([&plot] {
        plot.follow();
        return plot.frameCount() > 0 && !plot.isUnavailable();
    }));
}

TEST(Direct3DPresenter, ThemeChangeDrawsAPictureThatStandsStill)
{
    PresentedPlot plot;
    plot.openWindow();
    ASSERT_TRUE(plot.drawFrames(2));
    // The frame of the last request can still be on its way.
    std::this_thread::sleep_for(QUIET_TIME);
    int frames = plot.frameCount();
    plot.follow();
    std::this_thread::sleep_for(QUIET_TIME);
    EXPECT_EQ(plot.frameCount(), frames);
    {
        const plugin_shared::test::ScopedTheme light(plugin_shared::Theme::light);
        plot.follow();
        EXPECT_TRUE(waitUntil([&plot, frames] { return plot.frameCount() > frames; }));
        frames = plot.frameCount();
    }
    plot.follow();
    EXPECT_TRUE(waitUntil([&plot, frames] { return plot.frameCount() > frames; }));
}

TEST(Direct3DPresenter, TranslucentWindowCannotShowTheParticles)
{
    PresentedPlot plot;
    plot.getSurface().setOpaque(false);
    plot.openWindow();
    EXPECT_TRUE(waitUntil([&plot] {
        plot.refresh();
        return plot.isUnavailable();
    }));
    plot.getSurface().removeFromDesktop();
    plot.getSurface().setOpaque(true);
    plot.openWindow();
    EXPECT_TRUE(plot.drawFrames(2));
    plot.refresh();
    EXPECT_FALSE(plot.isUnavailable());
}
}  // namespace esgrove::image_control::test
