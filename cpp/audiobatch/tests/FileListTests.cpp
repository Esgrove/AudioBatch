/// Tests for the files that the main view lists and what it keeps for them,
/// across re-analysis, cancellation, added and removed files, and rescans.
/// They run the real view without a window, on temporary copies and storage,
/// and dispatch messages only while they wait for a result.

#include "analysis/AudioAnalysisTypes.h"
#include "gui/AudioBatchComponent.h"
#include "gui/AudioBatchComponentState.h"
#include "gui/BackgroundWorkController.h"
#include "gui/FileListRoots.h"
#include "gui/ResultsModel.h"
#include "MessagePump.h"
#include "TestHelpers.h"
#include "TestSuites.h"
#include "utils/StringFormat.h"
#include <condition_variable>

#include <JuceHeader.h>

#include <algorithm>
#include <chrono>
#include <memory>
#include <mutex>
#include <optional>
#include <set>
#include <variant>

namespace audiobatch::tests
{
namespace
{
/// A short tone that every case copies under the names it needs.
constexpr auto FIXTURE {"sine_mono_44100_16.wav"};

/// Holds the analysis workers at the start of their files, so a test can act while a run is certainly unfinished.
/// It lets workers pass until it is closed.
class WorkerGate
{
public:
    /// Stops the workers that arrive from now on.
    void close()
    {
        const std::scoped_lock lock(mutex);
        closed = true;
    }

    /// Lets the waiting and the later workers pass.
    void open()
    {
        {
            const std::scoped_lock lock(mutex);
            closed = false;
        }
        condition.notify_all();
    }

    /// Blocks a worker while the gate is closed, with a limit so that a failed test cannot hang.
    void pass()
    {
        std::unique_lock lock(mutex);
        condition.wait_for(lock, std::chrono::seconds(30), [this] { return !closed; });
    }

private:
    /// Wakes the waiting workers when the gate opens.
    std::condition_variable condition;
    /// Guards the state of the gate.
    std::mutex mutex;
    /// Whether workers have to wait.
    bool closed {false};
};

/// Writes a mono square wave at half of full scale.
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
    [[nodiscard]] static juce::String describeRows(const AudioBatchComponent& view);

    [[nodiscard]] static int countReadyRows(const AudioBatchComponent& view);

    [[nodiscard]] static bool selectFile(AudioBatchComponent& view, const juce::String& fileName);
    [[nodiscard]] static bool waitUntilSettled(const AudioBatchComponent& view);

    static void holdWorkersAt(WorkerGate& gate, AudioBatchComponent& view);

    void testCancelledReanalysis();
    void testClearedFolders();
    void testFoldersDroppedWithFiles();
    void testGainDuringAnalysis();
    void testIndividualFiles();
#if JUCE_WINDOWS
    void testInvalidNames();
#endif
    void testNestedRoots();
    void testRemovedFiles();
    void testRemovedFilesDuringAnalysis();
};

/// Returns the file names of the rows in alphabetical order, separated by spaces.
juce::String FileListTests::describeRows(const AudioBatchComponent& view)
{
    juce::StringArray names;
    for (const auto& record : view.analysisResults) {
        names.add(record.fileName);
    }
    names.sort(false);
    return names.joinIntoString(" ");
}

/// Returns how many rows show a successful analysis.
int FileListTests::countReadyRows(const AudioBatchComponent& view)
{
    return static_cast<int>(std::ranges::count_if(view.analysisResults, [](const auto& record) {
        return record.isReady();
    }));
}

/// Selects only the row of the file with the given name, and returns false when it has none.
bool FileListTests::selectFile(AudioBatchComponent& view, const juce::String& fileName)
{
    for (int row = 0; row < view.analysisResults.size(); ++row) {
        if (view.analysisResults[row].fileName == fileName) {
            view.resultsTable.selectRow(row);
            return true;
        }
    }
    return false;
}

/// Dispatches messages until no pass is running.
bool FileListTests::waitUntilSettled(const AudioBatchComponent& view)
{
    return dispatchUntil([&view] { return !view.isBackgroundWorkRunning(); });
}

/// Makes the analysis workers of the view pass the gate after they have reported the start of a file.
/// The gate must outlive the view, and be open when the view is destroyed.
void FileListTests::holdWorkersAt(WorkerGate& gate, AudioBatchComponent& view)
{
    auto& work = view.backgroundWork;
    work.analysisCoordinator.setStartingCallback([&gate, &work](const juce::File& file, const int runId) {
        work.analysisEventBatcher.post({.event = FileStartedEvent {.file = file}, .runId = runId});
        gate.pass();
    });
}

/// Runs every case on a view of its own.
void FileListTests::runTest()
{
    testCancelledReanalysis();
    testClearedFolders();
    testIndividualFiles();
#if JUCE_WINDOWS
    testInvalidNames();
#endif
    testFoldersDroppedWithFiles();
    testNestedRoots();
    testRemovedFiles();
    testRemovedFilesDuringAnalysis();
    testGainDuringAnalysis();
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
        expect(writeTone(file, 1.0));
        paths.add(file.getFullPathName());
    }

