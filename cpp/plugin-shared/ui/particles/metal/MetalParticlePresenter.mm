/// Implements the Metal backend of ParticleRenderer:
/// a presenter that places a Metal layer behind the window's own drawing and a render thread that draws into it.

#include "plugin-shared/ui/particles/metal/MetalParticlePasses.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#include "plugin-shared/ui/particles/ParticleRenderThread.h"
#include "plugin-shared/ui/Theme.h"
#import <AppKit/AppKit.h>
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>

#include <juce_graphics/juce_graphics.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <atomic>
#include <memory>
#include <mutex>
#include <optional>

namespace esgrove::plugin_shared
{
namespace
{
/// Pictures of the layer: one on the display, one waiting for it, and one that the GPU draws.
constexpr NSUInteger DRAWABLE_COUNT {3};
#ifdef JUCE_DEBUG
/// Milliseconds in a second, for the GPU time.
constexpr double MILLISECONDS_PER_SECOND {1000.0};
#endif

/// Where and how the render thread draws, as the message thread last saw the window.
struct LayerPlacement {
    /// Size of the plot in physical pixels. Zero while the layer is in no window.
    juce::Point<int> size;
    /// Panel colour of the active theme, which shows outside the rounded corners of the plot.
    juce::uint32 panel {0};
    /// Physical pixels per logical pixel of the surface.
    float scale {1.0F};
    /// Whether any part of the window is on screen. A covered window gets no pictures to draw into.
    bool windowVisible {false};
};

/// Creates the layer that shows the particles.
/// JUCE tags its own surface as sRGB, so this one is tagged alike and both show the panel in the same colour.
CAMetalLayer* makeLayer(id<MTLDevice> device)
{
    CAMetalLayer* layer = [CAMetalLayer layer];
    layer.device = device;
    layer.pixelFormat = METAL_PARTICLE_OUTPUT_FORMAT;
    layer.framebufferOnly = YES;
    layer.opaque = YES;
    layer.maximumDrawableCount = DRAWABLE_COUNT;
    layer.displaySyncEnabled = YES;
    // Closing the editor waits for the frame that is being drawn, which must not wait for the display forever.
    layer.allowsNextDrawableTimeout = YES;
    if (auto* colourSpace = CGColorSpaceCreateWithName(kCGColorSpaceSRGB)) {
        layer.colorspace = colourSpace;
        // Shown before the first frame, and at the edges of a plot that grew since the last one.
        const auto background = juce::Colour(PLOT_BACKGROUND);
        const std::array<CGFloat, 4> components {
            static_cast<CGFloat>(background.getFloatRed()),
            static_cast<CGFloat>(background.getFloatGreen()),
            static_cast<CGFloat>(background.getFloatBlue()),
            1.0,
        };
        CGColorRef colour = CGColorCreate(colourSpace, components.data());
        layer.backgroundColor = colour;
        CGColorRelease(colour);
        CGColorSpaceRelease(colourSpace);
    }
    return layer;
}

/// Shows the particles in a layer behind everything that JUCE draws in the window of the surface.
class MetalParticlePresenter final : public ParticlePresenter
{
public:
    /// Creates the layer and starts the render thread, which compiles the passes for its first frame.
    MetalParticlePresenter(
        juce::Component& surfaceComponent,
        ParticleQueue& particleQueue,
        ParticleStatus& particleStatus,
        const ParticleRendererStyle& style
    ) :
        surface(surfaceComponent),
        queue(particleQueue),
        status(particleStatus),
        rendererStyle(style),
        device(MTLCreateSystemDefaultDevice()),
        renderThread([this] {
            @autoreleasepool {
                drawFrame();
            }
            return true;
        })
    {
        if (device == nil) {
            status.unavailable = true;
            return;
        }
        commandQueue = [device newCommandQueue];
        layer = makeLayer(device);
    }

    /// Takes the layer out of the window, then ends the render thread and waits for its last frame on the GPU.
    ~MetalParticlePresenter() override
    {
        removeLayer();
        renderThread.stop();
        [lastCommands waitUntilCompleted];
    }

    MetalParticlePresenter(const MetalParticlePresenter&) = delete;
    MetalParticlePresenter(MetalParticlePresenter&&) = delete;
    MetalParticlePresenter& operator=(const MetalParticlePresenter&) = delete;
    MetalParticlePresenter& operator=(MetalParticlePresenter&&) = delete;

    /// Returns whether the layer is in the window.
    [[nodiscard]] bool showsPicture() const override
    {
        return layerPeerId.has_value();
    }

