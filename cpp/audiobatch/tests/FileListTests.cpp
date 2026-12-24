/// Tests for the files that the main view lists and what it keeps for them,
/// across re-analysis, cancellation, added and removed files, and rescans.
/// They run the real view without a window, on temporary copies and storage,
/// and dispatch messages only while they wait for a result.

#include "analysis/AudioAnalysisTypes.h"
#include "gui/AudioBatchComponent.h"
#include "gui/ResultsModel.h"
#include "MessagePump.h"
#include "TestHelpers.h"
#include "TestSuites.h"
#include "utils/StringFormat.h"

#include <JuceHeader.h>

#include <algorithm>
#include <memory>

namespace audiobatch::tests
{
namespace
{
/// Writes a mono square wave at half of full scale, long enough that its analysis can be interrupted.
bool writeTone(const juce::File& file, const double seconds)
{
    juce::AudioBuffer<float> samples(1, juce::roundToInt(seconds * 44'100.0));
    for (int sample = 0; sample < samples.getNumSamples(); ++sample) {
        samples.setSample(0, sample, sample % 100 < 50 ? 0.5f : -0.5f);
    }
    return writeFloatWav(file, samples);
}
}  // namespace

/// Drives the main view through the actions of its menus and drops.
/// Named in a friend declaration of the view, so the tests can read its rows.
class FileListTests final : public juce::UnitTest
{
public:
    FileListTests() : juce::UnitTest("File list") {}

    void runTest() override;

private:
    [[nodiscard]] static int countReadyRows(const AudioBatchComponent& view);

    [[nodiscard]] static bool waitUntilSettled(const AudioBatchComponent& view);

    void testCancelledReanalysis();
};

/// Returns how many rows show a successful analysis.
int FileListTests::countReadyRows(const AudioBatchComponent& view)
{
    return static_cast<int>(std::ranges::count_if(view.analysisResults, [](const auto& record) {
        return record.isReady();
    }));
}

/// Dispatches messages until no pass is running.
bool FileListTests::waitUntilSettled(const AudioBatchComponent& view)
{
    return dispatchUntil([&view] { return !view.isBackgroundWorkRunning(); });
}

/// Runs every case on a view of its own.
void FileListTests::runTest()
{
    testCancelledReanalysis();
}

/// Cancels a re-analysis while its files are waiting or being decoded.
/// The files did not change, so their earlier results are still valid.
void FileListTests::testCancelledReanalysis()
{
    beginTest("Cancelling a re-analysis keeps the earlier results");
    constexpr int fileCount {8};
    const TemporaryDirectory directory;
    juce::StringArray paths;
    for (int index = 0; index < fileCount; ++index) {
        const auto file = directory.getChildFile(utils::format("tone {}.wav", index));
        expect(writeTone(file, 20.0));
        paths.add(file.getFullPathName());
    }

    AudioBatchComponent view;
    view.openPaths(paths, false);
    expect(waitUntilSettled(view));
    expectEquals(countReadyRows(view), fileCount);

    view.selectAllRecords();
    view.reanalyzeSelectedRecords();
    expect(dispatchUntil([&view] { return view.fileActivity.isAnyActive(); }));
    expect(view.isBackgroundWorkRunning(), "The run finished before it could be cancelled");
    view.cancelCurrentWork();

    expect(!view.isBackgroundWorkRunning());
    expect(!view.fileActivity.isAnyActive());
    expectEquals(view.analysisResults.size(), fileCount);
    expectEquals(countReadyRows(view), fileCount);
    for (const auto& record : view.analysisResults) {
        expect(record.errorMessage.isEmpty(), record.errorMessage);
        expectWithinAbsoluteError(peakDecibels(record), -6.02, 0.01);
    }

    // A new file has no earlier result to return to, so it still needs a message that tells how to continue.
    const auto added = directory.getChildFile("added.wav");
    expect(writeTone(added, 20.0));
    view.openPaths({added.getFullPathName()}, false);
    expect(dispatchUntil([&view] { return view.fileActivity.isAnyActive(); }));
    view.cancelCurrentWork();
    const auto row = view.analysisResults.findRow(added.getFullPathName());
    expect(row.has_value());
    if (row) {
        expect(view.analysisResults[*row].hasError());
        expect(view.analysisResults[*row].errorMessage.contains("Re-analyze the file"));
    }
    expectEquals(countReadyRows(view), fileCount);
}

/// Creates the suite for the test main.
std::unique_ptr<juce::UnitTest> createFileListTests()
{
    return std::make_unique<FileListTests>();
}
}  // namespace audiobatch::tests