    WorkerGate gate;
    AudioBatchComponent view;
    holdWorkersAt(gate, view);
    view.openPaths(paths, false);
    expect(waitUntilSettled(view));
    expectEquals(countReadyRows(view), fileCount);

    gate.close();
    view.selectAllRecords();
    view.reanalyzeSelectedRecords();
    expect(dispatchUntil([&view] { return view.fileActivity.isAnyActive(); }));
    view.cancelCurrentWork();
    gate.open();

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
    expect(writeTone(added, 1.0));
    gate.close();
    view.openPaths({added.getFullPathName()}, false);
    expect(dispatchUntil([&view] { return view.fileActivity.isAnyActive(); }));
    view.cancelCurrentWork();
    gate.open();
    const auto row = view.analysisResults.findRow(added.getFullPathName());
    expect(row.has_value());
    if (row) {
        expect(view.analysisResults[*row].hasError());
        expect(view.analysisResults[*row].errorMessage.contains("Re-analyze the file"));
    }
    expectEquals(countReadyRows(view), fileCount);
}

/// Clears a list that was scanned from a folder, and rescans with and without a file in the list.
void FileListTests::testClearedFolders()
{
    beginTest("Clear All forgets the folders of the list");
    const TemporaryDirectory directory;
    const auto folder = directory.getChildFile("music");
    expect(folder.createDirectory());
    expect(directory.copyFixture(FIXTURE, "music/one.wav").existsAsFile());
    const auto single = directory.copyFixture(FIXTURE, "single.wav");

    AudioBatchComponent view;
    view.openPaths({folder.getFullPathName()}, false);
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("one.wav"));

    view.clearAllRecords();
    view.rescanCurrentRoot();
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String());

    view.openPaths({single.getFullPathName()}, false);
    expect(waitUntilSettled(view));
    view.rescanCurrentRoot();
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("single.wav"));

    // The folder is new to the cleared list, so adding it scans it again instead of finding it already included.
    view.openPaths({folder.getFullPathName()}, true);
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("one.wav single.wav"));
}

