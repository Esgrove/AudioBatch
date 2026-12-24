/// Tests how a native particle backend shows its picture:
/// the layer behind the window over the lifetime of an editor, and the plot that opens its area over it.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleRenderer.h"
#include "tests/ControlLayoutTestSupport.h"
#include "ui/SpatialSpectrogramView.h"
#include <CoreFoundation/CoreFoundation.h>

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>
#include <juce_graphics/juce_graphics.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <concepts>

namespace esgrove::image_control::test
{
namespace
{
using plugin_shared::Particle;
using plugin_shared::ParticleRenderer;
using plugin_shared::ParticleRenderMode;

/// Longest wait for a frame, in milliseconds.
constexpr juce::uint32 FRAME_TIMEOUT_MILLISECONDS {5000};
/// Time in which a renderer that should be idle would have drawn, in milliseconds.
constexpr juce::uint32 IDLE_MILLISECONDS {100};

/// Paints opaque black everywhere, as the editor behind the plot paints its background.
class OpaqueBlack final : public juce::Component
{
public:
    void paint(juce::Graphics& graphics) override
    {
        graphics.fillAll(juce::Colours::black);
    }
};

/// Serves the message loop until the condition holds, and returns whether it did before the timeout.
bool serveUntil(const std::predicate auto& condition, const juce::uint32 timeout = FRAME_TIMEOUT_MILLISECONDS)
{
    const auto start = juce::Time::getMillisecondCounter();
    while (!condition()) {
        if (juce::Time::getMillisecondCounter() - start > timeout) {
            return false;
        }
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.001, static_cast<Boolean>(true));
    }
    return true;
}

/// Submits a particle and the plot of a surface, then asks for a frame, as an editor does at each display refresh.
void refresh(
    ParticleRenderer& renderer,
    const juce::Rectangle<float> plot,
    const ParticleRenderMode mode = ParticleRenderMode::particles
)
{
    renderer.getQueue().submitParticles(std::array {Particle {}}, false);
    renderer.submitFrame({.plotInSurface = plot, .mode = mode, .fadeSeconds = 0.01, .persistenceSeconds = 1.0});
    renderer.requestFrame();
}

/// Refreshes until the renderer has drawn another frame, and returns whether it did.
bool drawsFrame(ParticleRenderer& renderer, const juce::Rectangle<float> plot)
{
    const int before = renderer.renderedFrameCount();
    return serveUntil([&] {
        refresh(renderer, plot);
        return renderer.renderedFrameCount() > before;
    });
}

/// Returns whether the renderer draws nothing while the message loop is served for a while.
bool staysIdle(const ParticleRenderer& renderer)
{
    const int before = renderer.renderedFrameCount();
    return !serveUntil([&] { return renderer.renderedFrameCount() != before; }, IDLE_MILLISECONDS);
}
}  // namespace

/// The picture follows its surface into a window, out of it, and into another one.
/// It stops without a window, in the hidden mode, and with an empty plot.
TEST(ParticlePresenter, FollowsTheWindowAndThePlot)
{
    const juce::Rectangle plot {10.0F, 20.0F, 200.0F, 100.0F};
    juce::Component surface;
    surface.setSize(300, 200);
    ParticleRenderer renderer;
    EXPECT_FALSE(renderer.isPictureShown());
    renderer.attachTo(surface);
    refresh(renderer, plot);
    EXPECT_FALSE(renderer.isPictureShown());
    EXPECT_TRUE(staysIdle(renderer));

    for (int window = 0; window < 3; ++window) {
        plugin_shared::test::showOnDesktop(surface);
        surface.setVisible(true);
        EXPECT_TRUE(drawsFrame(renderer, plot));
        EXPECT_TRUE(renderer.isPictureShown());
        EXPECT_FALSE(renderer.isUnavailable());
        surface.removeFromDesktop();
        refresh(renderer, plot);
        EXPECT_FALSE(renderer.isPictureShown());
    }

    plugin_shared::test::showOnDesktop(surface);
    surface.setVisible(true);
    EXPECT_TRUE(drawsFrame(renderer, plot));
    refresh(renderer, plot, ParticleRenderMode::hidden);
    EXPECT_FALSE(renderer.isPictureShown());
    EXPECT_TRUE(drawsFrame(renderer, plot.withWidth(120.0F)));
    EXPECT_TRUE(renderer.isPictureShown());
    refresh(renderer, {});
    EXPECT_FALSE(renderer.isPictureShown());
}

/// A plot that moves or changes its size is drawn again without a request, so it is right in an idle editor too.
TEST(ParticlePresenter, DrawsAChangedPlotWithoutARequest)
{
    juce::Component surface;
    surface.setSize(300, 200);
    plugin_shared::test::showOnDesktop(surface);
    surface.setVisible(true);
    ParticleRenderer renderer;
    renderer.attachTo(surface);
    ASSERT_TRUE(drawsFrame(renderer, {0.0F, 0.0F, 200.0F, 100.0F}));
    static_cast<void>(serveUntil([] { return false; }, IDLE_MILLISECONDS));
    const int before = renderer.renderedFrameCount();
    renderer.submitFrame({
        .plotInSurface = {0.0F, 0.0F, 150.0F, 100.0F},
        .mode = ParticleRenderMode::particles,
        .persistenceSeconds = 1.0,
    });
    EXPECT_TRUE(serveUntil([&] { return renderer.renderedFrameCount() > before; }));
}