    /// Follows the plot, the display scale, the theme, and the window, which can be another one than before.
    /// Asks for a frame when any of them changed, so a picture that does not move is still drawn again.
    void place(const ParticleFrame& frame) override
    {
        if (layer == nil) {
            return;
        }
        const bool shown = frame.mode != ParticleRenderMode::hidden && !frame.plotInSurface.isEmpty();
        auto* peer = shown ? surface.getPeer() : nullptr;
        if (peer == nullptr || layerPeerId != peer->getUniqueID()) {
            removeLayer();
        }
        LayerPlacement next;
        if (peer != nullptr) {
            const auto* view = (__bridge NSView*)peer->getNativeHandle();
            const NSWindow* window = view.window;
            const auto backingScale = window != nil ? static_cast<float>(window.backingScaleFactor) : 1.0F;
            const auto plotInPeer = peer->getComponent().getLocalArea(&surface, frame.plotInSurface);
            const auto bounds = (plotInPeer * backingScale).getSmallestIntegerContainer();
            if (peer->setNativeUnderlay((__bridge void*)layer, bounds)) {
                layerPeerId = peer->getUniqueID();
                if (refused) {
                    refused = false;
                    status.unavailable = false;
                }
                next = {
                    .size = {bounds.getWidth(), bounds.getHeight()},
                    .panel = activePalette().panel,
                    .scale = backingScale * juce::Component::getApproximateScaleFactorForComponent(&surface),
                    .windowVisible = (window.occlusionState & NSWindowOcclusionStateVisible) != 0,
                };
            } else {
                removeLayer();
                refused = true;
                status.unavailable = true;
            }
        }
        bool changed = false;
        {
            const std::scoped_lock lock(placementMutex);
            changed = next.size != placement.size || next.panel != placement.panel
                || !juce::approximatelyEqual(next.scale, placement.scale)
                || next.windowVisible != placement.windowVisible;
            placement = next;
        }
        if (changed) {
            renderThread.requestFrame();
        }
    }

    /// Draws one frame on the render thread.
    void requestFrame() override
    {
        renderThread.requestFrame();
    }

private:
    /// Draws the pending work on the render thread.
    /// It waits for the layer to hand out a picture first and takes the work after that, so the frame shows the newest.
    /// Without a picture, as in a covered window, it still adds the work to what the passes accumulate,
    /// so the trails are complete when the window shows again.
    void drawFrame()
    {
        LayerPlacement current;
        {
            const std::scoped_lock lock(placementMutex);
            current = placement;
        }
        if (current.size.x <= 0 || current.size.y <= 0) {
            static_cast<void>(queue.take(work, false));
            return;
        }
        if (!passes.has_value()) {
            passes.emplace(device, rendererStyle);
        }
        if (!passes->isReady() || !passes->resize(current.size.x, current.size.y)) {
            static_cast<void>(queue.take(work, false));
            failed = true;
            status.unavailable = true;
            return;
        }
        if (failed) {
            failed = false;
            status.unavailable = false;
        }
        const auto size = CGSizeMake(current.size.x, current.size.y);
        if (!CGSizeEqualToSize(layer.drawableSize, size)) {
            layer.drawableSize = size;
        }
        id<CAMetalDrawable> drawable = current.windowVisible ? [layer nextDrawable] : nil;
        if (!queue.take(work, true)) {
            return;
        }
        id<MTLCommandBuffer> commands = [commandQueue commandBuffer];
        passes->encode(commands, work, current.scale, drawable.texture);
        if (drawable != nil) {
            [commands presentDrawable:drawable];
        }
        [commands commit];
#ifdef JUCE_DEBUG
        // The previous frame has usually finished by now. Otherwise the shown time stays that of an earlier one.
        if (lastCommands.status == MTLCommandBufferStatusCompleted) {
            status.gpuMilliseconds = (lastCommands.GPUEndTime - lastCommands.GPUStartTime) * MILLISECONDS_PER_SECOND;
        }
#endif
        lastCommands = commands;
        status.renderedFrames.fetch_add(1, std::memory_order_relaxed);
    }

    /// Takes the layer out of the window it is in, if that window still exists.
    /// The id finds it, because a new peer can have the address of a deleted one.
    void removeLayer()
    {
        if (!layerPeerId.has_value()) {
            return;
        }
        for (int index = 0; index < juce::ComponentPeer::getNumPeers(); ++index) {
            auto* peer = juce::ComponentPeer::getPeer(index);
            if (peer->getUniqueID() == *layerPeerId) {
                static_cast<void>(peer->setNativeUnderlay(nullptr, {}));
                break;
            }
        }
        layerPeerId.reset();
    }

    /// The component whose window shows the layer.
    juce::Component& surface;
    /// Hands over the work of each frame.
    ParticleQueue& queue;
    /// Receives the frame count, the GPU time, and whether drawing works.
    ParticleStatus& status;
    /// The look the owning plugin chose.
    const ParticleRendererStyle rendererStyle;

    /// The device that draws, or nil without one.
    id<MTLDevice> device;
    /// Runs the frames in order.
    id<MTLCommandQueue> commandQueue;
    /// The newest frame, used by the render thread and, after that has ended, by the destructor.
    id<MTLCommandBuffer> lastCommands;
    /// The layer that shows the particles. The message thread places it, and the render thread draws into it.
    CAMetalLayer* layer;

    /// Guards placement.
    std::mutex placementMutex;
    /// What the render thread draws next.
    LayerPlacement placement;
    /// The window that the layer is in. Message thread only.
    std::optional<juce::uint32> layerPeerId;
    /// Whether the window could not show the layer. Message thread only.
    bool refused {false};

    /// The passes, created for the first frame. Render thread only.
    std::optional<MetalParticlePasses> passes;
    /// The work of the current frame, whose memory the queue reuses. Render thread only.
    ParticleWork work;
    /// Whether the last frame could not be drawn. Render thread only.
    bool failed {false};

    /// Draws the frames. Declared last, so it ends before anything that it uses goes away.
    ParticleRenderThread renderThread;
};
}  // namespace

/// Creates the Metal presenter.
std::unique_ptr<ParticlePresenter> createParticlePresenter(
    juce::Component& surface,
    ParticleQueue& queue,
    ParticleStatus& status,
    const ParticleRendererStyle& style
)
{
    return std::make_unique<MetalParticlePresenter>(surface, queue, status, style);
}
}  // namespace esgrove::plugin_shared