#if JUCE_WINDOWS
/// Opens a folder with a name that holds half of a surrogate pair, which only Windows file systems store.
/// The file stays out of the list, and the status bar says so.
void FileListTests::testInvalidNames()
{
    beginTest("Names that are not valid Unicode are skipped and counted in the status bar");
    constexpr juce::juce_wchar lowSurrogate {0xdc80};
    const TemporaryDirectory directory;
    const auto invalid = directory.copyFixture(FIXTURE, juce::String::charToString(lowSurrogate) + ".wav");

    AudioBatchComponent view;
    const auto expectStatus = [this, &view](const juce::String& expected) {
        juce::String status;
        for (const auto* child : view.statusBar.getChildren()) {
            if (child->getName() == "Status") {
                status = dynamic_cast<const juce::Label&>(*child).getText();
            }
        }
        expectEquals(status, expected);
    };
    view.openPaths({invalid.getParentDirectory().getFullPathName()}, false);
    expect(waitUntilSettled(view));
    expectStatus("No supported audio files found, 1 skipped because the name is not valid Unicode");

    expect(directory.copyFixture(FIXTURE, "valid.wav").existsAsFile());
    view.rescanCurrentRoot();
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("valid.wav"));
    expectStatus("Loaded 1 files, 1 skipped because the name is not valid Unicode");
}
#endif

/// Rescans a list of a folder and a file from another folder.
void FileListTests::testIndividualFiles()
{
    beginTest("Rescan keeps files that were added one by one");
    const TemporaryDirectory directory;
    const auto folder = directory.getChildFile("music");
    expect(folder.createDirectory());
    expect(directory.copyFixture(FIXTURE, "music/one.wav").existsAsFile());
    const auto single = directory.copyFixture(FIXTURE, "single.wav");

    AudioBatchComponent view;
    view.openPaths({folder.getFullPathName()}, false);
    expect(waitUntilSettled(view));
    view.openPaths({single.getFullPathName()}, false);
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("one.wav single.wav"));

    expect(directory.copyFixture(FIXTURE, "music/two.wav").existsAsFile());
    view.rescanCurrentRoot();
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("one.wav single.wav two.wav"));
    expectEquals(countReadyRows(view), 3);

    beginTest("Rescan follows a file that was added on its own and then converted");
    const auto converted = directory.copyFixture("sine_stereo_44100_16.flac", "converted.flac");
    AudioBatchComponent conversionView;
    conversionView.openPaths({converted.getFullPathName()}, false);
    expect(waitUntilSettled(conversionView));
    conversionView.selectAllRecords();
    conversionView.normalizeSelectedRecords();
    expect(waitUntilSettled(conversionView));
    expectEquals(describeRows(conversionView), juce::String("converted.aif"));
    conversionView.rescanCurrentRoot();
    expect(waitUntilSettled(conversionView));
    expectEquals(describeRows(conversionView), juce::String("converted.aif"));

    beginTest("Rescan leaves out a file that was added on its own and then removed");
    conversionView.openPaths({single.getFullPathName()}, false);
    expect(waitUntilSettled(conversionView));
    expect(selectFile(conversionView, "converted.aif"));
    conversionView.removeSelectedRecords();
    conversionView.rescanCurrentRoot();
    expect(waitUntilSettled(conversionView));
    expectEquals(describeRows(conversionView), juce::String("single.wav"));
}

/// Adds nested folders and files in an order where later folders contain earlier roots.
void FileListTests::testNestedRoots()
{
    beginTest("A folder absorbs the listed folders and files inside it");
    const TemporaryDirectory directory;
    const auto parent = directory.getChildFile("music");
    const auto inner = parent.getChildFile("inner");
    expect(inner.createDirectory());
    const auto innerFile = directory.copyFixture(FIXTURE, "music/inner/one.wav");
    const auto parentFile = directory.copyFixture(FIXTURE, "music/two.wav");
    const auto single = directory.copyFixture(FIXTURE, "single.wav");

    FileListRoots roots;
    expect(roots.add({inner, parentFile, single}) == juce::Array<juce::File> {inner, parentFile, single});
    expect(roots.add({inner}).isEmpty(), "a listed folder needs no scan");
    expect(roots.add({innerFile}) == juce::Array<juce::File> {innerFile}, "a file is scanned when asked for");
    expect(roots.getExisting() == juce::Array<juce::File> {inner, parentFile, single});

    expect(roots.add({parent}) == juce::Array<juce::File> {parent, single});
    expect(roots.getFolders() == juce::Array<juce::File> {parent});
    expect(roots.add({inner}).isEmpty());

    roots.replace({innerFile, inner, parent});
    expect(roots.getExisting() == juce::Array<juce::File> {parent});

    roots.removeFiles({innerFile.getFullPathName(), parentFile.getFullPathName()});
    static_cast<void>(roots.add({single}));
    expectEquals(static_cast<int>(roots.getRemovedPaths().size()), 2);
    static_cast<void>(roots.add({innerFile}));
    expect(roots.getRemovedPaths() == std::set {parentFile.getFullPathName()});
    // The output of a conversion replaces whatever was removed at its path.
    roots.moveFile(innerFile, parentFile);
    expect(roots.getRemovedPaths().empty());
    roots.clear();
    expect(roots.empty());
    expect(roots.getExisting().isEmpty());
}

