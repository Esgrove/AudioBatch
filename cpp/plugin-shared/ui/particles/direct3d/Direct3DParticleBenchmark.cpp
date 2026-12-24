/// Runs the frames of ImageControlRenderBenchmark with the Direct3D passes, into an offscreen texture.

#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
#include "plugin-shared/ui/particles/direct3d/Direct3DParticlePasses.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DParticlePresenter.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DParticleTimer.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DSupport.h"
#include "plugin-shared/ui/particles/ParticleBenchmark.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"

#include <juce_core/juce_core.h>
#include <juce_graphics/juce_graphics.h>

#include <chrono>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <span>
#include <thread>
#include <utility>
#include <vector>

namespace esgrove::plugin_shared
{
namespace
{
/// Longest wait for a batch.
constexpr auto BATCH_TIMEOUT {std::chrono::seconds(30)};
/// The format of the swap chain of the plugin.
constexpr DXGI_FORMAT OUTPUT_FORMAT {DXGI_FORMAT_B8G8R8A8_UNORM};
constexpr std::size_t BYTES_PER_PIXEL {4};

/// Draws each frame of the queue into a texture, as the presenter draws it into its swap chain.
class Direct3DBenchmarkRenderer final : public ParticleBenchmarkRenderer
{
public:
    /// Creates the drawing passes, the timer, and the query that marks the end of a batch.
    /// The queue must outlive the renderer.
    Direct3DBenchmarkRenderer(
        const ComPtr<ID3D11Device>& direct3dDevice,
        ParticleQueue& particleQueue,
        const ParticleRendererStyle& style
    ) :
        queue(particleQueue),
        nativeDevice(direct3dDevice),
        passes(direct3dDevice, style),
        timer(*direct3dDevice.Get(), passes.getContext())
    {
        const CD3D11_QUERY_DESC description(D3D11_QUERY_EVENT);
        nativeDevice->CreateQuery(&description, batchEnd.GetAddressOf());
    }

    ~Direct3DBenchmarkRenderer() override = default;

    Direct3DBenchmarkRenderer(const Direct3DBenchmarkRenderer&) = delete;
    Direct3DBenchmarkRenderer(Direct3DBenchmarkRenderer&&) = delete;
    Direct3DBenchmarkRenderer& operator=(const Direct3DBenchmarkRenderer&) = delete;
    Direct3DBenchmarkRenderer& operator=(Direct3DBenchmarkRenderer&&) = delete;

    /// Returns the name, the vendor id, and the driver version of the graphics card.
    [[nodiscard]] ParticleBenchmarkDevice device() const override
    {
        ParticleBenchmarkDevice identity {.gpu = "unavailable", .vendor = "unavailable", .driver = "unavailable"};
        ComPtr<IDXGIDevice> dxgiDevice;
        ComPtr<IDXGIAdapter> adapter;
        DXGI_ADAPTER_DESC description {};
        if (FAILED(nativeDevice.As(&dxgiDevice)) || FAILED(dxgiDevice->GetAdapter(adapter.GetAddressOf()))
            || FAILED(adapter->GetDesc(&description)))
        {
            return identity;
        }
        identity.gpu = juce::String(std::data(description.Description));
        identity.vendor = "PCI " + juce::String::toHexString(static_cast<int>(description.VendorId));
        LARGE_INTEGER version {};
        if (SUCCEEDED(adapter->CheckInterfaceSupport(__uuidof(IDXGIDevice), &version))) {
            const auto high = static_cast<DWORD>(version.HighPart);
            juce::StringArray numbers;
            for (const auto part : {HIWORD(high), LOWORD(high), HIWORD(version.LowPart), LOWORD(version.LowPart)}) {
                numbers.add(juce::String(static_cast<int>(part)));
            }
            identity.driver = numbers.joinIntoString(".");
        }
        return identity;
    }

    /// Copies the target into memory that the processor can read.
    [[nodiscard]] juce::Image readPicture() override
    {
        if (texture == nullptr) {
            return {};
        }
        D3D11_TEXTURE2D_DESC description {};
        texture->GetDesc(&description);
        description.Usage = D3D11_USAGE_STAGING;
        description.BindFlags = 0;
        description.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        ComPtr<ID3D11Texture2D> readable;
        D3D11_MAPPED_SUBRESOURCE mapped {};
        auto& context = passes.getContext();
        if (FAILED(nativeDevice->CreateTexture2D(&description, nullptr, readable.GetAddressOf()))) {
            return {};
        }
        context.CopyResource(readable.Get(), texture.Get());
        if (FAILED(context.Map(readable.Get(), 0, D3D11_MAP_READ, 0, &mapped))) {
            return {};
        }
        juce::Image picture(juce::Image::RGB, size.x, size.y, false, juce::SoftwareImageType());
        {
            const juce::Image::BitmapData pixels(picture, juce::Image::BitmapData::writeOnly);
            const std::span bytes(
                static_cast<const std::uint8_t*>(mapped.pData), mapped.RowPitch * static_cast<std::size_t>(size.y)
            );
            for (int row = 0; row < size.y; ++row) {
                for (int column = 0; column < size.x; ++column) {
                    const auto pixel = bytes.subspan(
                        (static_cast<std::size_t>(row) * mapped.RowPitch)
                            + (static_cast<std::size_t>(column) * BYTES_PER_PIXEL),
                        BYTES_PER_PIXEL
                    );
                    pixels.setPixelColour(column, row, juce::Colour(pixel[2], pixel[1], pixel[0]));
                }
            }
        }
        context.Unmap(readable.Get(), 0);
        return picture;
    }

