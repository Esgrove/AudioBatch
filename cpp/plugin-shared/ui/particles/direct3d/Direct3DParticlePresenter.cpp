/// Implements the Direct3D 11 backend of ParticleRenderer:
/// the placement of the swap chain behind JUCE's drawing on the message thread,
/// and its device, frame pacing, and recovery on the render thread.

#include "plugin-shared/ui/particles/direct3d/Direct3DParticlePresenter.h"

#include "plugin-shared/ui/particles/direct3d/Direct3DParticlePasses.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DParticleTimer.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DSupport.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#include "plugin-shared/ui/Theme.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <atomic>
#include <memory>
#include <mutex>
#include <utility>

namespace esgrove::plugin_shared
{
namespace
{
/// Buffers of the swap chain: one on the display and one to draw into.
constexpr UINT SWAP_CHAIN_BUFFER_COUNT {2};
/// The swap chain signals when it takes another frame.
constexpr UINT SWAP_CHAIN_FLAGS {DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT};
/// Longest wait for the swap chain before the render thread looks whether it should end, in milliseconds.
constexpr DWORD SWAP_CHAIN_WAIT_MILLISECONDS {50};
/// How often a frame is tried with a new device before the renderer counts as unavailable.
constexpr int MAX_DEVICE_ATTEMPTS {3};
/// Time between two frames that are tried while drawing fails, in milliseconds.
/// Each of them can create several devices, so it is much longer than a display refresh.
constexpr juce::uint32 RETRY_INTERVAL_MILLISECONDS {1000};

/// Returns whether Windows draws with the processor on this device, as it does without a graphics driver.
bool isSoftwareDevice(const ComPtr<ID3D11Device>& device)
{
    ComPtr<IDXGIDevice> dxgiDevice;
    ComPtr<IDXGIAdapter> adapter;
    ComPtr<IDXGIAdapter1> describedAdapter;
    DXGI_ADAPTER_DESC1 description {};
    return FAILED(device.As(&dxgiDevice)) || FAILED(dxgiDevice->GetAdapter(adapter.GetAddressOf()))
        || FAILED(adapter.As(&describedAdapter)) || FAILED(describedAdapter->GetDesc1(&description))
        || (description.Flags & static_cast<UINT>(DXGI_ADAPTER_FLAG_SOFTWARE)) != 0;
}

/// Returns where the plot of a frame is in the window of the surface, and the panel of the active theme around it.
ParticlePlacement placementIn(
    juce::ComponentPeer& peer,
    const juce::Component& surface,
    const juce::Rectangle<float> plot
)
{
    const auto platformScale = static_cast<float>(peer.getPlatformScaleFactor());
    // The approximate scale of a component leaves out the global one.
    const float surfaceScale = juce::Component::getApproximateScaleFactorForComponent(&surface)
        * juce::Desktop::getInstance().getGlobalScaleFactor();
    return {
        .bounds = paintedPixels(peer, surface, plot, platformScale),
        .panel = activePalette().panel,
        .scale = surfaceScale * platformScale,
    };
}
}  // namespace

/// Returns whether two placements show the same pixels.
bool ParticlePlacement::operator==(const ParticlePlacement& other) const noexcept
{
    return bounds == other.bounds && panel == other.panel && juce::exactlyEqual(scale, other.scale);
}

/// Starts the render thread, which creates the device for the first frame.
Direct3DParticlePresenter::Direct3DParticlePresenter(
    juce::Component& surfaceToFollow,
    ParticleQueue& particleQueue,
    ParticleStatus& particleStatus,
    const ParticleRendererStyle& style,
    ParticleDeviceFactory deviceFactory
) :
    rendererStyle(style),
    createDeviceToUse(std::move(deviceFactory)),
    surface(surfaceToFollow),
    queue(particleQueue),
    status(particleStatus),
    renderThread([this] { return drawFrame(); })
{}

/// Takes the swap chain out of the window, ends the render thread, and releases the device.
Direct3DParticlePresenter::~Direct3DParticlePresenter()
{
    removeUnderlay();
    renderThread.stop();
    releaseDevice();
}

/// Returns whether the window shows a swap chain, which holds a frame from the start.
bool Direct3DParticlePresenter::showsPicture() const
{
    return underlay.peer != nullptr && !underlayRefused;
}

/// Follows the plot, the window, the theme, and a replaced swap chain.
/// A moved or resized plot and another theme also request a frame,
/// because the editor requests none for a picture that stands still.
/// While drawing fails, it requests a frame at intervals,
/// because the editors request none while the renderer is unavailable, and a lost device can return.
void Direct3DParticlePresenter::place(const ParticleFrame& frame)
{
    auto* peer = surface.getPeer();
    const bool shown = peer != nullptr && frame.mode != ParticleRenderMode::hidden && !frame.plotInSurface.isEmpty();
    const auto newest = shown ? placementIn(*peer, surface, frame.plotInSurface) : ParticlePlacement {};
    bool changed = false;
    {
        const std::scoped_lock lock(sharedMutex);
        changed = newest != placement;
        placement = newest;
    }
    updateUnderlay(shown ? peer : nullptr, newest.bounds);
    const bool failed = drawingFailed.load();
    const bool unavailable = underlayRefused || failed;
    if (std::exchange(reportedUnavailable, unavailable) != unavailable) {
        status.unavailable = unavailable;
    }
    const auto now = juce::Time::getMillisecondCounter();
    const bool retries = failed && now - lastAttemptMilliseconds >= RETRY_INTERVAL_MILLISECONDS;
    if (!failed || retries) {
        lastAttemptMilliseconds = now;
    }
    if (changed || retries) {
        renderThread.requestFrame();
    }
}

/// Wakes the render thread.
void Direct3DParticlePresenter::requestFrame()
{
    renderThread.requestFrame();
}

/// Draws the pending work into the swap chain and presents it. Runs on the render thread.
ParticleFrameResult Direct3DParticlePresenter::showFrame(const ParticlePlacement& target)
{
    const juce::Point<int> size {target.bounds.getWidth(), target.bounds.getHeight()};
    if (device == nullptr && !createDevice()) {
        return ParticleFrameResult::deviceLost;
    }
    ComPtr<ID3D11Texture2D> buffer;
    ComPtr<ID3D11RenderTargetView> output;
    if (!resizeSwapChain(size) || FAILED(swapChain->GetBuffer(0, IID_PPV_ARGS(buffer.GetAddressOf())))
        || FAILED(device->CreateRenderTargetView(buffer.Get(), nullptr, output.GetAddressOf())))
    {
        return isDeviceLost() ? ParticleFrameResult::deviceLost : ParticleFrameResult::unusableSize;
    }
    timer->begin();
    const bool drawn = passes->draw(work, *output.Get(), size, target.scale);
    timer->end();
    if (!drawn) {
        return isDeviceLost() ? ParticleFrameResult::deviceLost : ParticleFrameResult::unusableSize;
    }
    // Waits for the next refresh of the display, which the wait for the swap chain paces.
    if (FAILED(swapChain->Present(1, 0))) {
        return ParticleFrameResult::deviceLost;
    }
    swapChainReady = false;
    if (const auto milliseconds = timer->takeMilliseconds()) {
        status.gpuMilliseconds.store(*milliseconds, std::memory_order_relaxed);
    }
    status.renderedFrames.fetch_add(1, std::memory_order_relaxed);
    publishSwapChain(swapChain);
    return ParticleFrameResult::shown;
}

/// Creates the device with its passes and its timer. Returns false when any of them is not usable.
bool Direct3DParticlePresenter::createDevice()
{
    device = createDeviceToUse();
    if (device == nullptr) {
        return false;
    }
    passes = std::make_unique<Direct3DParticlePasses>(device, rendererStyle);
    timer = std::make_unique<Direct3DParticleTimer>(*device.Get(), passes->getContext());
    return passes->isReady();
}

/// Creates a swap chain that a window composes, and that holds one frame at most, so the picture is never late.
bool Direct3DParticlePresenter::createSwapChain(const juce::Point<int> size)
{
    const DXGI_SWAP_CHAIN_DESC1 description {
        .Width = static_cast<UINT>(size.x),
        .Height = static_cast<UINT>(size.y),
        .Format = DXGI_FORMAT_B8G8R8A8_UNORM,
        .Stereo = FALSE,
        .SampleDesc = {.Count = 1, .Quality = 0},
        .BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT,
        .BufferCount = SWAP_CHAIN_BUFFER_COUNT,
        .Scaling = DXGI_SCALING_STRETCH,
        .SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD,
        .AlphaMode = DXGI_ALPHA_MODE_IGNORE,
        .Flags = SWAP_CHAIN_FLAGS,
    };
    ComPtr<IDXGIDevice> dxgiDevice;
    ComPtr<IDXGIAdapter> adapter;
    ComPtr<IDXGIFactory2> factory;
    ComPtr<IDXGISwapChain1> created;
    if (FAILED(device.As(&dxgiDevice)) || FAILED(dxgiDevice->GetAdapter(adapter.GetAddressOf()))
        || FAILED(adapter->GetParent(IID_PPV_ARGS(factory.GetAddressOf())))
        || FAILED(factory->CreateSwapChainForComposition(device.Get(), &description, nullptr, created.GetAddressOf()))
        || FAILED(created.As(&swapChain)) || FAILED(swapChain->SetMaximumFrameLatency(1)))
    {
        swapChain.Reset();
        return false;
    }
    frameLatency = swapChain->GetFrameLatencyWaitableObject();
    swapChainSize = size;
    // The first signal stands for the frame that follows, so a later wait must not find it.
    swapChainReady = waitForSwapChain();
    return true;
}

/// Draws the newest work when the swap chain takes a frame. Runs on the render thread.
/// Returns false when the swap chain takes none yet. The work then stays in the queue and adds up.
/// A frame that loses the device is tried again with a new one.
/// After repeated failures the renderer is unavailable until a later request succeeds, which place repeats.
bool Direct3DParticlePresenter::drawFrame()
{
    if (swapChain != nullptr && !swapChainReady) {
        if (waitForSwapChain()) {
            swapChainReady = true;
        } else if (isDeviceLost()) {
            releaseDevice();
        } else {
            return false;
        }
    }
    ParticlePlacement target;
    {
        const std::scoped_lock lock(sharedMutex);
        target = placement;
    }
    if (!queue.take(work, !target.bounds.isEmpty())) {
        return true;
    }
    auto result = ParticleFrameResult::deviceLost;
    for (int attempt = 0; attempt < MAX_DEVICE_ATTEMPTS && result == ParticleFrameResult::deviceLost; ++attempt) {
        result = showFrame(target);
        if (result == ParticleFrameResult::deviceLost) {
            releaseDevice();
        }
    }
    drawingFailed = result != ParticleFrameResult::shown;
    return true;
}

/// Returns whether the device stopped working, such as after a driver update or a reset of the graphics card.
bool Direct3DParticlePresenter::isDeviceLost() const
{
    return device == nullptr || FAILED(device->GetDeviceRemovedReason());
}

/// Gives the swap chain the size of the plot. The window keeps its last frame until the next one is presented.
bool Direct3DParticlePresenter::resizeSwapChain(const juce::Point<int> size)
{
    if (swapChain == nullptr) {
        return createSwapChain(size);
    }
    if (swapChainSize == size) {
        return true;
    }
    // Direct3D keeps the views of the old buffers until the context forgets them.
    auto& context = passes->getContext();
    context.ClearState();
    context.Flush();
    if (FAILED(swapChain->ResizeBuffers(
            SWAP_CHAIN_BUFFER_COUNT,
            static_cast<UINT>(size.x),
            static_cast<UINT>(size.y),
            DXGI_FORMAT_UNKNOWN,
            SWAP_CHAIN_FLAGS
        )))
    {
        return false;
    }
    swapChainSize = size;
    return true;
}

/// Waits a short time until the swap chain takes another frame, and returns whether it does.
/// A window that is not visible can stop taking frames.
bool Direct3DParticlePresenter::waitForSwapChain()
{
    return WaitForSingleObjectEx(frameLatency, SWAP_CHAIN_WAIT_MILLISECONDS, FALSE) == WAIT_OBJECT_0;
}

/// Hands the swap chain to the message thread, which shows it at the next display refresh.
void Direct3DParticlePresenter::publishSwapChain(ComPtr<IDXGISwapChain2> shown)
{
    const std::scoped_lock lock(sharedMutex);
    presentedSwapChain = std::move(shown);
}

/// Releases the device and everything created from it. The picture is lost with it.
/// Runs on the render thread, or after that has ended.
void Direct3DParticlePresenter::releaseDevice()
{
    publishSwapChain(nullptr);
    swapChain.Reset();
    if (frameLatency != nullptr) {
        CloseHandle(frameLatency);
        frameLatency = nullptr;
    }
    swapChainReady = false;
    timer.reset();
    passes.reset();
    device.Reset();
}

/// Takes the swap chain out of the window, unless the window is already gone.
void Direct3DParticlePresenter::removeUnderlay()
{
    if (underlay.peer != nullptr && juce::ComponentPeer::isValidPeer(underlay.peer)
        && underlay.peer->getUniqueID() == underlay.peerId)
    {
        static_cast<void>(underlay.peer->setNativeUnderlay(nullptr, {}));
    }
    underlay = {};
}

/// Shows the presented swap chain at its place in the window, or nothing without a window.
/// The window keeps an underlay by itself, so it is set only when something about it changed.
/// A swap chain whose device was lost stays until its successor holds a frame.
void Direct3DParticlePresenter::updateUnderlay(juce::ComponentPeer* const peer, const juce::Rectangle<int> bounds)
{
    ComPtr<IDXGISwapChain2> presented;
    {
        const std::scoped_lock lock(sharedMutex);
        presented = presentedSwapChain;
    }
    if (peer == nullptr) {
        removeUnderlay();
        underlayRefused = false;
        return;
    }
    const bool sameWindow = underlay.peer == peer && underlay.peerId == peer->getUniqueID();
    if (!sameWindow) {
        removeUnderlay();
    }
    if (presented == nullptr) {
        presented = underlay.swapChain;
    }
    const int renderingEngine = peer->getCurrentRenderingEngine();
    if (presented == nullptr
        || (sameWindow && !underlayRefused && underlay.swapChain == presented && underlay.bounds == bounds
            && underlay.renderingEngine == renderingEngine))
    {
        return;
    }
    underlayRefused = !peer->setNativeUnderlay(presented.Get(), bounds);
    underlay = {
        .swapChain = std::move(presented),
        .peer = peer,
        .bounds = bounds,
        .peerId = peer->getUniqueID(),
        .renderingEngine = renderingEngine,
    };
}

/// Creates a device on the graphics card.
/// Returns a null pointer without one, because the processor is too slow for the particles.
ComPtr<ID3D11Device> createHardwareParticleDevice()
{
    auto device = createParticleDevice(D3D_DRIVER_TYPE_HARDWARE);
    if (device != nullptr && isSoftwareDevice(device)) {
        device.Reset();
    }
    return device;
}

/// Creates the Direct3D presenter.
std::unique_ptr<ParticlePresenter> createParticlePresenter(
    juce::Component& surface,
    ParticleQueue& queue,
    ParticleStatus& status,
    const ParticleRendererStyle& style
)
{
    return std::make_unique<Direct3DParticlePresenter>(surface, queue, status, style, createHardwareParticleDevice);
}
}  // namespace esgrove::plugin_shared