/// Drops a folder and files at once, replacing the list and adding to it.
void FileListTests::testFoldersDroppedWithFiles()
{
    beginTest("Folders dropped together with files are listed");
    const TemporaryDirectory directory;
    const auto folder = directory.getChildFile("music/inner");
    expect(folder.createDirectory());
    expect(directory.copyFixture(FIXTURE, "music/inner/one.wav").existsAsFile());
    const auto other = directory.getChildFile("other");
    expect(other.createDirectory());
    expect(directory.copyFixture(FIXTURE, "other/two.wav").existsAsFile());
    const auto single = directory.copyFixture(FIXTURE, "single.wav");
    const auto unsupported = directory.getChildFile("notes.txt");
    expect(unsupported.replaceWithText("not audio"));

    AudioBatchComponent view;
    view.openPaths({single.getFullPathName(), folder.getParentDirectory().getFullPathName()}, false);
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("one.wav single.wav"));

    view.openPaths({other.getFullPathName(), unsupported.getFullPathName()}, true);
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("one.wav single.wav two.wav"));

    view.openPaths({other.getFullPathName(), unsupported.getFullPathName()}, false);
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("two.wav"));
}

/// Removes a file of a scanned folder, then scans the folder again in every way that finds the file on disk.
void FileListTests::testRemovedFiles()
{
    beginTest("A removed file stays out of later scans until it is added again or the list is cleared");
    const TemporaryDirectory directory;
    const auto folder = directory.getChildFile("music");
    const auto other = directory.getChildFile("other");
    expect(folder.createDirectory());
    expect(other.createDirectory());
    expect(directory.copyFixture(FIXTURE, "music/one.wav").existsAsFile());
    const auto removed = directory.copyFixture(FIXTURE, "music/two.wav");
    expect(directory.copyFixture(FIXTURE, "other/three.wav").existsAsFile());

    AudioBatchComponent view;
    view.openPaths({folder.getFullPathName()}, false);
    expect(waitUntilSettled(view));
    expect(selectFile(view, "two.wav"));
    view.removeSelectedRecords();
    expectEquals(describeRows(view), juce::String("one.wav"));

    view.openPaths({other.getFullPathName()}, true);
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("one.wav three.wav"));
    view.rescanCurrentRoot();
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("one.wav three.wav"));

    view.openPaths({removed.getFullPathName()}, false);
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("one.wav three.wav two.wav"));
    view.rescanCurrentRoot();
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("one.wav three.wav two.wav"));

    expect(selectFile(view, "two.wav"));
    view.removeSelectedRecords();
    view.clearAllRecords();
    view.openPaths({folder.getFullPathName()}, true);
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("one.wav two.wav"));

    // Opening a folder instead of adding it starts a new list.
    expect(selectFile(view, "two.wav"));
    view.removeSelectedRecords();
    view.openPaths({folder.getFullPathName()}, false);
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("one.wav two.wav"));
}

