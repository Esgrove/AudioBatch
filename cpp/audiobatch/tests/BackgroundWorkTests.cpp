/// Tests for the functions that describe the background work of the main view,
/// such as the reasons new work cannot start and the progress shown in the status bar and window title.

#include "analysis/AnalysisCache.h"
#include "analysis/AnalysisCoordinator.h"
#include "analysis/AudioAnalysis.h"
#include "analysis/AudioAnalysisTypes.h"
#include "gui/AudioBatchComponentState.h"
#include "gui/BackgroundWorkController.h"
#include "gui/FileActivity.h"
#include "gui/FileActivityTracker.h"
#include "MessagePump.h"
#include "normalization/AudioNormalization.h"
#include "plugins/PluginProcessing.h"
#include "plugins/PluginProcessingCoordinator.h"
#include "plugins/PluginRunChains.h"
#include "ProcessingTestPlugins.h"
#include "TestHelpers.h"
#include "TestPlugin.h"
#include "TestSuites.h"
#include "utils/StringFormat.h"
#include <condition_variable>

#include <algorithm>
#include <chrono>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <utility>
#include <variant>
#include <vector>

namespace audiobatch::tests
{
namespace
{
/// Records operation delivery without constructing a main window.
class WorkListener final : public BackgroundWorkListener
{
public:
    /// Reports the end of the analysis run to the test.
    void analysisCompleted(const AnalyzingWork& /*run*/, int /*totalFiles*/) override
    {
        if (onAnalysisCompleted) {
            onAnalysisCompleted();
        }
    }

    /// Passes the plan of an analysis run to the test.
    void analysisPlanReceived(const AnalysisPlan& plan, const AnalyzingWork& /*run*/) override
    {
        if (onAnalysisPlan) {
            onAnalysisPlan(plan);
        }
    }

    /// Keeps the delivered analysis results in delivery order.
    void analysisResultsReceived(std::vector<AudioAnalysisRecord> records) override
    {
        analysisResults.insert(analysisResults.end(), records.begin(), records.end());
    }

    /// Counts a completed normalization pass.
    void normalizeCompleted(const NormalizingWork& /*pass*/, int /*totalFiles*/) override
    {
        ++completions;
    }

    /// Counts the delivered normalization results.
    void normalizeResultsReceived(std::vector<AudioNormalizationResult> results) override
    {
        receivedResults += static_cast<int>(results.size());
    }

    /// Keeps the completed processing pass and counts its completion.
    void processingCompleted(const ProcessingWork& pass, int /*totalFiles*/) override
    {
        completedProcessing = pass;
        ++completions;
    }

    /// Keeps the delivered processing results in delivery order.
    void processingResultsReceived(std::vector<PluginProcessingResult> results) override
    {
        processingResults.insert(processingResults.end(), results.begin(), results.end());
    }

    /// Keeps the error of a processing pass that failed to start.
    void processingStartFailed(const juce::String& errorMessage) override
    {
        startErrors.add(errorMessage);
    }

    /// Errors of processing passes that failed to start.
    juce::StringArray startErrors;

    /// Analysis results in delivery order.
    std::vector<AudioAnalysisRecord> analysisResults;
    /// Called when an analysis run has completed, when it is set.
    std::function<void()> onAnalysisCompleted;
    /// Called with the plan of each analysis run, when it is set.
    std::function<void(const AnalysisPlan&)> onAnalysisPlan;
    /// Latest completed processing pass.
    std::optional<ProcessingWork> completedProcessing;
    /// Processing results in delivery order.
    std::vector<PluginProcessingResult> processingResults;

