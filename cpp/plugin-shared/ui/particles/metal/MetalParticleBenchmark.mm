/// Runs the frames of ImageControlRenderBenchmark with the Metal passes, into an offscreen texture.

#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
#include "plugin-shared/ui/particles/metal/MetalParticlePasses.h"
#include "plugin-shared/ui/particles/ParticleBenchmark.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>

#include <juce_core/juce_core.h>

#include <cmath>
#include <cstddef>
#include <functional>
#include <utility>
#include <vector>

namespace esgrove::plugin_shared
{
namespace
{
constexpr double MILLISECONDS_PER_SECOND {1000.0};

/// Encodes each frame of the queue into a command buffer of its own, as the presenter does.
class MetalBenchmarkRenderer final : public ParticleBenchmarkRenderer
{
public:
    MetalBenchmarkRenderer(
        id<MTLDevice> metalDevice,
        ParticleQueue& particleQueue,
        const ParticleRendererStyle& style
    ) :
        queue(particleQueue),
        commandQueue([metalDevice newCommandQueue]),
        passes(metalDevice, style)
    {}

    ~MetalBenchmarkRenderer() override = default;

    MetalBenchmarkRenderer(const MetalBenchmarkRenderer&) = delete;
    MetalBenchmarkRenderer(MetalBenchmarkRenderer&&) = delete;
    MetalBenchmarkRenderer& operator=(const MetalBenchmarkRenderer&) = delete;
    MetalBenchmarkRenderer& operator=(MetalBenchmarkRenderer&&) = delete;

    /// Returns the name of the GPU and the system version, which has the driver.
    [[nodiscard]] ParticleBenchmarkDevice device() const override
    {
        return {
            .gpu = juce::String::fromUTF8(commandQueue.device.name.UTF8String),
            .vendor = "Apple",
            .driver = juce::String::fromUTF8(NSProcessInfo.processInfo.operatingSystemVersionString.UTF8String),
        };
    }

    [[nodiscard]] std::vector<ParticleBenchmarkGpuSample> takeGpuSamples() override
    {
        return std::exchange(samples, {});
    }

    [[nodiscard]] bool drawFrame() override
    {
        @autoreleasepool {
            if (output == nil || !queue.take(work, true)) {
                return false;
            }
            id<MTLCommandBuffer> commands = [commandQueue commandBuffer];
            passes.encode(commands, work, scale, output);
            [commands commit];
            batch.push_back(commands);
            return true;
        }
    }

    [[nodiscard]] bool finishBatch() override
    {
        bool completed = true;
        for (id<MTLCommandBuffer> commands : batch) {
            [commands waitUntilCompleted];
            completed = completed && commands.status == MTLCommandBufferStatusCompleted;
            if (timesFrames) {
                samples.push_back({
                    .frameIndex = nextFrame,
                    .milliseconds = (commands.GPUEndTime - commands.GPUStartTime) * MILLISECONDS_PER_SECOND,
                });
            }
            ++nextFrame;
        }
        batch.clear();
        return completed;
    }

    [[nodiscard]] bool prepare(
        const int width,
        const int height,
        const float physicalScale,
        const bool gpuTiming
    ) override
    {
        if (!passes.isReady() || !std::isfinite(physicalScale) || physicalScale <= 0.0F || !finishBatch()
            || !passes.resize(width, height))
        {
            return false;
        }
        static_cast<void>(takeGpuSamples());
        scale = physicalScale;
        timesFrames = gpuTiming;
        nextFrame = 0;
        const auto columns = static_cast<NSUInteger>(width);
        const auto rows = static_cast<NSUInteger>(height);
        if (output == nil || output.width != columns || output.height != rows) {
            auto* descriptor = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:METAL_PARTICLE_OUTPUT_FORMAT
                                                                                  width:columns
                                                                                 height:rows
                                                                              mipmapped:NO];
            descriptor.storageMode = MTLStorageModePrivate;
            descriptor.usage = MTLTextureUsageRenderTarget;
            output = [commandQueue.device newTextureWithDescriptor:descriptor];
        }
        return output != nil;
    }

private:
    /// Hands over the work of each frame.
    ParticleQueue& queue;
    /// Runs the command buffers and gives access to the device.
    id<MTLCommandQueue> commandQueue;
    /// The frames since the last wait.
    std::vector<id<MTLCommandBuffer>> batch;
    /// The offscreen target of the composite.
    id<MTLTexture> output;
    /// Encodes the render passes of a frame.
    MetalParticlePasses passes;
    /// The work of the current frame, reused between frames.
    ParticleWork work;
    /// GPU times of the finished frames.
    std::vector<ParticleBenchmarkGpuSample> samples;

    /// Index of the next frame to finish within the current phase.
    std::size_t nextFrame {0};
    /// Physical pixels per logical pixel.
    float scale {1.0F};
    /// Whether finished frames record their GPU times.
    bool timesFrames {false};
};
}  // namespace

/// Returns what the report says about Metal.
ParticleBenchmarkBackend particleBenchmarkBackend()
{
    return {
        .name = "Metal",
        .accumulationFormat = "RGBA16F",
        .outputFormat = "BGRA8",
        .cpuTimingBoundary = "production offscreen frame encoding and commit; excludes the wait for the batch",
        .gpuTimingBoundary = "GPUStartTime to GPUEndTime of the frame's command buffer, which holds every production "
                             "pass and the background clear; frames of a batch may overlap",
    };
}

/// Runs the job on the calling thread, since Metal needs no context.
bool runParticleBenchmark(
    ParticleQueue& queue,
    ParticleStatus& /*status*/,
    const ParticleRendererStyle& style,
    const std::function<void(ParticleBenchmarkRenderer&)>& job
)
{
    id<MTLDevice> device = MTLCreateSystemDefaultDevice();
    if (device == nil) {
        return false;
    }
    MetalBenchmarkRenderer renderer(device, queue, style);
    job(renderer);
    return true;
}
}  // namespace esgrove::plugin_shared
#endif