    /// Returns the times that finishBatch collected.
    [[nodiscard]] std::vector<ParticleBenchmarkGpuSample> takeGpuSamples() override
    {
        return std::exchange(samples, {});
    }

    [[nodiscard]] bool drawFrame() override
    {
        if (target == nullptr || !queue.take(work, true)) {
            return false;
        }
        if (timesFrames) {
            timer.begin();
        }
        const bool drawn = passes.draw(work, *target.Get(), size, scale);
        if (timesFrames) {
            timer.end();
            ++waitingFrames;
        }
        return drawn;
    }

    /// Waits for an event after the last frame, and then collects the GPU time of every frame.
    [[nodiscard]] bool finishBatch() override
    {
        if (batchEnd == nullptr) {
            return false;
        }
        auto& context = passes.getContext();
        context.End(batchEnd.Get());
        context.Flush();
        const auto deadline = std::chrono::steady_clock::now() + BATCH_TIMEOUT;
        const auto inTime = [deadline] {
            std::this_thread::yield();
            return std::chrono::steady_clock::now() < deadline;
        };
        HRESULT finished = context.GetData(batchEnd.Get(), nullptr, 0, 0);
        while (finished == S_FALSE && inTime()) {
            finished = context.GetData(batchEnd.Get(), nullptr, 0, 0);
        }
        while (finished == S_OK && waitingFrames > 0) {
            if (const auto milliseconds = timer.takeMilliseconds()) {
                if (*milliseconds >= 0.0) {
                    samples.push_back({.frameIndex = nextFrame, .milliseconds = *milliseconds});
                }
                ++nextFrame;
                --waitingFrames;
            } else if (!inTime()) {
                return false;
            }
        }
        return finished == S_OK && nativeDevice->GetDeviceRemovedReason() == S_OK;
    }

    /// Creates the texture, and draws an empty frame so that the passes create theirs.
    [[nodiscard]] bool prepare(
        const int width,
        const int height,
        const float physicalScale,
        const bool gpuTiming
    ) override
    {
        if (!passes.isReady() || width <= 0 || height <= 0 || !std::isfinite(physicalScale) || physicalScale <= 0.0F
            || !finishBatch())
        {
            return false;
        }
        samples.clear();
        scale = physicalScale;
        timesFrames = gpuTiming;
        nextFrame = 0;
        const juce::Point newSize {width, height};
        if (target != nullptr && size == newSize) {
            return true;
        }
        size = newSize;
        const CD3D11_TEXTURE2D_DESC description(
            OUTPUT_FORMAT, static_cast<UINT>(width), static_cast<UINT>(height), 1, 1, D3D11_BIND_RENDER_TARGET
        );
        if (FAILED(nativeDevice->CreateTexture2D(&description, nullptr, texture.ReleaseAndGetAddressOf()))
            || FAILED(nativeDevice->CreateRenderTargetView(texture.Get(), nullptr, target.ReleaseAndGetAddressOf())))
        {
            return false;
        }
        const ParticleWork empty {
            .frame = {.plotInSurface = {}, .mode = ParticleRenderMode::particles},
            .particles = {},
            .clear = true,
        };
        return passes.draw(empty, *target.Get(), size, scale);
    }

private:
    /// Hands over the work of each frame. Outlives this object.
    ParticleQueue& queue;
    /// Device of the passes.
    ComPtr<ID3D11Device> nativeDevice;
    /// The production passes.
    Direct3DParticlePasses passes;
    /// Measures the frames.
    Direct3DParticleTimer timer;
    /// Tells when the GPU has finished a batch.
    ComPtr<ID3D11Query> batchEnd;
    /// Texture that stands in for the swap chain.
    ComPtr<ID3D11Texture2D> texture;
    /// Access to the texture for drawing.
    ComPtr<ID3D11RenderTargetView> target;
    /// Work of the current frame, whose memory the queue reuses.
    ParticleWork work;
    /// GPU times that no one took yet.
    std::vector<ParticleBenchmarkGpuSample> samples;
    /// Size of the texture.
    juce::Point<int> size;

    /// Index of the next frame to finish within the current phase.
    std::size_t nextFrame {0};
    /// Measured frames whose time has not arrived.
    std::size_t waitingFrames {0};
    /// Physical pixels per logical pixel.
    float scale {1.0F};
    /// Whether to measure the GPU time.
    bool timesFrames {false};
};
}  // namespace

/// Returns what the report says about Direct3D.
ParticleBenchmarkBackend particleBenchmarkBackend()
{
    return {
        .name = "Direct3D 11",
        .accumulationFormat = "RGBA32F, or RGBA16F on a device that cannot blend it",
        .outputFormat = "BGRA8",
        .cpuTimingBoundary = "production offscreen frame encoding; excludes the wait for the batch",
        .gpuTimingBoundary = "timestamps around production clear/fade/particles/bloom/solid-field/composite",
    };
}

/// Runs the job on the calling thread, on the graphics card that the plugin would use.
bool runParticleBenchmark(
    ParticleQueue& queue,
    ParticleStatus& /*status*/,
    const ParticleRendererStyle& style,
    const std::function<void(ParticleBenchmarkRenderer&)>& job
)
{
    const auto device = createHardwareParticleDevice();
    if (device == nullptr) {
        return false;
    }
    Direct3DBenchmarkRenderer renderer(device, queue, style);
    job(renderer);
    return true;
}
}  // namespace esgrove::plugin_shared
#endif
