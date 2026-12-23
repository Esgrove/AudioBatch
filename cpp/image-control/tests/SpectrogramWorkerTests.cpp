/// Tests SpectrogramWorker on its own thread with a real analyzer ring and renderer, without an OpenGL context:
/// queued audio becomes particles for the renderer, the audio is discarded unanalyzed while analysis is off,
/// and a producer much faster than real time cannot keep the worker from finishing its passes.
/// Its position profile puts energy at the right height,
/// reads equal sines alike across tiers, and leaves nothing stale.
/// Also tests the renderer's bounded pending-particle hand-off
/// and its context capability rule entirely on the CPU.

#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/analysis/StereoPositionCurve.h"
#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/ui/gl/Particle.h"
#include "plugin-shared/ui/gl/ParticleRenderer.h"
#include "tests/TestSignals.h"
#include "tests/ViewInteractionTestSupport.h"
#include "ui/PositionProfile.h"
#include "ui/SpatialSpectrogramView.h"
#include "ui/SpectrogramParticles.h"
#include "ui/SpectrogramWorker.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>
#include <juce_opengl/juce_opengl.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <iterator>
#include <mutex>
#include <numbers>
#include <span>
#include <thread>
#include <vector>

namespace esgrove::plugin_shared::test
{
/// Asserts the CPU hand-off contract without attaching a context or calling any OpenGL entry points.
struct ParticleRendererTestAccess {
    /// Observes a renderer that outlives these CPU-only assertions.
    explicit ParticleRendererTestAccess(ParticleRenderer& rendererToTest) : renderer(rendererToTest) {}

    /// Leaves the test-owned renderer untouched when this non-owning accessor goes out of scope.
    ~ParticleRendererTestAccess() = default;

    ParticleRendererTestAccess(const ParticleRendererTestAccess&) = delete;
    ParticleRendererTestAccess(ParticleRendererTestAccess&&) = delete;
    ParticleRendererTestAccess& operator=(const ParticleRendererTestAccess&) = delete;
    ParticleRendererTestAccess& operator=(ParticleRendererTestAccess&&) = delete;

    /// Checks the entire retained sequence and clear flag while respecting the pending-work mutex.
    void expectPending(const std::span<const Particle> expected, const bool clear) const
    {
        const std::scoped_lock lock(renderer.pendingMutex);
        EXPECT_TRUE(
            std::ranges::equal(
                renderer.pending.particles, expected, [](const Particle& actual, const Particle& wanted) {
                    return juce::approximatelyEqual(actual.x, wanted.x);
                }
            )
        );
        EXPECT_EQ(renderer.pending.clear, clear);
    }

    /// Renderer owned by the test, which outlives this accessor.
    ParticleRenderer& renderer;
};
}  // namespace esgrove::plugin_shared::test