    /// Number of completed normalization and processing passes.
    int completions {0};
    /// Number of delivered normalization results.
    int receivedResults {0};
};

/// Builds an analysis run that has received its plan, with the given progress.
AnalyzingWork makeAnalyzingWork(const int completed, const int expected)
{
    AnalyzingWork run;
    run.planReceived = true;
    run.completed = completed;
    run.expected = expected;
    return run;
}

/// Waits without dispatching messages until every file has a cached result, which its worker stores before publishing.
bool waitUntilCached(AnalysisCache& cache, const juce::Array<juce::File>& files)
{
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(30);
    const auto isCached = [&cache](const juce::File& file) { return cache.getAnalysis(file).has_value(); };
    while (!std::ranges::all_of(files, isCached) && std::chrono::steady_clock::now() < deadline) {
        juce::Thread::sleep(5);
    }
    return std::ranges::all_of(files, isCached);
}

/// Dispatches queued messages until the condition holds, and returns false when it does not within 30 seconds.
bool dispatchUntil(const std::function<bool()>& complete)
{
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(30);
    while (!complete() && std::chrono::steady_clock::now() < deadline) {
        dispatchMessagesFor(std::chrono::milliseconds(5));
    }
    return complete();
}
}  // namespace

/// Checks the blocked reasons and the progress derived from each kind of background work.
class BackgroundWorkTests final : public juce::UnitTest
{
public:
    BackgroundWorkTests() : juce::UnitTest("Background work", "AudioBatch") {}