/// A plot larger than any texture makes the picture unavailable, and a plot that fits brings it back.
TEST(ParticlePresenter, RecoversFromAPlotThatIsTooLarge)
{
    juce::Component surface;
    surface.setSize(300, 200);
    plugin_shared::test::showOnDesktop(surface);
    surface.setVisible(true);
    ParticleRenderer renderer;
    renderer.attachTo(surface);
    EXPECT_TRUE(serveUntil([&] {
        refresh(renderer, {0.0F, 0.0F, 40'000.0F, 100.0F});
        return renderer.isUnavailable();
    }));
    EXPECT_FALSE(renderer.isPictureShown());
    EXPECT_TRUE(drawsFrame(renderer, {0.0F, 0.0F, 200.0F, 100.0F}));
    EXPECT_TRUE(renderer.isPictureShown());
}

/// Attaching and detaching over and over works before and after the first frame, and no frame follows a detach.
TEST(ParticlePresenter, NoFrameFollowsADetach)
{
    const juce::Rectangle plot {0.0F, 0.0F, 200.0F, 100.0F};
    juce::Component surface;
    surface.setSize(300, 200);
    plugin_shared::test::showOnDesktop(surface);
    surface.setVisible(true);
    ParticleRenderer renderer;
    for (int attachment = 0; attachment < 10; ++attachment) {
        renderer.attachTo(surface);
        refresh(renderer, plot);
        if (attachment % 2 == 1) {
            EXPECT_TRUE(drawsFrame(renderer, plot));
        }
        renderer.detach();
        const int frames = renderer.renderedFrameCount();
        refresh(renderer, plot);
        EXPECT_FALSE(renderer.isPictureShown());
        EXPECT_EQ(renderer.renderedFrameCount(), frames);
    }
    EXPECT_TRUE(staysIdle(renderer));
}

/// An editor opens and closes over and over, before and after its first frame,
/// and shows its picture at every editor scale and again after its spectrogram was hidden.
TEST(ParticlePresenter, EditorShowsThePictureOverItsLifetime)
{
    ImageControlProcessor processor;
    for (int opening = 0; opening < 6; ++opening) {
        ImageControlEditor editor(processor);
        plugin_shared::test::showOnDesktop(editor);
        editor.setVisible(true);
        const auto* view = childOfType<SpatialSpectrogramView>(editor);
        ASSERT_NE(view, nullptr);
        if (opening % 2 == 0) {
            continue;
        }
        EXPECT_TRUE(serveUntil([&] { return view->isPictureShown(); }));
        auto state = processor.getEditorState();
        for (const int scale : plugin_shared::EDITOR_SCALES) {
            state.setProperty(plugin_shared::EDITOR_SCALE_PROPERTY, scale, nullptr);
            static_cast<void>(serveUntil([] { return false; }, 20));
            EXPECT_TRUE(view->isPictureShown());
        }
        state.setProperty(HIDE_SPECTROGRAM_PROPERTY, true, nullptr);
        EXPECT_TRUE(serveUntil([&] { return !view->isPictureShown(); }));
        state.setProperty(HIDE_SPECTROGRAM_PROPERTY, false, nullptr);
        EXPECT_TRUE(serveUntil([&] { return view->isPictureShown(); }));
        state.setProperty(plugin_shared::EDITOR_SCALE_PROPERTY, plugin_shared::EDITOR_SCALES.front(), nullptr);
    }
}

/// The plot is transparent through an opaque parent while the picture is behind it, and opaque otherwise.
/// The guide lines and labels stay on it, so the check counts the open pixels instead of asking for all of them.
TEST(ParticlePresenter, PlotOpensThroughAnOpaqueParent)
{
    ImageControlProcessor processor;
    const ImageControlEditor editor(processor);
    auto* view = childOfType<SpatialSpectrogramView>(editor);
    ASSERT_NE(view, nullptr);
    OpaqueBlack parent;
    parent.setOpaque(true);
    parent.addAndMakeVisible(*view);
    view->setTopLeftPosition(0, 0);
    parent.setSize(view->getWidth(), view->getHeight());
    const auto plot = view->getPlotBounds().toNearestInt().reduced(1);
    const auto openShare = [&] {
        const auto image = parent.createComponentSnapshot(parent.getLocalBounds(), false);
        const juce::Image::BitmapData pixels(image, juce::Image::BitmapData::readOnly);
        int open = 0;
        int outside = 0;
        for (int row = 0; row < image.getHeight(); ++row) {
            for (int column = 0; column < image.getWidth(); ++column) {
                const bool transparent = pixels.getPixelColour(column, row).getAlpha() == 0;
                (plot.contains(column, row) ? open : outside) += transparent ? 1 : 0;
            }
        }
        // The rounding of the plot bounds may leave one open pixel along each edge.
        EXPECT_LE(outside, 2 * (plot.getWidth() + plot.getHeight() + 4));
        return static_cast<double>(open) / (plot.getWidth() * plot.getHeight());
    };
    view->setPictureShown(true);
    EXPECT_GT(openShare(), 0.5);
    view->setPictureShown(false);
    EXPECT_DOUBLE_EQ(openShare(), 0.0);
}

/// Every component between the plot and the window paints straight into it, without which the opening is blended away.
TEST(ParticlePresenter, NothingAroundThePlotPaintsThroughALayer)
{
    ImageControlProcessor processor;
    const ImageControlEditor editor(processor);
    const juce::Component* component = childOfType<SpatialSpectrogramView>(editor);
    ASSERT_NE(component, nullptr);
    for (; component != nullptr; component = component->getParentComponent()) {
        EXPECT_FLOAT_EQ(component->getAlpha(), 1.0F) << component->getName();
        EXPECT_EQ(component->getCachedComponentImage(), nullptr) << component->getName();
        EXPECT_EQ(component->getComponentEffect(), nullptr) << component->getName();
    }
}
}  // namespace esgrove::image_control::test