namespace esgrove::image_control::test
{
using plugin_shared::ANALYZER_FIFO_FRAMES;
using plugin_shared::MAX_PENDING_PARTICLES;
using plugin_shared::ParticleContextCapabilities;
using plugin_shared::ParticleRenderer;
using plugin_shared::StereoSampleFifo;
using plugin_shared::supportsParticleRendering;
using plugin_shared::test::ParticleRendererTestAccess;

namespace
{
/// Frames of audio queued in the tests, a sixth of a second at 48 kHz.
constexpr std::size_t QUEUED_FRAMES {8192};
/// Frequency of the test tone, in Hz.
constexpr double TONE_FREQUENCY {1000.0};
/// Amplitude of the test tone.
constexpr float TONE_AMPLITUDE {0.5F};
/// Longest wait for the worker in the tests.
constexpr std::chrono::seconds WAIT_LIMIT {5};

/// A sine in one or both channels and the stereo position it belongs at.
struct SinePlacement {
    /// Samples of the left channel.
    std::span<const float> left;
    /// Samples of the right channel.
    std::span<const float> right;
    /// Stereo position, +1 for full left and -1 for full right.
    double position {0.0};
};

/// Something that ends what the position profile has averaged.
enum class ProfileChange : std::uint8_t { clear, rate, tap, stopAnalysis, profileOff };

/// Builds distinct CPU-only markers so the assertions distinguish oldest from newest retained particles.
std::vector<Particle> numberedParticles(const std::size_t count)
{
    std::vector<Particle> particles(count);
    for (std::size_t index = 0; index < count; ++index) {
        particles.at(index).x = static_cast<float>(index);
    }
    return particles;
}

/// Returns a sine tone at the analyzer's default sample rate.
std::vector<float> tone(const std::size_t frames)
{
    std::vector<float> samples(frames);
    for (std::size_t frame = 0; frame < frames; ++frame) {
        samples[frame] = TONE_AMPLITUDE
            * static_cast<float>(std::sin(
                2.0 * std::numbers::pi * TONE_FREQUENCY * static_cast<double>(frame)
                / plugin_shared::ANALYZER_DEFAULT_SAMPLE_RATE
            ));
    }
    return samples;
}

/// Wakes the worker until a condition holds or the wait limit passes, and returns whether it held.
bool wakeUntil(SpectrogramWorker& worker, const std::function<bool()>& condition)
{
    const auto deadline = std::chrono::steady_clock::now() + WAIT_LIMIT;
    while (std::chrono::steady_clock::now() < deadline) {
        worker.wake();
        if (condition()) {
            return true;
        }
        std::this_thread::sleep_for(std::chrono::milliseconds(5));
    }
    return condition();
}

/// Waits for a completed worker pass rather than racing its SPSC read index with a second consumer.
bool finishPass(SpectrogramWorker& worker)
{
    const auto ticket = worker.requestPass();
    return wakeUntil(worker, [&worker, ticket] { return worker.completedPassCount() >= ticket; });
}

/// Queues stereo audio in blocks the ring holds, letting the worker drain each one before the next.
bool feed(
    SpectrogramWorker& worker,
    StereoSampleFifo& fifo,
    const std::span<const float> left,
    const std::span<const float> right
)
{
    for (std::size_t first = 0; first < left.size(); first += QUEUED_FRAMES) {
        const std::size_t frames = std::min(QUEUED_FRAMES, left.size() - first);
        fifo.push(left.subspan(first, frames), right.subspan(first, frames));
        if (!finishPass(worker)) {
            return false;
        }
    }
    return true;
}

/// Returns the bin that holds the most energy.
std::size_t peakBin(const PositionProfile& profile)
{
    return static_cast<std::size_t>(std::ranges::distance(profile.begin(), std::ranges::max_element(profile)));
}

/// Returns the height of the point of a profile curve that reaches furthest from the plot.
float peakHeight(const juce::Path& curve)
{
    juce::Path::Iterator element(curve);
    float furthest = 0.0F;
    float height = 0.0F;
    while (element.next()) {
        if (element.elementType == juce::Path::Iterator::lineTo && element.x1 > furthest) {
            furthest = element.x1;
            height = element.y1;
        }
    }
    return height;
}
}  // namespace

TEST(SpectrogramRendererCpu, EmptySubmissionsPreserveWaitingParticles)
{
    juce::OpenGLContext context;
    ParticleRenderer renderer(context);
    const ParticleRendererTestAccess access(renderer);
    renderer.submitParticles({}, false);
    EXPECT_EQ(renderer.pendingParticleCount(), 0U);
    access.expectPending({}, false);

    const auto particles = numberedParticles(3);
    renderer.submitParticles(particles, false);
    renderer.submitParticles({}, false);
    EXPECT_EQ(renderer.pendingParticleCount(), particles.size());
    access.expectPending(particles, false);
    EXPECT_FALSE(renderer.isUnavailable());
    EXPECT_FALSE(renderer.gpuFrameMilliseconds().has_value());
}

TEST(SpectrogramRendererCpu, ExactCapPreservesEveryWaitingParticle)
{
    juce::OpenGLContext context;
    ParticleRenderer renderer(context);
    const ParticleRendererTestAccess access(renderer);
    const auto particles = numberedParticles(MAX_PENDING_PARTICLES);
    const std::span<const Particle> batch(particles);
    renderer.submitParticles(batch.first(batch.size() - 1), false);
    renderer.submitParticles(batch.last(1), false);
    renderer.submitParticles({}, false);
    EXPECT_EQ(renderer.pendingParticleCount(), MAX_PENDING_PARTICLES);
    access.expectPending(particles, false);
}

TEST(SpectrogramRendererCpu, RepeatedOverflowReplacesOlderWaitingBatches)
{
    juce::OpenGLContext context;
    ParticleRenderer renderer(context);
    const ParticleRendererTestAccess access(renderer);
    const auto particles = numberedParticles(MAX_PENDING_PARTICLES);
    const auto newest = std::span<const Particle>(particles).last(3);
    for (int cycle = 0; cycle < 3; ++cycle) {
        SCOPED_TRACE(cycle);
        renderer.submitParticles(particles, false);
        EXPECT_EQ(renderer.pendingParticleCount(), MAX_PENDING_PARTICLES);
        access.expectPending(particles, false);
        renderer.submitParticles(newest, false);
        EXPECT_EQ(renderer.pendingParticleCount(), newest.size());
        access.expectPending(newest, false);
    }
}

TEST(SpectrogramRendererCpu, OversizedSubmissionRetainsOnlyItsNewestCappedTail)
{
    juce::OpenGLContext context;
    ParticleRenderer renderer(context);
    const ParticleRendererTestAccess access(renderer);
    const auto particles = numberedParticles(MAX_PENDING_PARTICLES + 17);
    const std::span<const Particle> batch(particles);
    renderer.submitParticles(batch.first(3), false);
    renderer.submitParticles(batch, false);
    EXPECT_EQ(renderer.pendingParticleCount(), MAX_PENDING_PARTICLES);
    access.expectPending(batch.last(MAX_PENDING_PARTICLES), false);
}

TEST(SpectrogramRendererCpu, RequiresDesktopOpenGl33WithShadersAndEveryEntryPoint)
{
    const ParticleContextCapabilities capable {
        .desktopOpenGL = true,
        .shadersAvailable = true,
        .majorVersion = 3,
        .minorVersion = 3,
        .requiredFunctionsLoaded = true,
    };
    EXPECT_TRUE(supportsParticleRendering(capable));
    EXPECT_TRUE(supportsParticleRendering({
        .desktopOpenGL = true,
        .shadersAvailable = true,
        .majorVersion = 4,
        .minorVersion = 1,
        .requiredFunctionsLoaded = true,
    }));

    // A legacy software context reports GL 1.1 without shaders and leaves the later entry points null.
    auto legacy = capable;
    legacy.shadersAvailable = false;
    legacy.majorVersion = 1;
    legacy.minorVersion = 1;
    legacy.requiredFunctionsLoaded = false;
    EXPECT_FALSE(supportsParticleRendering(legacy));

    auto noShaders = capable;
    noShaders.shadersAvailable = false;
    EXPECT_FALSE(supportsParticleRendering(noShaders));
    auto oldVersion = capable;
    oldVersion.minorVersion = 2;
    EXPECT_FALSE(supportsParticleRendering(oldVersion));
    auto missingFunctions = capable;
    missingFunctions.requiredFunctionsLoaded = false;
    EXPECT_FALSE(supportsParticleRendering(missingFunctions));
    auto embedded = capable;
    embedded.desktopOpenGL = false;
    EXPECT_FALSE(supportsParticleRendering(embedded));
}

TEST(SpectrogramRendererCpu, ClearDropsWaitingParticlesAndRemainsPending)
{
    juce::OpenGLContext context;
    ParticleRenderer renderer(context);
    const ParticleRendererTestAccess access(renderer);
    const auto particles = numberedParticles(8);
    const std::span<const Particle> batch(particles);
    renderer.submitParticles(batch, false);
    renderer.submitParticles(batch.last(2), true);
    EXPECT_EQ(renderer.pendingParticleCount(), 2U);
    access.expectPending(batch.last(2), true);

    renderer.submitParticles(batch.last(1), false);
    const std::array<Particle, 3> afterClear {particles[6], particles[7], particles[7]};
    access.expectPending(afterClear, true);
    renderer.submitParticles({}, true);
    EXPECT_EQ(renderer.pendingParticleCount(), 0U);
    access.expectPending({}, true);
    renderer.submitParticles({}, false);
    access.expectPending({}, true);
}

TEST(SpectrogramWorker, QueuedAudioBecomesParticles)
{
    StereoSampleFifo fifo;
    juce::OpenGLContext context;
    ParticleRenderer renderer(context);
    SpectrogramWorker worker(fifo, renderer);
    worker.setSettings({.positionCurve = plugin_shared::StereoPositionCurve {}, .analyze = true});
    worker.start();
    ASSERT_TRUE(finishPass(worker));

    const auto samples = tone(QUEUED_FRAMES);
    fifo.push(samples, samples);
    EXPECT_TRUE(wakeUntil(worker, [&renderer] { return renderer.pendingParticleCount() > 0; }));
    worker.stop();
}

TEST(SpectrogramWorker, AudioIsDiscardedWhileAnalysisIsOff)
{
    StereoSampleFifo fifo;
    juce::OpenGLContext context;
    ParticleRenderer renderer(context);
    SpectrogramWorker worker(fifo, renderer);
    worker.setSettings({.positionCurve = plugin_shared::StereoPositionCurve {}, .analyze = false});
    worker.start();
    ASSERT_TRUE(finishPass(worker));

    const auto samples = tone(QUEUED_FRAMES);
    fifo.push(samples, samples);
    ASSERT_TRUE(finishPass(worker));
    // Filling the entire usable capacity proves that the worker drained the previous block.
    const std::vector<float> full(static_cast<std::size_t>(ANALYZER_FIFO_FRAMES - 1), 0.0F);
    EXPECT_EQ(fifo.push(full, full), ANALYZER_FIFO_FRAMES - 1);
    ASSERT_TRUE(finishPass(worker));
    worker.stop();
    EXPECT_EQ(renderer.pendingParticleCount(), 0U);
}

TEST(SpectrogramWorker, SourceChangesDiscardQueuedAudioAndAnalyzerHistory)
{
    for (const bool changeRate : {false, true}) {
        SCOPED_TRACE(changeRate);
        StereoSampleFifo fifo;
        juce::OpenGLContext context;
        ParticleRenderer renderer(context);
        SpectrogramWorker worker(fifo, renderer);
        worker.start();
        ASSERT_TRUE(finishPass(worker));
        const auto samples = tone(QUEUED_FRAMES);
        fifo.push(samples, samples);
        ASSERT_TRUE(finishPass(worker));
        ASSERT_GT(renderer.pendingParticleCount(), 0U);

        // The queue and analyzer both contain the old source when the configuration changes.
        fifo.push(samples, samples);
        if (changeRate) {
            fifo.setSampleRate(96'000.0);
            worker.setSettings({.positionCurve = plugin_shared::StereoPositionCurve {}, .sampleRate = 96'000.0});
        } else {
            fifo.setTap(false);
        }
        ASSERT_TRUE(finishPass(worker));
        EXPECT_EQ(renderer.pendingParticleCount(), 0U);
        const std::vector<float> silence(QUEUED_FRAMES, 0.0F);
        fifo.push(silence, silence);
        ASSERT_TRUE(finishPass(worker));
        EXPECT_EQ(renderer.pendingParticleCount(), 0U);
        fifo.push(samples, samples);
        ASSERT_TRUE(finishPass(worker));
        EXPECT_GT(renderer.pendingParticleCount(), 0U);
        worker.stop();
    }
}

TEST(SpectrogramWorker, ClearRejectsAlreadyQueuedAudio)
{
    StereoSampleFifo fifo;
    juce::OpenGLContext context;
    ParticleRenderer renderer(context);
    SpectrogramWorker worker(fifo, renderer);
    worker.start();
    ASSERT_TRUE(finishPass(worker));
    const auto samples = tone(QUEUED_FRAMES);
    fifo.push(samples, samples);
    worker.requestClear();
    ASSERT_TRUE(finishPass(worker));
    EXPECT_EQ(renderer.pendingParticleCount(), 0U);
    worker.stop();
}

TEST(SpectrogramWorker, StopsWhileAProducerFloodsTheRing)
{
    // A producer far faster than real time, as in an offline render or pluginval,
    // must not keep the worker draining forever, or stopping it would hang.
    StereoSampleFifo fifo;
    juce::OpenGLContext context;
    ParticleRenderer renderer(context);
    SpectrogramWorker worker(fifo, renderer);
    worker.setSettings({.positionCurve = plugin_shared::StereoPositionCurve {}, .analyze = true});
    worker.start();

    std::atomic<bool> producing {true};
    std::thread producer([&fifo, &producing] {
        const auto samples = tone(QUEUED_FRAMES);
        while (producing) {
            fifo.push(samples, samples);
        }
    });
    for (int pass = 0; pass < 20; ++pass) {
        worker.wake();
        std::this_thread::sleep_for(std::chrono::milliseconds(5));
    }
    const auto start = std::chrono::steady_clock::now();
    worker.stop();
    EXPECT_LT(std::chrono::steady_clock::now() - start, WAIT_LIMIT);
    producing = false;
    producer.join();
}

TEST(SpectrogramWorker, PositionProfilePeaksAtTheHeightOfEachPosition)
{
    const auto sine = makeSine(1000.0, TONE_AMPLITUDE, 4 * QUEUED_FRAMES);
    const std::vector<float> silence(sine.size(), 0.0F);
    for (const auto& [left, right, position] :
         {
             SinePlacement {.left = sine, .right = silence, .position = 1.0},
             SinePlacement {.left = sine, .right = sine, .position = 0.0},
             SinePlacement {.left = silence, .right = sine, .position = -1.0},
         })
    {
        SCOPED_TRACE(position);
        StereoSampleFifo fifo;
        juce::OpenGLContext context;
        ParticleRenderer renderer(context);
        SpectrogramWorker worker(fifo, renderer);
        worker.setSettings({.positionCurve = plugin_shared::StereoPositionCurve {}, .positionProfile = true});
        worker.start();
        ASSERT_TRUE(finishPass(worker));
        ASSERT_TRUE(feed(worker, fifo, left, right));
        const PositionProfile profile = worker.positionProfile();
        worker.stop();

        const auto peak = peakBin(profile);
        ASSERT_GT(profile.at(peak), 0.0F);
        // The centre lies between the two middle bins.
        if (position > 0.0) {
            EXPECT_EQ(peak, 0U);
        } else if (position < 0.0) {
            EXPECT_EQ(peak, POSITION_PROFILE_BINS - 1);
        } else {
            EXPECT_TRUE(peak == POSITION_PROFILE_BINS / 2 - 1 || peak == POSITION_PROFILE_BINS / 2) << peak;
        }

        ImageControlProcessor processor;
        SpatialSpectrogramView view(processor.getParameters(), processor.getEditorState(), processor.getHistory());
        view.setSize(VIEW_WIDTH, VIEW_HEIGHT);
        view.setPositionProfileShown(true);
        view.setPositionProfile(profile);
        const auto plot = view.getPlotBounds();
        // The same mapping as the plot's vertical axis, with full left at the top.
        const float expected = plot.getY() + static_cast<float>((1.0 - position) * 0.5) * plot.getHeight();
        EXPECT_NEAR(peakHeight(view.positionProfilePath()), expected, plot.getHeight() / 127.0F);
    }
}

TEST(SpectrogramWorker, PositionProfileReadsEqualSinesAlikeAcrossTiers)
{
    // 50 Hz and 5 kHz are analyzed by the slowest and the fastest tier.
    // A level difference of the pan midpoint draws each half way to its edge.
    constexpr std::size_t frames {std::size_t {4} * 48'000};
    const auto low = makeSine(50.0, TONE_AMPLITUDE, frames);
    const auto high = makeSine(5000.0, TONE_AMPLITUDE, frames);
    const auto quietLow = withLevelDifference(low, plugin_shared::DEFAULT_PAN_MIDPOINT_DB);
    const auto quietHigh = withLevelDifference(high, plugin_shared::DEFAULT_PAN_MIDPOINT_DB);
    std::vector<float> left(frames);
    std::vector<float> right(frames);
    for (std::size_t frame = 0; frame < frames; ++frame) {
        left[frame] = low[frame] + quietHigh[frame];
        right[frame] = quietLow[frame] + high[frame];
    }
    for (const double persistence : {MIN_PERSISTENCE_SECONDS, DEFAULT_PERSISTENCE_SECONDS}) {
        SCOPED_TRACE(persistence);
        StereoSampleFifo fifo;
        juce::OpenGLContext context;
        ParticleRenderer renderer(context);
        SpectrogramWorker worker(fifo, renderer);
        worker.setSettings({
            .positionCurve = plugin_shared::StereoPositionCurve {},
            .persistenceSeconds = persistence,
            .positionProfile = true,
        });
        worker.start();
        ASSERT_TRUE(finishPass(worker));
        ASSERT_TRUE(feed(worker, fifo, left, right));
        const PositionProfile profile = worker.positionProfile();
        worker.stop();

        const std::span bins {profile};
        const float leftPeak = std::ranges::max(bins.first<POSITION_PROFILE_BINS / 2>());
        const float rightPeak = std::ranges::max(bins.last<POSITION_PROFILE_BINS / 2>());
        ASSERT_GT(leftPeak, 0.0F);
        ASSERT_GT(rightPeak, 0.0F);
        EXPECT_NEAR(10.0F * std::log10(leftPeak / rightPeak), 0.0F, 1.0F);
    }
}

TEST(SpectrogramWorker, PositionProfileClearsWhenItsSourceOrSettingChanges)
{
    for (const auto change :
         {
             ProfileChange::clear,
             ProfileChange::rate,
             ProfileChange::tap,
             ProfileChange::stopAnalysis,
             ProfileChange::profileOff,
         })
    {
        SCOPED_TRACE(static_cast<int>(change));
        StereoSampleFifo fifo;
        juce::OpenGLContext context;
        ParticleRenderer renderer(context);
        SpectrogramWorker worker(fifo, renderer);
        SpectrogramAnalysisSettings settings {
            .positionCurve = plugin_shared::StereoPositionCurve {},
            .positionProfile = true,
        };
        worker.setSettings(settings);
        worker.start();
        ASSERT_TRUE(finishPass(worker));
        const auto samples = tone(QUEUED_FRAMES);
        ASSERT_TRUE(feed(worker, fifo, samples, samples));
        ASSERT_GT(std::ranges::max(worker.positionProfile()), 0.0F);

        switch (change) {
            case ProfileChange::clear:
                worker.requestClear();
                break;
            case ProfileChange::rate:
                fifo.setSampleRate(96'000.0);
                break;
            case ProfileChange::tap:
                fifo.setTap(false);
                break;
            case ProfileChange::stopAnalysis:
                settings.analyze = false;
                worker.setSettings(settings);
                break;
            case ProfileChange::profileOff:
                settings.positionProfile = false;
                worker.setSettings(settings);
                break;
        }
        ASSERT_TRUE(finishPass(worker));
        EXPECT_FLOAT_EQ(std::ranges::max(worker.positionProfile()), 0.0F);
        worker.stop();
    }
}

TEST(SpectrogramWorker, PositionProfileIsNotAveragedWhileOff)
{
    StereoSampleFifo fifo;
    juce::OpenGLContext context;
    ParticleRenderer renderer(context);
    SpectrogramWorker worker(fifo, renderer);
    worker.start();
    ASSERT_TRUE(finishPass(worker));
    const auto samples = tone(QUEUED_FRAMES);
    ASSERT_TRUE(feed(worker, fifo, samples, samples));
    EXPECT_GT(renderer.pendingParticleCount(), 0U);
    EXPECT_FLOAT_EQ(std::ranges::max(worker.positionProfile()), 0.0F);
    worker.stop();
}

/// A host that stops processing sends no more audio, so the profile fades in real time until it draws nothing.
TEST(SpectrogramWorker, PositionProfileFadesAfterAudioStopsArriving)
{
    StereoSampleFifo fifo;
    juce::OpenGLContext context;
    ParticleRenderer renderer(context);
    SpectrogramWorker worker(fifo, renderer);
    worker.setSettings({
        .positionCurve = plugin_shared::StereoPositionCurve {},
        .persistenceSeconds = MIN_PERSISTENCE_SECONDS,
        .positionProfile = true,
    });
    worker.start();
    ASSERT_TRUE(finishPass(worker));
    const auto quiet = makeSine(TONE_FREQUENCY, 0.001F, QUEUED_FRAMES);
    ASSERT_TRUE(feed(worker, fifo, quiet, quiet));
    ASSERT_GE(std::ranges::max(worker.positionProfile()), MIN_DISPLAY_LEVEL);
    EXPECT_TRUE(wakeUntil(worker, [&worker] {
        return std::ranges::max(worker.positionProfile()) < MIN_DISPLAY_LEVEL;
    }));
    worker.stop();
}
}  // namespace esgrove::image_control::test