/// Removes files while a scan looks for them and while they wait for their analysis.
void FileListTests::testRemovedFilesDuringAnalysis()
{
    beginTest("A file removed during an analysis stays out of that run and of later scans");
    const TemporaryDirectory directory;
    const auto folder = directory.getChildFile("music");
    const auto other = directory.getChildFile("other");
    expect(folder.createDirectory());
    expect(other.createDirectory());
    for (const auto* fileName : {"music/one.wav", "music/two.wav", "music/three.wav"}) {
        expect(directory.copyFixture(FIXTURE, fileName).existsAsFile());
    }
    expect(directory.copyFixture(FIXTURE, "other/four.wav").existsAsFile());

    WorkerGate gate;
    AudioBatchComponent view;
    holdWorkersAt(gate, view);
    gate.close();
    view.openPaths({folder.getFullPathName()}, false);
    expect(dispatchUntil([&view] { return view.analysisResults.size() == 3; }));
    expect(selectFile(view, "two.wav"));
    view.removeSelectedRecords();

    // The new folder replaces the run, which takes over the folder of the first one.
    view.openPaths({other.getFullPathName()}, true);
    gate.open();
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("four.wav one.wav three.wav"));

    // The rescan has not listed its files yet when the row is removed.
    view.rescanCurrentRoot();
    expect(selectFile(view, "three.wav"));
    view.removeSelectedRecords();
    expect(dispatchUntil([&view] {
        const auto* run = std::get_if<AnalyzingWork>(&view.backgroundWork.getWork());
        return run == nullptr || run->planReceived;
    }));
    if (const auto* run = std::get_if<AnalyzingWork>(&view.backgroundWork.getWork())) {
        expectEquals(run->expected, 2, "The progress counts files that are not in the list");
    }
    expect(waitUntilSettled(view));
    view.rescanCurrentRoot();
    expect(waitUntilSettled(view));
    expectEquals(describeRows(view), juce::String("four.wav one.wav"));
    expectEquals(countReadyRows(view), 2);
}

/// Sets a gain while a file waits for its first result, while it is analyzed again,
/// and while a version that was written after its last result is analyzed.
void FileListTests::testGainDuringAnalysis()
{
    const TemporaryDirectory directory;
    const auto file = directory.getChildFile("tone.wav");
    expect(writeTone(file, 1.0));

    WorkerGate gate;
    AudioBatchComponent view;
    holdWorkersAt(gate, view);
    gate.close();
    const auto gainOf = [](const std::optional<AudioAnalysisRecord>& record) {
        return record && record->customGain ? record->customGain->value : 0.0f;
    };
    const auto setGainDuringRun = [&](const float gain) {
        expect(dispatchUntil([&view] { return view.fileActivity.isAnyActive(); }));
        expect(selectFile(view, file.getFileName()));
        view.applyCustomGainToSelection(Decibels {gain});
        gate.open();
        expect(waitUntilSettled(view));
        gate.close();
        expectEquals(countReadyRows(view), 1);
        expectEquals(gainOf(view.analysisResults[0]), gain, "the table lost the gain");
        expect(
            dispatchUntil([&] { return juce::approximatelyEqual(gainOf(view.analysisCache.getAnalysis(file)), gain); }),
            "the database lost the gain"
        );
    };

    beginTest("A gain set during the first analysis of a file is kept");
    view.openPaths({file.getFullPathName()}, false);
    setGainDuringRun(-3.0f);

    beginTest("A gain set while a file is analyzed again is kept");
    view.selectAllRecords();
    view.reanalyzeSelectedRecords();
    setGainDuringRun(-4.0f);

    beginTest("A gain set while a changed file is analyzed is kept");
    expect(writeTone(file, 1.5));
    view.rescanCurrentRoot();
    setGainDuringRun(-5.0f);
    gate.open();
}

/// Creates the suite for the test main.
std::unique_ptr<juce::UnitTest> createFileListTests()
{
    return std::make_unique<FileListTests>();
}
}  // namespace audiobatch::tests
