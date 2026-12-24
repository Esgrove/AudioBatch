/// Declares how a graphics backend runs and reports the offscreen frames of ImageControlRenderBenchmark.

#pragma once

#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"

#include <juce_core/juce_core.h>
#include <juce_graphics/juce_graphics.h>

#include <cstddef>
#include <functional>
#include <vector>

namespace esgrove::plugin_shared
{
/// Native identity of the device that draws.
struct ParticleBenchmarkDevice {
    juce::String gpu;
    juce::String vendor;
    juce::String driver;
};

/// One asynchronously resolved elapsed-time query, indexed within the benchmark phase.
struct ParticleBenchmarkGpuSample {
    std::size_t frameIndex {0};
    double milliseconds {0.0};
};

/// What the report says about the backend.
struct ParticleBenchmarkBackend {
    /// Name of the graphics API.
    juce::String name;
    /// Pixel format of the texture that accumulates the particles.
    juce::String accumulationFormat;
    /// Pixel format of the finished picture.
    juce::String outputFormat;
    /// What the CPU time of a frame covers beyond its submission.
    juce::String cpuTimingBoundary;
    /// What the GPU time of a frame covers.
    juce::String gpuTimingBoundary;
};

/// Draws the production frames of a queue into an offscreen target, on the thread that owns the device.
class ParticleBenchmarkRenderer
{
public:
    ParticleBenchmarkRenderer() = default;

    virtual ~ParticleBenchmarkRenderer() = default;

    ParticleBenchmarkRenderer(const ParticleBenchmarkRenderer&) = delete;
    ParticleBenchmarkRenderer(ParticleBenchmarkRenderer&&) = delete;
    ParticleBenchmarkRenderer& operator=(const ParticleBenchmarkRenderer&) = delete;
    ParticleBenchmarkRenderer& operator=(ParticleBenchmarkRenderer&&) = delete;

    /// Returns the identity of the device.
    [[nodiscard]] virtual ParticleBenchmarkDevice device() const = 0;
    /// Reads the last frame back after finishBatch. Returns an invalid image when the backend does not support it.
    [[nodiscard]] virtual juce::Image readPicture()
    {
        return {};
    }

    /// Transfers the GPU times of the finished frames, outside the CPU timing.
    [[nodiscard]] virtual std::vector<ParticleBenchmarkGpuSample> takeGpuSamples() = 0;
    /// Encodes one frame without waiting for it. Returns false when it could not be encoded.
    [[nodiscard]] virtual bool drawFrame() = 0;
    /// Waits for all encoded frames. Returns false when the GPU reports an error.
    [[nodiscard]] virtual bool finishBatch() = 0;
    /// Allocates the targets of a physical size and starts counting the frames from zero.
    [[nodiscard]] virtual bool prepare(int width, int height, float scale, bool gpuTiming) = 0;
};

[[nodiscard]] ParticleBenchmarkBackend particleBenchmarkBackend();

/// Creates the renderer of the backend this build uses and runs the job with it on the thread that owns its device.
/// The message thread calls it and waits for the job. Returns false when the device does not start.
[[nodiscard]] bool runParticleBenchmark(
    ParticleQueue& queue,
    ParticleStatus& status,
    const ParticleRendererStyle& style,
    const std::function<void(ParticleBenchmarkRenderer&)>& job
);
}  // namespace esgrove::plugin_shared
#endif