    void runTest() override;

private:
    void testClearDuringCommit();
    void testProcessingAfterCommit(bool clear);
    void testReplacedAnalysis();
    void testShortFileAnalysis();
    void testStaleProcessingStartError();
};

/// Runs the background work checks.
void BackgroundWorkTests::runTest()
{
    beginTest("Clear retains writer exclusion until terminal delivery without adopting old rows");
    testClearDuringCommit();
    testStaleProcessingStartError();
    testProcessingAfterCommit(false);
    testProcessingAfterCommit(true);
    testShortFileAnalysis();
    testReplacedAnalysis();

    beginTest("Analysis blocks normalization and processing but not changes to the list");
    {
        const BackgroundWork analyzing {makeAnalyzingWork(0, 4)};
        expect(getFileOperationBlockedReason(analyzing).isEmpty());
        expect(getNormalizationBlockedReason(analyzing).isNotEmpty());
        expect(getProcessingBlockedReason(analyzing).isNotEmpty());

        const BackgroundWork idle {IdleWork {}};
        expect(getFileOperationBlockedReason(idle).isEmpty());
        expect(getNormalizationBlockedReason(idle).isEmpty());
        expect(getProcessingBlockedReason(idle).isEmpty());
    }

    beginTest("Normalization and processing block every other change");
    {
        for (const BackgroundWork& work : {BackgroundWork {NormalizingWork {}}, BackgroundWork {ProcessingWork {}}}) {
            expect(getFileOperationBlockedReason(work).isNotEmpty());
            expect(getNormalizationBlockedReason(work).isNotEmpty());
            expect(getProcessingBlockedReason(work).isNotEmpty());
        }
    }

    beginTest("Progress text counts files once the count is known");
    {
        expectEquals(getProgressText(BackgroundWork {IdleWork {}}), juce::String());
        expectEquals(getProgressText(BackgroundWork {AnalyzingWork {}}), juce::String("Scanning for audio files..."));
        expectEquals(getProgressText(BackgroundWork {makeAnalyzingWork(3, 8)}), juce::String("Analyzing 3/8"));

        NormalizingWork normalizing;
        expectEquals(getProgressText(BackgroundWork {normalizing}), juce::String());
        normalizing.completed = 1;
        normalizing.expected = 2;
        expectEquals(getProgressText(BackgroundWork {normalizing}), juce::String("Normalizing 1/2"));
    }

    beginTest("Progress fraction adds the files in progress and stays within the run");
    {
        const auto idle = getBackgroundProgress(BackgroundWork {IdleWork {}}, 0.0f);
        expect(idle.activityName.isEmpty());
        expect(!idle.fraction.has_value());

        const auto scanning = getBackgroundProgress(BackgroundWork {AnalyzingWork {}}, 0.0f);
        expectEquals(scanning.activityName, juce::String("Scanning"));
        expect(!scanning.fraction.has_value());

        const auto analyzing = getBackgroundProgress(BackgroundWork {makeAnalyzingWork(1, 4)}, 0.5f);
        expectEquals(analyzing.activityName, juce::String("Analyzing"));
        expectWithinAbsoluteError(analyzing.fraction.value_or(-1.0f), 0.375f, 1.0e-6f);

        const auto overshoot = getBackgroundProgress(BackgroundWork {makeAnalyzingWork(4, 4)}, 2.0f);
        expectWithinAbsoluteError(overshoot.fraction.value_or(-1.0f), 1.0f, 1.0e-6f);
    }
}

/// Holds a writer after publication, clears the list, and manually delivers its terminal event.
/// The test runner does not dispatch JUCE messages, so queued completion is applied explicitly.
void BackgroundWorkTests::testClearDuringCommit()
{
    const TemporaryDirectory directory;
    AnalysisCache cache(directory.getChildFile("analysis.db"));
    juce::Component component;
    FileActivityTracker activity(component, [] {});
    WorkListener listener;
    BackgroundWorkController controller(cache, activity, listener);
    const auto source = directory.copyFixture("sine_stereo_44100_16.wav", "held.wav");
    const auto record = analyzeFile(source);
    std::mutex mutex;
    std::condition_variable condition;
    bool entered = false;
    bool released = false;
    bool completed = false;
    controller.normalizeCoordinator.setCompletionCallback([&](int, int) {
        const std::scoped_lock lock(mutex);
        completed = true;
        condition.notify_all();
    });
    auto options = testNormalizationOptions();
    options.disposeFile = [&](const juce::File& file) {
        {
            std::unique_lock lock(mutex);
            entered = true;
            condition.notify_all();
            condition.wait_for(lock, std::chrono::seconds(5), [&] { return released; });
        }
        return file.deleteFile();
    };
    expectEquals(controller.startNormalization({record}, options), 1);
    const auto runId = std::get<NormalizingWork>(controller.work).runId;
    {
        std::unique_lock lock(mutex);
        expect(condition.wait_for(lock, std::chrono::seconds(5), [&] { return entered; }));
    }
    controller.stopAllWork();
    controller.stopAllWork();
    expect(!controller.isIdle());
    expect(controller.isFileOperationInProgress());
    expect(isBackgroundWorkCancelling(controller.work));
    expect(getFileOperationBlockedReason(controller.work).isNotEmpty());
    expectEquals(controller.startNormalization({record}, options), 0);
    const PluginProcessingOptions processingOptions;
    expectEquals(
        controller.startProcessing(
            std::vector<AudioAnalysisRecord> {}, processingOptions, std::vector<PluginChainInstances> {}, 0.0
        ),
        0
    );
    controller.startAnalysis({source}, false, false, true);
    expect(controller.isFileOperationInProgress());
    {
        const std::scoped_lock lock(mutex);
        released = true;
    }
    condition.notify_all();
    // Observe actual publication before invalidating the coordinator run during cleanup.
    {
        std::unique_lock lock(mutex);
        expect(condition.wait_for(lock, std::chrono::seconds(5), [&] { return completed; }));
    }
    controller.normalizeCoordinator.cancelAndWait();
    controller.normalizeEventBatcher.deliverPending();
    expectEquals(listener.receivedResults, 0);
    expect(!controller.isIdle());
    controller.handleNormalizeComplete(1, runId);
    expect(controller.isIdle());
    expectEquals(listener.completions, 1);
    expectEquals(listener.receivedResults, 0);
    expect(!activity.isAnyActive());
}

/// Replaces a finished run whose results are still queued by a run over another file.
/// The delivery that the replaced run scheduled also carries the results of the new run,
/// and the plan of the new run must still arrive before them.
void BackgroundWorkTests::testReplacedAnalysis()
{
    beginTest("The plan of a run arrives before its results when it replaces a run with queued results");
    const TemporaryDirectory directory;
    AnalysisCache cache(directory.getChildFile("analysis.db"));
    juce::Component component;
    FileActivityTracker activity(component, [] {});
    WorkListener listener;
    int completions {0};
    bool planArrivedFirst {false};
    bool activeAtCompletion {false};
    listener.onAnalysisPlan = [&](const AnalysisPlan& plan) {
        planArrivedFirst = listener.analysisResults.empty();
        activity.markActive(plan.staleFiles, FileActivity::waiting);
    };
    listener.onAnalysisCompleted = [&] {
        ++completions;
        activeAtCompletion = activity.isAnyActive();
    };
    const auto first = directory.copyFixture("sine_mono_44100_16.wav", "first.wav");
    const auto second = directory.copyFixture("sine_mono_44100_16.wav", "second.wav");
    BackgroundWorkController controller(cache, activity, listener);
    controller.startAnalysis({first}, false, false, false);
    expect(waitUntilCached(cache, {first}));
    // The worker publishes right after storing, so its result is queued before the replacement cancels the run.
    juce::Thread::sleep(50);
    controller.startAnalysis({second}, false, false, false);
    expect(waitUntilCached(cache, {second}));
    expect(dispatchUntil([&] { return completions > 0; }));

    expectEquals(completions, 1);
    expect(planArrivedFirst, "results arrived before the plan of their run");
    expect(!activeAtCompletion, "a file was still active after its result arrived");
    // The new run takes over the input of the replaced one.
    expectEquals(static_cast<int>(listener.analysisResults.size()), 2);
}

/// Analyzes many short files while the message thread is busy, so the results of a file and its start are both queued.
/// A start that arrives after its result would leave the file active,
/// and the view shows every file still active at the end of a run as failed.
void BackgroundWorkTests::testShortFileAnalysis()
{
    beginTest("Every short file ends an analysis run ready and idle");
    constexpr int fileCount {300};
    constexpr double sampleRate {44'100.0};
    const TemporaryDirectory directory;
    const auto folder = directory.getChildFile("short");
    expect(folder.createDirectory());
    juce::Array<juce::File> files;
    for (int index = 0; index < fileCount; ++index) {
        const auto seconds = 0.05 + (0.2 * index / (fileCount - 1));
        juce::AudioBuffer<float> samples(1, juce::roundToInt(seconds * sampleRate));
        for (int sample = 0; sample < samples.getNumSamples(); ++sample) {
            samples.setSample(0, sample, sample % 2 == 0 ? 0.25f : -0.25f);
        }
        files.add(folder.getChildFile(utils::format("short {:03}.wav", index)));
        expect(writeFloatWav(files.getLast(), samples));
    }

    AnalysisCache cache(directory.getChildFile("analysis.db"));
    juce::Component component;
    FileActivityTracker activity(component, [] {});
    WorkListener listener;
    int completions {0};
    int activeAtCompletion {0};
    listener.onAnalysisPlan
        = [&](const AnalysisPlan& plan) { activity.markActive(plan.staleFiles, FileActivity::waiting); };
    listener.onAnalysisCompleted = [&] {
        ++completions;
        activeAtCompletion = static_cast<int>(std::ranges::count_if(files, [&activity](const juce::File& file) {
            return activity.getActivity(file.getFullPathName()).has_value();
        }));
    };
    BackgroundWorkController controller(cache, activity, listener);
    controller.startAnalysis({folder}, false, false, true);

    // The workers finish every file before the message thread handles the first event.
    expect(waitUntilCached(cache, files));
    expect(dispatchUntil([&] { return completions > 0; }));

    expectEquals(completions, 1);
    expectEquals(activeAtCompletion, 0, "files were still active after their result arrived");
    expectEquals(static_cast<int>(listener.analysisResults.size()), fileCount);
    expect(std::ranges::all_of(listener.analysisResults, [](const auto& record) { return record.isReady(); }));
    expect(controller.isIdle());
}

/// Delivers a failed attempt after a newer run starts, without dispatching unrelated JUCE messages.
void BackgroundWorkTests::testStaleProcessingStartError()
{
    beginTest("A queued processing start error cannot end or notify a newer run");
    const TemporaryDirectory directory;
    AnalysisCache cache(directory.getChildFile("analysis.db"));
    juce::Component component;
    FileActivityTracker activity(component, [] {});
    WorkListener listener;
    BackgroundWorkController controller(cache, activity, listener);
    juce::String queuedError;
    int queuedRunId {-1};
    controller.pluginCoordinator.setStartErrorCallback([&](const juce::String& message, const int runId) {
        queuedError = message;
        queuedRunId = runId;
    });
    const PluginProcessingOptions invalidOptions;
    expectEquals(controller.startProcessing({}, invalidOptions, {}, 0.0), 0);
    expect(queuedError.isNotEmpty());
    expectEquals(queuedRunId, controller.pluginCoordinator.getCurrentRunId());
    controller.handleProcessingStartError(queuedError, queuedRunId);
    expectEquals(listener.startErrors.size(), 1);
    listener.startErrors.clear();
    expectEquals(controller.startProcessing({}, invalidOptions, {}, 0.0), 0);
    const auto failedRunId = queuedRunId;

    TestPlugin plugin(TestPluginSettings {});
    const auto options = makeTestPluginOptions(chainOf(plugin));
    PluginChainInstances chain;
    chain.push_back(std::make_unique<TestPlugin>(TestPluginSettings {}));
    std::vector<PluginChainInstances> chains;
    chains.push_back(std::move(chain));
    AudioAnalysisRecord missing;
    missing.file = directory.getChildFile("missing.wav");
    missing.fullPath = missing.file.getFullPathName();
    expectEquals(controller.startProcessing({missing}, options, std::move(chains), 0.0), 1);
    const auto currentRunId = controller.pluginCoordinator.getCurrentRunId();
    expect(currentRunId != failedRunId);
    controller.handleProcessingStartError(queuedError, queuedRunId);
    expect(controller.isProcessingInProgress(), "the old start error ended the newer run");
    expect(listener.startErrors.isEmpty(), "the old start error reached the listener");
    controller.pluginCoordinator.cancelAndWait();
    controller.handleProcessingComplete(1, currentRunId);
}

/// Stops processing after the WAV output is published, then delivers its result and terminal separately.
/// Real rendering runs on the message thread so preparation needs no message loop or audio device.
void BackgroundWorkTests::testProcessingAfterCommit(const bool clear)
{
    beginTest(
        clear ? "Clear excludes writers until processing terminal delivery and drops committed rows"
              : "Cancel after processing commit retains its result until terminal delivery"
    );
    const TemporaryDirectory directory;
    AnalysisCache cache(directory.getChildFile("analysis.db"));
    juce::Component component;
    FileActivityTracker activity(component, [] {});
    WorkListener listener;
    BackgroundWorkController controller(cache, activity, listener);
    const auto source = directory.copyFixture("sine_stereo_44100_16.wav", "committed.wav");
    const auto record = analyzeFile(source);
    const auto runId = controller.pluginCoordinator.getCurrentRunId();
    auto& pass = controller.work.emplace<ProcessingWork>();
    pass.runId = runId;
    pass.expected = 1;
    activity.setActive(record.fullPath, FileActivity::processing);
    TestPlugin plugin({.gain = 0.5f});
    auto options = makeTestPluginOptions(chainOf(plugin));
    bool disposed = false;
    options.disposeFile = [&](const juce::File& file) {
        disposed = true;
        expect(getProcessingOutputFile(source).existsAsFile());
        if (clear) {
            controller.stopAllWork();
            controller.stopAllWork();
            expect(!activity.isAnyActive());
        } else {
            expect(controller.cancelCurrentWork());
        }
        expect(controller.isProcessingInProgress());
        expect(isBackgroundWorkCancelling(controller.work));
        expectEquals(controller.pluginCoordinator.getCurrentRunId(), runId);
        return file.deleteFile();
    };
    const auto result = processFileWithPlugins(record, options, chainOf(plugin), [&] {
        return isBackgroundWorkCancelling(controller.work);
    });
    expect(disposed);
    expect(std::holds_alternative<OperationSucceeded>(result.outcome), outcomeError(result.outcome));
    expect(!source.exists());
    expect(getProcessingOutputFile(source).existsAsFile());
    controller.processingEventBatcher.post({.event = result, .runId = runId});
    controller.processingEventBatcher.deliverPending();
    expectEquals(static_cast<int>(listener.processingResults.size()), clear ? 0 : 1);
    expect(!controller.isIdle());
    expect(getFileOperationBlockedReason(controller.work).isNotEmpty());
    expectEquals(controller.startNormalization({record}, testNormalizationOptions()), 0);
    expectEquals(controller.startProcessing({}, options, {}, 0.0), 0);
    controller.startAnalysis({source}, false, false, true);
    expect(controller.isProcessingInProgress());
    controller.handleProcessingComplete(1, runId + 1);
    expect(controller.isProcessingInProgress());
    controller.handleProcessingComplete(1, runId);
    controller.handleProcessingComplete(1, runId);
    expect(controller.isIdle());
    expectEquals(listener.completions, 1);
    expect(listener.completedProcessing.has_value());
    if (listener.completedProcessing) {
        expect(listener.completedProcessing->cancelling);
        expectEquals(listener.completedProcessing->completed, clear ? 0 : 1);
    }
    expect(!activity.isAnyActive());
}

std::unique_ptr<juce::UnitTest> createBackgroundWorkTests()
{
    return std::make_unique<BackgroundWorkTests>();
}
}  // namespace audiobatch::tests
