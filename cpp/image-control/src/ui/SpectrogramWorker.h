/// Declares SpectrogramWorker, the background thread that analyzes the queued audio
/// and builds the spectrogram's particles, so the message thread only handles the overlays and the controls.

#pragma once

#include "Parameters.h"
#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/analysis/StereoPositionCurve.h"
#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "ui/PositionProfile.h"
#include "ui/SpectrogramParticles.h"

#include <juce_core/juce_core.h>

#include <atomic>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <mutex>
#include <vector>

namespace esgrove::plugin_shared
{
class ParticleQueue;
}

namespace esgrove::image_control
{
namespace test
{
struct ImageControlEditorTestAccess;
}

/// The analysis settings the editor hands to the worker on every display refresh.
struct SpectrogramAnalysisSettings {
    /// Maps the level difference between the channels to the stereo position.
    plugin_shared::StereoPositionCurve positionCurve;
    /// Editor-observed sample rate in Hz, used to invalidate queued audio on settings changes.
    /// The FIFO's source-rate metadata determines how the worker prepares its analyzer.
    double sampleRate {plugin_shared::ANALYZER_DEFAULT_SAMPLE_RATE};
    /// Time constant of the particle fade, in seconds, which scales the particle weight.
    double persistenceSeconds {DEFAULT_PERSISTENCE_SECONDS};
    /// Contrast of the level curve, from 0 for linear in dB to 1 for the steepest S-curve.
    double contrast {DEFAULT_CONTRAST_PERCENT / MAX_CONTRAST_PERCENT};
    /// How frequency maps onto the horizontal axis.
    FrequencyScale scale {FrequencyScale::logarithmic};
    /// How the particles are coloured.
    SpectrogramColours colours {SpectrogramColours::frequency};
    /// Whether to analyze the queued audio. Otherwise it is discarded, such as while rendering is bypassed.
    bool analyze {true};
    /// Whether to average the analyzed points into the position profile.
    bool positionProfile {false};
};

/// Drains the processor's analyzer ring, runs the spatial analysis, and builds the particles on its own thread,
/// then hands them to the renderer.
///
/// The editor wakes it once per display refresh, keeping analysis off the message thread.
/// It also wakes on its own now and then, so the ring keeps draining if the display refreshes stall.
/// The analyzer and the particle builder belong to the worker thread alone.
/// The editor talks to it only through setSettings, requestClear, and wake, which are thread safe,
/// and takes the position profile with positionProfile on the message thread.
class SpectrogramWorker final : private juce::Thread
{
public:
    SpectrogramWorker(plugin_shared::StereoSampleFifo& fifo, plugin_shared::ParticleQueue& queue);

    ~SpectrogramWorker() override;

    SpectrogramWorker(const SpectrogramWorker&) = delete;
    SpectrogramWorker(SpectrogramWorker&&) = delete;
    SpectrogramWorker& operator=(const SpectrogramWorker&) = delete;
    SpectrogramWorker& operator=(SpectrogramWorker&&) = delete;

    [[nodiscard]] const PositionProfile& positionProfile() noexcept;
    [[nodiscard]] std::uint64_t completedPassCount() const noexcept;
    [[nodiscard]] std::uint64_t requestPass() noexcept;

    void requestClear() noexcept;
    void setSettings(const SpectrogramAnalysisSettings& newSettings);
    void start();
    void stop();
    void wake();

private:
    friend struct test::ImageControlEditorTestAccess;

    [[nodiscard]] std::size_t drainQueuedAudio(bool analyze, plugin_shared::AnalyzerEpoch epoch);
    void analyzeCurrentEpoch(std::size_t frames, plugin_shared::AnalyzerEpoch epoch);
    void clearPositionProfile();
    void processQueuedAudio();
    void publishPositionProfile(std::size_t drained);

    void run() override;

    /// The processor's analyzer ring, which outlives the worker. The worker is its only consumer.
    plugin_shared::StereoSampleFifo& analyzerFifo;
    /// Receives the particles. Owned by the editor's renderer, and the editor stops the worker before it goes away.
    plugin_shared::ParticleQueue& particleQueue;

    /// Analyzes the queued audio. Used only on the worker thread.
    plugin_shared::SpatialAnalyzer analyzer {plugin_shared::MULTI_RESOLUTION_TIER_LAYOUTS};
    /// Turns the analyzed frames into particles. Used only on the worker thread.
    SpectrogramParticleBuilder particleBuilder;
    /// Averages the analyzed points by stereo position. Used only on the worker thread.
    PositionProfileAccumulator profileAccumulator;
    /// Hands the averages to the message thread.
    PositionProfileExchange profileExchange;
    /// Scratch buffer the left channel of the ring is drained into.
    std::vector<float> leftScratch;
    /// Scratch buffer the right channel of the ring is drained into.
    std::vector<float> rightScratch;
    /// Source generations copied under the same SPSC read scope as the samples.
    std::vector<plugin_shared::AnalyzerEpoch> epochScratch;

    /// Guards settings.
    std::mutex settingsMutex;
    /// The latest settings from the editor.
    SpectrogramAnalysisSettings settings;
    /// Number of clears the editor asked for.
    std::atomic<std::uint32_t> requestedClears {0};

    /// Number of clears the worker carried out. Used only on the worker thread.
    std::uint32_t appliedClears {0};
    /// Latest requested synchronization ticket, captured before a worker pass.
    std::atomic<std::uint64_t> requestedPasses {0};
    /// Last completed ticket, published only after particles and clears reach the renderer.
    std::atomic<std::uint64_t> completedPasses {0};
    /// Source generation the analyzer history belongs to, used on the worker thread only.
    plugin_shared::AnalyzerEpoch appliedEpoch {0};
    /// Sample rate the analyzer was last prepared for, or 0 before the first preparation.
    double preparedSampleRate {0.0};
    /// Time up to which the position profile has audio or has faded for the lack of it. Used on the worker thread only.
    std::chrono::steady_clock::time_point profileTime;
    /// Whether the position profile is averaged, used on the worker thread only.
    bool profiling {false};
    /// Whether the last published position profile may hold energy, used on the worker thread only.
    bool profilePublished {false};
};
}  // namespace esgrove::image_control
