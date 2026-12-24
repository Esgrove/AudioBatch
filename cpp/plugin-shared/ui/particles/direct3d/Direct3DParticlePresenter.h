/// Declares Direct3DParticlePresenter, the Direct3D 11 backend of ParticleRenderer.
/// It shows a swap chain behind everything that JUCE draws in the window of the surface.

#pragma once

#include "plugin-shared/ui/particles/direct3d/Direct3DParticlePasses.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DParticleTimer.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DSupport.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#include "plugin-shared/ui/particles/ParticleRenderThread.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <atomic>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>

namespace esgrove::plugin_shared
{
/// Creates the device of a presenter, or returns a null pointer when there is none to use.
using ParticleDeviceFactory = std::function<ComPtr<ID3D11Device>()>;

/// Where the plot is in the window, in physical pixels, and what surrounds it there.
struct ParticlePlacement {
    /// The plot from the top left of the window. Empty while there is nothing to show or no window.
    juce::Rectangle<int> bounds;
    /// Panel colour of the active theme, which shows outside the rounded corners of the plot.
    juce::uint32 panel {0};
    /// Physical pixels per logical pixel of the surface.
    float scale {1.0F};

    [[nodiscard]] bool operator==(const ParticlePlacement& other) const noexcept;
};

/// The underlay that a window shows, as the presenter last set it.
struct ParticleUnderlay {
    /// Content of the underlay, or null while there is none.
    ComPtr<IDXGISwapChain2> swapChain;
    /// The window. Owned by JUCE, and valid only while ComponentPeer::isValidPeer confirms it.
    juce::ComponentPeer* peer {nullptr};
    /// Place of the underlay in the window.
    juce::Rectangle<int> bounds;
    /// Identity of the window, because a new one can have the address of an old one.
    std::uint32_t peerId {0};
    /// Rendering engine of the window, which decides whether it can show an underlay.
    int renderingEngine {-1};
};

/// How an attempt to show a frame ended.
enum class ParticleFrameResult : std::uint8_t {
    /// The frame is on its way to the display.
    shown,
    /// The device is gone or could not be created. Another attempt starts with a new one.
    deviceLost,
    /// The device works, but cannot draw a plot of this size.
    unusableSize,
};

/// Draws the particles into a swap chain of its own.
///
/// The message thread places the swap chain in the window and shows it once it holds a frame.
/// The render thread owns the device and everything created from it, and replaces them after the device is lost.
class Direct3DParticlePresenter final : public ParticlePresenter
{
public:
    Direct3DParticlePresenter(
        juce::Component& surfaceToFollow,
        ParticleQueue& particleQueue,
        ParticleStatus& particleStatus,
        const ParticleRendererStyle& style,
        ParticleDeviceFactory deviceFactory
    );

    ~Direct3DParticlePresenter() override;

    Direct3DParticlePresenter(const Direct3DParticlePresenter&) = delete;
    Direct3DParticlePresenter(Direct3DParticlePresenter&&) = delete;
    Direct3DParticlePresenter& operator=(const Direct3DParticlePresenter&) = delete;
    Direct3DParticlePresenter& operator=(Direct3DParticlePresenter&&) = delete;

    [[nodiscard]] bool showsPicture() const override;
    void place(const ParticleFrame& frame) override;
    void requestFrame() override;

private:
    [[nodiscard]] ParticleFrameResult showFrame(const ParticlePlacement& target);
    [[nodiscard]] bool createDevice();
    [[nodiscard]] bool createSwapChain(juce::Point<int> size);
    [[nodiscard]] bool drawFrame();
    [[nodiscard]] bool isDeviceLost() const;
    [[nodiscard]] bool resizeSwapChain(juce::Point<int> size);
    [[nodiscard]] bool waitForSwapChain();

    void publishSwapChain(ComPtr<IDXGISwapChain2> shown);
    void releaseDevice();
    void removeUnderlay();
    void updateUnderlay(juce::ComponentPeer* peer, juce::Rectangle<int> bounds);

    /// Look of the plugin.
    const ParticleRendererStyle rendererStyle;
    /// Creates the device on the render thread.
    const ParticleDeviceFactory createDeviceToUse;
    /// Component whose window shows the particles. Outlives the presenter.
    juce::Component& surface;
    /// Work of the producer and the editor. Outlives the presenter.
    ParticleQueue& queue;
    /// Results for the editor. Outlives the presenter.
    ParticleStatus& status;

    /// What the window shows. Used on the message thread.
    ParticleUnderlay underlay;
    /// Last placement before drawing failed, or last retry since then, on the millisecond counter.
    /// Used on the message thread.
    juce::uint32 lastAttemptMilliseconds {0};
    /// Whether the window refused the underlay. Used on the message thread.
    bool underlayRefused {false};
    /// Whether the status says that the renderer is unavailable. Used on the message thread.
    bool reportedUnavailable {false};

    /// Guards placement and presentedSwapChain.
    std::mutex sharedMutex;
    /// Newest place of the plot, from the message thread.
    ParticlePlacement placement;
    /// Swap chain with at least one frame, from the render thread, or null after the device was lost.
    ComPtr<IDXGISwapChain2> presentedSwapChain;
    /// Whether the render thread cannot draw the plot.
    std::atomic<bool> drawingFailed {false};

    /// Device of the renderer. This and all below belong to the render thread.
    ComPtr<ID3D11Device> device;
    /// Passes on the device.
    std::unique_ptr<Direct3DParticlePasses> passes;
    /// Measures the frames of the passes.
    std::unique_ptr<Direct3DParticleTimer> timer;
    /// The surface of the frames.
    ComPtr<IDXGISwapChain2> swapChain;
    /// Work of the frame being drawn. Its particle memory goes back to the queue.
    ParticleWork work;
    /// Size of the swap chain in physical pixels.
    juce::Point<int> swapChainSize;
    /// Signalled when the swap chain takes another frame. Owned by this object, or null without a swap chain.
    HANDLE frameLatency {nullptr};
    /// Whether the swap chain already said that it takes the next frame.
    bool swapChainReady {false};

    /// Runs drawFrame. Declared last, so it ends before what it uses.
    ParticleRenderThread renderThread;
};

[[nodiscard]] ComPtr<ID3D11Device> createHardwareParticleDevice();
}  // namespace esgrove::plugin_shared
