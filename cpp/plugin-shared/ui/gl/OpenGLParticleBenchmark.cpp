/// Runs the frames of ImageControlRenderBenchmark with the OpenGL passes.
/// A small native helper window owns JUCE's real context, and the frames draw into an offscreen framebuffer.

#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
#include "plugin-shared/ui/gl/OpenGLParticleRenderer.h"
#include "plugin-shared/ui/particles/ParticleBenchmark.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"

#include <juce_events/juce_events.h>
#include <juce_gui_basics/juce_gui_basics.h>
#include <juce_opengl/juce_opengl.h>

#include <atomic>
#include <chrono>
#include <functional>
#include <vector>

namespace esgrove::plugin_shared
{
namespace
{
constexpr int POLL_INTERVAL_MILLISECONDS {20};
/// Longest wait for the context to start.
constexpr auto CONTEXT_TIMEOUT {std::chrono::minutes(5)};
/// Native helper geometry never controls the offscreen target geometry.
constexpr int HELPER_SIZE {64};

/// Forwards to the benchmark functions of the production renderer. Used on the GL thread only.
class OpenGLBenchmarkRenderer final : public ParticleBenchmarkRenderer
{
public:
    explicit OpenGLBenchmarkRenderer(OpenGLParticleRenderer& productionRenderer) : renderer(productionRenderer) {}

    ~OpenGLBenchmarkRenderer() override = default;

    OpenGLBenchmarkRenderer(const OpenGLBenchmarkRenderer&) = delete;
    OpenGLBenchmarkRenderer(OpenGLBenchmarkRenderer&&) = delete;
    OpenGLBenchmarkRenderer& operator=(const OpenGLBenchmarkRenderer&) = delete;
    OpenGLBenchmarkRenderer& operator=(OpenGLBenchmarkRenderer&&) = delete;

    [[nodiscard]] ParticleBenchmarkDevice device() const override
    {
        return OpenGLParticleRenderer::benchmarkDevice();
    }

    [[nodiscard]] juce::Image readPicture() override
    {
        return renderer.readBenchmarkPicture();
    }

    [[nodiscard]] std::vector<ParticleBenchmarkGpuSample> takeGpuSamples() override
    {
        return renderer.takeBenchmarkGpuSamples();
    }

    [[nodiscard]] bool drawFrame() override
    {
        return renderer.drawBenchmarkFrame();
    }

    [[nodiscard]] bool finishBatch() override
    {
        return renderer.finishBenchmarkBatch();
    }

    [[nodiscard]] bool prepare(const int width, const int height, const float scale, const bool gpuTiming) override
    {
        return renderer.prepareBenchmark(width, height, scale, gpuTiming);
    }

private:
    OpenGLParticleRenderer& renderer;
};

/// Owns the native peer, real OpenGL context, and renderer in their required destruction order.
/// A timer only boots the context and observes completion. It never paces the measured offscreen frames.
class BenchmarkHost final : private juce::Timer
{
public:
    /// Creates the small visible context helper on the message thread, without production editor or audio work.
    BenchmarkHost(
        ParticleQueue& queue,
        ParticleStatus& status,
        const ParticleRendererStyle& style,
        const std::function<void(ParticleBenchmarkRenderer&)>& jobToRun
    ) :
        renderer(context, queue, status, style),
        job(jobToRun)
    {
        component.setName("ImageControl renderer benchmark context");
        component.setSize(HELPER_SIZE, HELPER_SIZE);
        component.addToDesktop(juce::ComponentPeer::windowIsTemporary);
        component.setVisible(true);
        context.setPreferredVersion({4, 1});
        context.setPreferredProfile(juce::OpenGLProfile::core);
        context.setRenderer(&renderer);
        context.setComponentPaintingEnabled(false);
        context.setContinuousRepainting(false);
        context.attachTo(component);
        startTimer(POLL_INTERVAL_MILLISECONDS);
    }

    /// Joins all queued GL work and releases renderer resources before removing the native component peer.
    ~BenchmarkHost() override
    {
        stopTimer();
        context.detach();
        component.removeFromDesktop();
    }

    BenchmarkHost(const BenchmarkHost&) = delete;
    BenchmarkHost(BenchmarkHost&&) = delete;
    BenchmarkHost& operator=(const BenchmarkHost&) = delete;
    BenchmarkHost& operator=(BenchmarkHost&&) = delete;

    /// Returns whether the job has run.
    [[nodiscard]] bool hasFinished() const noexcept
    {
        return finished.load(std::memory_order_acquire);
    }

private:
    /// Queues one explicit batch job after native attachment and keeps dispatching native lifecycle events.
    void timerCallback() override
    {
        if (finished.load(std::memory_order_acquire)) {
            stopTimer();
            juce::MessageManager::getInstance()->stopDispatchLoop();
            return;
        }
        if (!queued && context.isAttached()) {
            queued = true;
            context.executeOnGLThread(
                [this](juce::OpenGLContext&) {
                    OpenGLBenchmarkRenderer benchmark(renderer);
                    job(benchmark);
                    finished.store(true, std::memory_order_release);
                },
                false
            );
        }
        if (std::chrono::steady_clock::now() - created > CONTEXT_TIMEOUT) {
            stopTimer();
            juce::MessageManager::getInstance()->stopDispatchLoop();
        }
    }

    /// Native peer outlives the context attachment, and context outlives renderer resource cleanup.
    juce::Component component;
    /// Owning OpenGL context attached to the helper component.
    juce::OpenGLContext context;
    /// Production renderer under measurement.
    OpenGLParticleRenderer renderer;
    /// Caller-owned job, which outlives the host.
    const std::function<void(ParticleBenchmarkRenderer&)>& job;
    /// Creation timestamp bounding context attachment wait time.
    std::chrono::steady_clock::time_point created {std::chrono::steady_clock::now()};
    /// Set with release semantics once the GL thread has run the job.
    std::atomic<bool> finished {false};
    /// Whether the job has already been queued.
    bool queued {false};
};
}  // namespace

/// Returns what the report says about OpenGL.
ParticleBenchmarkBackend particleBenchmarkBackend()
{
    return {
        .name = "OpenGL",
#if JUCE_MAC
        .accumulationFormat = "RGBA16F",
#else
        .accumulationFormat = "RGBA32F",
#endif
        .outputFormat = "RGBA8",
        .cpuTimingBoundary = "production offscreen frame encoding + GL binding restore; excludes batch fence wait",
        .gpuTimingBoundary = "asynchronous GL_TIME_ELAPSED around production "
                             "clear/fade/particles/bloom/solid-field/composite; excludes "
                             "target resize and output background clear",
    };
}

/// Runs the job on JUCE's OpenGL thread while the message loop serves the helper window.
bool runParticleBenchmark(
    ParticleQueue& queue,
    ParticleStatus& status,
    const ParticleRendererStyle& style,
    const std::function<void(ParticleBenchmarkRenderer&)>& job
)
{
    const BenchmarkHost host(queue, status, style, job);
    juce::MessageManager::getInstance()->runDispatchLoop();
    return host.hasFinished();
}
}  // namespace esgrove::plugin_shared
#endif
