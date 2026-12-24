/// Tests SpectrogramWorker on its own thread with a real analyzer ring and particle queue, without a renderer:
/// queued audio becomes particles for the renderer, the audio is discarded unanalyzed while analysis is off,
/// and a producer much faster than real time cannot keep the worker from finishing its passes.
/// Its position profile puts energy at the right height,
/// reads equal sines alike across tiers, and leaves nothing stale.

#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/analysis/StereoPositionCurve.h"
#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#include "tests/TestSignals.h"
#include "tests/ViewInteractionTestSupport.h"
#include "ui/PositionProfile.h"
#include "ui/SpatialSpectrogramView.h"
#include "ui/SpectrogramParticles.h"
#include "ui/SpectrogramWorker.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <iterator>
#include <numbers>
#include <span>
#include <thread>
#include <vector>

namespace esgrove::image_control::test
{
using plugin_shared::ANALYZER_FIFO_FRAMES;
using plugin_shared::ParticleQueue;
using plugin_shared::StereoSampleFifo;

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
        // The curve starts with a line to its first point and continues with cubic segments.
        const bool cubic = element.elementType == juce::Path::Iterator::cubicTo;
        if (!cubic && element.elementType != juce::Path::Iterator::lineTo) {
            continue;
        }
        const juce::Point<float> end {cubic ? element.x3 : element.x1, cubic ? element.y3 : element.y1};
        if (end.x > furthest) {
            furthest = end.x;
            height = end.y;
        }
    }
    return height;
}
}  // namespace

TEST(SpectrogramWorker, QueuedAudioBecomesParticles)
{
    StereoSampleFifo fifo;
    ParticleQueue queue;
    SpectrogramWorker worker(fifo, queue);
    worker.setSettings({.positionCurve = plugin_shared::StereoPositionCurve {}, .analyze = true});
    worker.start();
    ASSERT_TRUE(finishPass(worker));

    const auto samples = tone(QUEUED_FRAMES);
    fifo.push(samples, samples);
    EXPECT_TRUE(wakeUntil(worker, [&queue] { return queue.pendingParticleCount() > 0; }));
    worker.stop();
}

TEST(SpectrogramWorker, AudioIsDiscardedWhileAnalysisIsOff)
{
    StereoSampleFifo fifo;
    ParticleQueue queue;
    SpectrogramWorker worker(fifo, queue);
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
    EXPECT_EQ(queue.pendingParticleCount(), 0U);
}

TEST(SpectrogramWorker, SourceChangesDiscardQueuedAudioAndAnalyzerHistory)
{
    for (const bool changeRate : {false, true}) {
        SCOPED_TRACE(changeRate);
        StereoSampleFifo fifo;
        ParticleQueue queue;
        SpectrogramWorker worker(fifo, queue);
        worker.start();
        ASSERT_TRUE(finishPass(worker));
        const auto samples = tone(QUEUED_FRAMES);
        fifo.push(samples, samples);
        ASSERT_TRUE(finishPass(worker));
        ASSERT_GT(queue.pendingParticleCount(), 0U);

        // The queue and analyzer both contain the old source when the configuration changes.
        fifo.push(samples, samples);
        if (changeRate) {
            fifo.setSampleRate(96'000.0);
            worker.setSettings({.positionCurve = plugin_shared::StereoPositionCurve {}, .sampleRate = 96'000.0});
        } else {
            fifo.setTap(false);
        }
        ASSERT_TRUE(finishPass(worker));
        EXPECT_EQ(queue.pendingParticleCount(), 0U);
        const std::vector<float> silence(QUEUED_FRAMES, 0.0F);
        fifo.push(silence, silence);
        ASSERT_TRUE(finishPass(worker));
        EXPECT_EQ(queue.pendingParticleCount(), 0U);
        fifo.push(samples, samples);
        ASSERT_TRUE(finishPass(worker));
        EXPECT_GT(queue.pendingParticleCount(), 0U);
        worker.stop();
    }
}

TEST(SpectrogramWorker, ClearRejectsAlreadyQueuedAudio)
{
    StereoSampleFifo fifo;
    ParticleQueue queue;
    SpectrogramWorker worker(fifo, queue);
    worker.start();
    ASSERT_TRUE(finishPass(worker));
    const auto samples = tone(QUEUED_FRAMES);
    fifo.push(samples, samples);
    worker.requestClear();
    ASSERT_TRUE(finishPass(worker));
    EXPECT_EQ(queue.pendingParticleCount(), 0U);
    worker.stop();
}

TEST(SpectrogramWorker, StopsWhileAProducerFloodsTheRing)
{
    // A producer far faster than real time, as in an offline render or pluginval,
    // must not keep the worker draining forever, or stopping it would hang.
    StereoSampleFifo fifo;
    ParticleQueue queue;
    SpectrogramWorker worker(fifo, queue);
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
        ParticleQueue queue;
        SpectrogramWorker worker(fifo, queue);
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
        ParticleQueue queue;
        SpectrogramWorker worker(fifo, queue);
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
        ParticleQueue queue;
        SpectrogramWorker worker(fifo, queue);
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
    ParticleQueue queue;
    SpectrogramWorker worker(fifo, queue);
    worker.start();
    ASSERT_TRUE(finishPass(worker));
    const auto samples = tone(QUEUED_FRAMES);
    ASSERT_TRUE(feed(worker, fifo, samples, samples));
    EXPECT_GT(queue.pendingParticleCount(), 0U);
    EXPECT_FLOAT_EQ(std::ranges::max(worker.positionProfile()), 0.0F);
    worker.stop();
}

/// A host that stops processing sends no more audio, so the profile fades in real time until it draws nothing.
TEST(SpectrogramWorker, PositionProfileFadesAfterAudioStopsArriving)
{
    StereoSampleFifo fifo;
    ParticleQueue queue;
    SpectrogramWorker worker(fifo, queue);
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
