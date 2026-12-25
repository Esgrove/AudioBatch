/// Tests for the shared helpers in AppInfo, FileUtils, AudioFormatUtils, ThreadUtils, ConsolePrint,
/// and DecodeFailureTracker, and for the format checks of the null test that the plugin tests rely on.
/// The message loop check runs in a helper process, since stopping the loop ends it for the whole process.

#include "analysis/DecodeFailureTracker.h"
#include "TestHelpers.h"
#include "TestSuites.h"
#include "utils/AppInfo.h"
#include "utils/AudioFormatUtils.h"
#include "utils/BackgroundRunner.h"
#include "utils/CallbackAccess.h"
#include "utils/ConsolePrint.h"
#include "utils/FileUtils.h"
#include "utils/Log.h"
#include "utils/MessageThreadBatcher.h"
#include "utils/StringFormat.h"
#include "utils/ThreadUtils.h"
#include <string_view>

#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <chrono>
#include <cstddef>
#include <latch>
#include <memory>
#include <span>
#include <stdexcept>
#include <thread>
#include <utility>
#include <vector>

#if JUCE_MAC
#include "analysis/BitDepthDetection.h"
#elif JUCE_WINDOWS
#include <fstream>
#endif

namespace audiobatch::tests
{
namespace
{
/// A fixed-point reader whose reads write integer samples and then report a failure,
/// like a decoder that fails part way through a block.
class FailingFixedPointReader final : public juce::AudioFormatReader
{
public:
    /// Creates a mono 16-bit reader with one second of audio.
    FailingFixedPointReader() : juce::AudioFormatReader(nullptr, "Failing")
    {
        sampleRate = 44'100.0;
        bitsPerSample = 16;
        lengthInSamples = 44'100;
        numChannels = 1;
        usesFloatingPointData = false;
    }

    /// Fills the destination with integers whose bits read as 0.5 when reinterpreted as floats, and fails.
    bool readSamples(
        int* const* destSamples,
        const int numDestChannels,
        const int startOffsetInDestBuffer,
        juce::int64 /*startSampleInFile*/,
        const int numSamples
    ) override
    {
        for (auto* const channel : std::span(destSamples, static_cast<std::size_t>(numDestChannels))) {
            const std::span samples(channel, static_cast<std::size_t>(startOffsetInDestBuffer + numSamples));
            std::ranges::fill(
                samples.subspan(static_cast<std::size_t>(startOffsetInDestBuffer)), std::bit_cast<int>(0.5f)
            );
        }

        return false;
    }
};

}  // namespace

/// Checks the generic file, format, and cancellation helpers.
class UtilsTests final : public juce::UnitTest
{
public:
    UtilsTests() : juce::UnitTest("Shared helpers", "AudioBatch") {}

    void runTest() override;

private:
    static bool writeWavCopy(
        const juce::File& source,
        const juce::File& destination,
        double sampleRate,
        int bitsPerSample,
        juce::AudioFormatWriterOptions::SampleFormat sampleFormat
    );

    void runCallbackAccessTests();
    void runConcurrentDirectoryTests();
    void runDisposalTests();
    void runFolderGroupingTests(const juce::File& root);
    void runMessageLoopTest();
    void runMp3TimingTests();
    void runNullTestFormatTests();

    void runOutputOwnershipTests();
    void runPickerFilterTests();
    void runRecoveryPreservationTests();
    void runSettingsBackupTests();
    void runSourceSafetyTests();
    void runWrittenAudioValidationTests(const juce::File& root);
};

/// Proves one-attempt callback exclusion, nested control ownership, and release/acquire publication.
void UtilsTests::runCallbackAccessTests()
{
    beginTest("Callback admission is exclusive, nonrecursive, and closed throughout nested controls");
    utils::CallbackAccess access;
    {
        const utils::CallbackAccessGuard first(access);
        const utils::CallbackAccessGuard second(access);
        expect(first.isAcquired());
        expect(!second.isAcquired());
    }
    {
        const utils::CallbackControlGuard outer(access);
        {
            const utils::CallbackControlGuard inner(access);
            const utils::CallbackAccessGuard rejected(access);
            expect(!rejected.isAcquired());
        }
        const utils::CallbackAccessGuard rejected(access);
        expect(!rejected.isAcquired());
    }
    {
        const utils::CallbackAccessGuard reopened(access);
        expect(reopened.isAcquired());
    }

    beginTest("Closing admission waits for the active callback and cannot be erased by its release");
    std::latch entered(1);
    std::latch release(1);
    std::latch controllerEntered(1);
    std::latch releaseController(1);
    int protectedValue = 0;
    std::atomic<bool> callbackAcquired {false};
    std::atomic<bool> controllerSawCallback {false};
    std::thread callback([&] {
        const utils::CallbackAccessGuard guard(access);
        callbackAcquired.store(guard.isAcquired());
        entered.count_down();
        release.wait();
        protectedValue = 17;
    });
    entered.wait();
    std::thread controller([&] {
        const utils::CallbackControlGuard guard(access);
        controllerSawCallback.store(protectedValue == 17);
        protectedValue = 42;
        controllerEntered.count_down();
        releaseController.wait();
    });
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(2);
    while (!access.isControlPendingForTesting() && std::chrono::steady_clock::now() < deadline) {
        std::this_thread::yield();
    }
    expect(access.isControlPendingForTesting());
    release.count_down();
    callback.join();
    controllerEntered.wait();
    {
        const utils::CallbackAccessGuard rejected(access);
        expect(!rejected.isAcquired());
    }
    releaseController.count_down();
    controller.join();
    {
        const utils::CallbackAccessGuard reopened(access);
        expect(reopened.isAcquired());
        expect(callbackAcquired.load());
        expect(controllerSawCallback.load());
        expectEquals(protectedValue, 42);
    }

    beginTest("Competing controls and continuous callbacks never overlap mutable renderer access");
    constexpr int iterations {256};
    std::atomic<int> owners {0};
    std::atomic<bool> overlap {false};
    std::atomic<bool> finished {false};
    std::thread continuous([&] {
        while (!finished.load()) {
            const utils::CallbackAccessGuard guard(access);
            if (guard.isAcquired()) {
                if (owners.fetch_add(1) != 0) {
                    overlap.store(true);
                }
                ++protectedValue;
                owners.fetch_sub(1);
            }
        }
    });
    const auto mutate = [&] {
        for (int iteration = 0; iteration < iterations; ++iteration) {
            const utils::CallbackControlGuard guard(access);
            if (owners.fetch_add(1) != 0) {
                overlap.store(true);
            }
            ++protectedValue;
            owners.fetch_sub(1);
        }
    };
    std::thread firstControl(mutate);
    std::thread secondControl(mutate);
    firstControl.join();
    secondControl.join();
    finished.store(true);
    continuous.join();
    expect(!overlap.load());
    expect(protectedValue >= 42 + iterations * 2);
}

/// Checks that simultaneous directory owners cannot select or remove each other's paths.
void UtilsTests::runConcurrentDirectoryTests()
{
    beginTest("Concurrent test directories retain separate filesystem ownership");
    constexpr std::size_t workerCount {8};
    constexpr int roundCount {16};
    for (int round = 0; round < roundCount; ++round) {
        std::latch start(static_cast<std::ptrdiff_t>(workerCount));
        std::array<std::unique_ptr<TemporaryDirectory>, workerCount> directories;
        std::atomic<bool> separateOwnership {true};
        std::vector<std::jthread> workers;
        workers.reserve(workerCount);
        for (std::size_t worker = 0; worker < workerCount; ++worker) {
            workers.emplace_back([&, worker] {
                start.arrive_and_wait();
                directories[worker] = std::make_unique<TemporaryDirectory>();
                if (!directories[worker]->getChildFile("owner.txt").replaceWithText(juce::String(worker))) {
                    separateOwnership = false;
                }
            });
        }
        workers.clear();
        for (std::size_t worker = 0; worker < workerCount; ++worker) {
            const auto marker = directories[worker]->getChildFile("owner.txt");
            expectEquals(marker.loadFileAsString(), juce::String(worker));
            for (std::size_t other = 0; other < worker; ++other) {
                expect(marker != directories[other]->getChildFile("owner.txt"));
            }
        }
        expect(separateOwnership.load());
    }
}

/// Checks that a settings file JUCE cannot read is kept as a backup instead of being overwritten with defaults.
void UtilsTests::runSettingsBackupTests()
{
    beginTest("An unreadable settings file is kept as a backup before defaults are saved over it");
    const TemporaryDirectory settingsDirectory;
    const auto storageRoot = settingsDirectory.getChildFile("storage");
    const auto settingsFile = utils::createApplicationSettingsOptions(storageRoot).getDefaultFile();
    expect(settingsFile.getParentDirectory().createDirectory());
    const auto backup = settingsFile.getSiblingFile(settingsFile.getFileName() + ".invalid");

    expect(settingsFile.replaceWithText(R"(<PROPERTIES><VALUE name="kept" val="1"/></PROPERTIES>)"));
    static_cast<void>(utils::createApplicationSettingsOptions(storageRoot));
    expect(settingsFile.existsAsFile() && !backup.exists());

    expect(settingsFile.replaceWithText(R"(<PROPERTIES><VALUE name="broken")"));
    static_cast<void>(utils::createApplicationSettingsOptions(storageRoot));
    expect(!settingsFile.exists());
    expectEquals(backup.loadFileAsString(), juce::String(R"(<PROPERTIES><VALUE name="broken")"));

    expect(settingsFile.replaceWithText("not xml"));
    static_cast<void>(utils::createApplicationSettingsOptions(storageRoot));
    expectEquals(backup.loadFileAsString(), juce::String("not xml"));
}

/// Runs the helper checks.
void UtilsTests::runTest()
{
    const auto root = juce::File::getSpecialLocation(juce::File::tempDirectory);
    runCallbackAccessTests();
    runConcurrentDirectoryTests();
    runSettingsBackupTests();

    beginTest("Startup flags recognize complete options and their short aliases");
    {
        expect(utils::isVersionRequest("--version"));
        expect(utils::isVersionRequest("-V"));
        expect(!utils::isVersionRequest({}));
        expect(!utils::isVersionRequest("--versions"));
        expect(!utils::isVersionRequest("track--version.wav"));
        expect(!utils::isVersionRequest("--headless"));
        expect(utils::isHeadlessRequest("--headless"));
        expect(utils::isHeadlessRequest("-H"));
        expect(!utils::isHeadlessRequest({}));
        expect(!utils::isHeadlessRequest("--headless-mode"));
        expect(!utils::isHeadlessRequest("track--headless.wav"));
        expect(!utils::isHeadlessRequest("--version"));
    }

    beginTest("Path arguments skip options and resolve against the working directory");
    {
        const auto workingDirectory = juce::File::getCurrentWorkingDirectory();
        const auto absoluteFolder = root.getChildFile("AudioBatch path arguments").getFullPathName();
        const auto paths = utils::getPathArguments(
            utils::format("--headless track.wav {} -psn_0_12345 track.wav", absoluteFolder.quoted())
        );

        expectEquals(paths.size(), 2);
        expectEquals(paths[0], workingDirectory.getChildFile("track.wav").getFullPathName());
        expectEquals(paths[1], absoluteFolder);
        expect(utils::getPathArguments({}).isEmpty());
        expect(utils::getPathArguments("--headless -V").isEmpty());
    }

    beginTest("System information retains indented details without padding one-line messages");
    {
        const ScopedLogCapture capture;
        utils::logSystemInfo();
        utils::logInfo("Processing log check");
        const auto messages = capture.getMessages();
        expect(messages.size() >= 3);
        if (messages.size() >= 3) {
            expect(messages[0].contains("[INFO]: System info\n    AudioBatch"), messages[0]);
            for (int index = 1; index < messages.size() - 1; ++index) {
                expect(messages[index].startsWith("    "), messages[index]);
            }
            expect(messages[messages.size() - 1].endsWith("[INFO]: Processing log check"));
        }
    }

    beginTest("Extensions are lowercased without the leading dot");
    {
        expectEquals(utils::normalizeExtension(" .MP3 "), juce::String("mp3"));
        expectEquals(utils::fileExtension(root.getChildFile("Song.AIFF")), juce::String("aiff"));
        expectEquals(utils::fileExtension(root.getChildFile("no_extension")), juce::String());
    }

    runFolderGroupingTests(root);

    runPickerFilterTests();

    beginTest("Audio file types are recognised by extension");
    {
        expect(utils::isMp3File(root.getChildFile("a.MP3")));
        expect(!utils::isMp3File(root.getChildFile("a.mp4")));
        expect(utils::isAiffFile(root.getChildFile("a.aif")));
        expect(utils::isAiffFile(root.getChildFile("a.aifc")));
        expect(!utils::isAiffFile(root.getChildFile("a.wav")));
        expect(utils::isWavFile(root.getChildFile("a.WAVE")));
    }

    beginTest("The AIFF writer is available");
    {
        const juce::AudioFormatManager emptyManager;
        expect(!utils::findAiffFormat(emptyManager));
        const auto& formatManager = utils::threadLocalFormatManager();
        const auto aiffFormat = utils::findAiffFormat(formatManager);
        expect(aiffFormat.has_value());
        if (aiffFormat) {
            expect(&aiffFormat->get() == formatManager.findFormatForFileExtension("aif"));
        }
        expectEquals(utils::peakMagnitude(-0.5f), 0.5f);
    }

    runWrittenAudioValidationTests(root);

    beginTest("A temporary output replaces its source in place");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.aif");
        expect(source.replaceWithText("old"));

        const utils::OutputTemporaryFile temporaryFile(source);
        expect(temporaryFile.getFile().replaceWithText("new"));

        expect(
            utils::commitTemporaryOutput(temporaryFile, source, source, false, utils::FileIdentity(source)).has_value()
        );
        expectEquals(source.loadFileAsString(), juce::String("new"));
    }

    beginTest("A temporary output never replaces an unrelated file without overwrite");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        expect(source.replaceWithText("source"));
        expect(output.replaceWithText("unrelated"));

        const utils::OutputTemporaryFile temporaryFile(output);
        expect(temporaryFile.getFile().replaceWithText("new"));

        const auto error
            = utils::commitTemporaryOutput(temporaryFile, source, output, false, utils::FileIdentity(source))
                  .error_or({});
        expect(error.contains("already exists"), error);
        expectEquals(output.loadFileAsString(), juce::String("unrelated"));
        expectEquals(source.loadFileAsString(), juce::String("source"));
    }

    beginTest("Force overwrite never trashes a folder at the output path");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        expect(source.replaceWithText("source"));
        expect(output.createDirectory());
        const auto keptFile = output.getChildFile("kept.txt");
        expect(keptFile.replaceWithText("kept"));

        const utils::OutputTemporaryFile temporaryFile(output);
        expect(temporaryFile.getFile().replaceWithText("new"));

        const auto error
            = utils::commitTemporaryOutput(temporaryFile, source, output, true, utils::FileIdentity(source))
                  .error_or({});
        expect(error.contains("not a file"), error);
        expect(keptFile.existsAsFile());
        expectEquals(source.loadFileAsString(), juce::String("source"));
    }

    beginTest("Force overwrite replaces the existing output and disposes of it and the source");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        expect(source.replaceWithText("source"));
        expect(output.replaceWithText("previous"));

        const utils::OutputTemporaryFile temporaryFile(output);
        expect(temporaryFile.getFile().replaceWithText("new"));

        juce::StringArray disposedContents;
        const auto commit = utils::commitTemporaryOutput(
            temporaryFile, source, output, true, utils::FileIdentity(source), [&](const juce::File& file) {
                disposedContents.add(file.loadFileAsString());
                return file.deleteFile();
            }
        );

        expect(commit.has_value(), commit.error_or({}));
        expectEquals(output.loadFileAsString(), juce::String("new"));
        expect(!source.exists());
        expectEquals(disposedContents.joinIntoString(","), juce::String("source,previous"));
        expectEquals(output.getParentDirectory().findChildFiles(juce::File::findFiles, false).size(), 1);
    }

    beginTest("A forced commit that cannot dispose of the source restores the previous output");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        expect(source.replaceWithText("source"));
        expect(output.replaceWithText("previous"));

        const utils::OutputTemporaryFile temporaryFile(output);
        expect(temporaryFile.getFile().replaceWithText("new"));

        const auto error = utils::commitTemporaryOutput(
                               temporaryFile, source, output, true, utils::FileIdentity(source), [](const juce::File&) {
                                   return false;
                               }
        ).error_or({});

        expect(error.contains("original audio file"), error);
        expectEquals(output.loadFileAsString(), juce::String("previous"));
        expectEquals(source.loadFileAsString(), juce::String("source"));
        expectEquals(output.getParentDirectory().findChildFiles(juce::File::findFiles, false).size(), 2);
    }

    runOutputOwnershipTests();
    runDisposalTests();

    beginTest("CSV fields are escaped");
    {
        expectEquals(utils::escapeCsvField("plain"), juce::String("plain"));
        expectEquals(utils::escapeCsvField("a,b"), juce::String(R"("a,b")"));
        expectEquals(utils::escapeCsvField(R"(say "hi")"), juce::String(R"("say ""hi""")"));
    }

    beginTest("Display width counts terminal columns");
    {
        expectEquals(console::displayWidth("plain"), 5);
        expectEquals(console::displayWidth(juce::String()), 0);
        expectEquals(console::displayWidth(juce::String::fromUTF8("\xe6\x97\xa5\xe6\x9c\xac")), 4);
    }

    beginTest("A message thread call runs directly on the message thread");
    {
        bool ran = false;
        expect(utils::callOnMessageThread([&ran] { ran = true; }, {}));
        expect(ran);
    }

    beginTest("A queued message thread call from a worker is abandoned when cancelled");
    {
        // The test runs on the message thread and does not dispatch messages,
        // so the call stays queued until the worker gives up on it.
        std::atomic<bool> cancelled {false};
        std::atomic<bool> ran {false};
        std::atomic<int> outcome {-1};

        std::thread worker([&] {
            const auto completed
                = utils::callOnMessageThread([&ran] { ran = true; }, [&cancelled] { return cancelled.load(); });
            outcome = completed ? 1 : 0;
        });

        juce::Thread::sleep(50);
        cancelled = true;
        worker.join();

        expectEquals(outcome.load(), 0);
        expect(!ran.load());
    }

    beginTest("Values posted from a worker are delivered in one batch, in posting order");
    {
        std::vector<std::vector<int>> batches;
        utils::MessageThreadBatcher<int> batcher([&batches](std::vector<int> batch) {
            batches.push_back(std::move(batch));
        });

        // The test runs on the message thread without dispatching messages, so delivery is triggered by hand.
        batcher.deliverPending();
        expect(batches.empty());

        std::thread worker([&batcher] {
            for (int value = 1; value <= 3; ++value) {
                batcher.post(value);
            }
        });
        worker.join();

        batcher.deliverPending();
        batcher.deliverPending();
        expectEquals(static_cast<int>(batches.size()), 1);
        expect(!batches.empty() && batches.front() == std::vector {1, 2, 3});
    }

    beginTest("An exception being handled is described by its message");
    {
        try {
            throw std::runtime_error("worker failure");
        } catch (...) {
            expectEquals(utils::describeCurrentException(), juce::String("worker failure"));
        }
    }

    beginTest("An empty cancellation check never cancels");
    {
        expect(!utils::isCancellationRequested({}));
        expect(utils::isCancellationRequested([] { return true; }));
    }

    beginTest("A progress range maps a phase into part of the whole operation");
    {
        std::vector<float> reported;
        const utils::ProgressCallback onProgress = [&reported](const float progress) { reported.push_back(progress); };
        const auto phase = utils::makeProgressRange(onProgress, 0.2f, 0.6f);
        phase(0.0f);
        phase(0.5f);
        phase(2.0f);

        expectEquals(static_cast<int>(reported.size()), 3);
        expectWithinAbsoluteError(reported[0], 0.2f, 1.0e-6f);
        expectWithinAbsoluteError(reported[1], 0.4f, 1.0e-6f);
        expectWithinAbsoluteError(reported[2], 0.6f, 1.0e-6f);
        const utils::ProgressCallback noProgress;
        expect(utils::makeProgressRange(noProgress, 0.0f, 1.0f) == nullptr);
        expectWithinAbsoluteError(utils::progressFraction(1, 4), 0.25f, 1.0e-6f);
        expectEquals(utils::progressFraction(0, 0), 1.0f);
    }

    beginTest("Throttled progress skips small steps but always reports completion");
    {
        std::vector<float> reported;
        const auto onProgress
            = utils::makeThrottledProgress([&reported](const float progress) { reported.push_back(progress); });

        for (int step = 0; step <= 1000; ++step) {
            onProgress(static_cast<float>(step) / 1000.0f);
        }

        expect(!reported.empty());
        expect(reported.size() < 1000, juce::String(static_cast<int>(reported.size())));
        expectEquals(reported.back(), 1.0f);
        expect(std::ranges::is_sorted(reported));
        for (std::size_t index = 1; index + 1 < reported.size(); ++index) {
            expectGreaterOrEqual(reported[index] - reported[index - 1], 0.001f);
        }
        expect(utils::makeThrottledProgress({}) == nullptr);
    }

    beginTest("Throttled progress forwards steps of a tenth of a percent");
    {
        std::vector<float> reported;
        const auto onProgress
            = utils::makeThrottledProgress([&reported](const float progress) { reported.push_back(progress); });

        onProgress(0.0f);
        // Waits past the minimum interval, so only the size of the step decides what is forwarded.
        juce::Thread::sleep(60);
        onProgress(0.0005f);
        onProgress(0.0015f);

        expectEquals(static_cast<int>(reported.size()), 2);
        expectEquals(reported.back(), 0.0015f);
    }

    beginTest("Padded MP3 frames without a frame-count header have an exact readable length");
    {
        const TemporaryDirectory temporary;
        const auto file = temporary.copyFixture("sine_stereo_44100_320k.mp3");
        juce::MemoryBlock data;
        expect(file.loadFileAsData(data));
        const std::span<char> bytes(static_cast<char*>(data.getData()), data.getSize());

        for (const std::string_view marker : {"Info", "Xing"}) {
            const auto found = std::ranges::search(bytes, marker);
            if (!found.empty()) {
                std::ranges::fill(found, '\0');
            }
        }

        expect(file.replaceWithData(data.getData(), data.getSize()));
        auto reader = utils::createAudioReader(file);
        expect(reader != nullptr);

        if (reader != nullptr) {
            expectEquals(reader->lengthInSamples, static_cast<juce::int64>(41 * 1152 - 529));
            juce::AudioBuffer<float> buffer(2, 512);
            for (juce::int64 position = 0; position < reader->lengthInSamples; position += 512) {
                const auto samples = static_cast<int>(juce::jmin<juce::int64>(512, reader->lengthInSamples - position));
                expect(utils::readFloatSamples(*reader, utils::writePointers(buffer), position, samples));
            }
        }

        reader.reset();
        juce::MemoryBlock trailingTag(128, true);
        std::copy_n("TAG", 3, static_cast<char*>(trailingTag.getData()));
        data.append(trailingTag.getData(), trailingTag.getSize());
        expect(file.replaceWithData(data.getData(), data.getSize()));
        reader = utils::createAudioReader(file);
        expect(reader != nullptr);
        if (reader != nullptr) {
            expectEquals(reader->lengthInSamples, static_cast<juce::int64>(41 * 1152 - 529));
        }
    }

    runMp3TimingTests();

    beginTest("Readers retain indexed MP3 and PCM lengths and reject unreadable files");
    {
        for (const auto* fixtureName : {"sine_stereo_44100_320k.mp3", "sine_stereo_44100_16.aif"}) {
            const auto file = fixtureFile(fixtureName);
            const std::unique_ptr<juce::AudioFormatReader> original(
                utils::threadLocalFormatManager().createReaderFor(file)
            );
            const auto reader = utils::createAudioReader(file);
            expect(original != nullptr && reader != nullptr);
            if (original != nullptr && reader != nullptr) {
                expectEquals(reader->lengthInSamples, original->lengthInSamples);
            }
        }
        expect(utils::createAudioReader(fixtureFile("broken.wav")) == nullptr);
    }

    beginTest("A failed read from a fixed-point reader leaves silence instead of raw integers");
    {
        FailingFixedPointReader reader;
        juce::AudioBuffer<float> buffer(1, 64);
        buffer.setSample(0, 0, 0.25f);

        expect(!utils::readFloatSamples(reader, utils::writePointers(buffer), 0, 64));
        expectEquals(buffer.getMagnitude(0, 0, 64), 0.0f);
    }

    beginTest("Decode failures are tolerated in isolation and reported in a notice");
    {
        constexpr int blockSize = 1024;
        const auto blockStart = [](const juce::int64 block) { return block * blockSize; };
        FailingFixedPointReader reader;
        reader.lengthInSamples = blockStart(10);
        DecodeFailureTracker tracker(reader);
        expect(tracker.recordBlock(true, 0, blockSize));
        expectEquals(tracker.getNotice(), juce::String());

        expect(tracker.recordBlock(false, blockStart(1), blockSize));
        expect(tracker.recordBlock(true, blockStart(2), blockSize));
        // A failed final block is expected for MP3 files and is not reported.
        expect(tracker.recordBlock(false, blockStart(9), blockSize));
        expectEquals(tracker.getFailedBlockCount(), 1);
        expectEquals(tracker.getNotice(), juce::String("1 audio section(s) failed to decode, first at sample 1024"));

        for (int block = 3; block < 3 + DecodeFailureTracker::MAXIMUM_CONSECUTIVE_FAILURES - 1; ++block) {
            expect(tracker.recordBlock(false, blockStart(block), blockSize));
        }

        expect(!tracker.recordBlock(false, blockStart(5), blockSize));
        expect(tracker.getErrorMessage().contains("5120"), tracker.getErrorMessage());
    }

    beginTest("The notice covers the damage that the reader worked around");
    {
        FailingFixedPointReader reader;
        DecodeFailureTracker tracker(reader);
        // Up to a tenth of a second may be missing without a notice.
        reader.damage.statedLengthInSamples = 44'100 + 4410;
        expectEquals(tracker.getNotice(), juce::String());
        ++reader.damage.statedLengthInSamples;
        expectEquals(tracker.getNotice(), juce::String("The audio ended at sample 44100 of the 48511 the file states"));

        expect(tracker.recordBlock(false, 2048, 1024));
        reader.damage.numSilencedSections = 2;
        reader.damage.firstSilencedSample = 1000;
        expectEquals(
            tracker.getNotice(),
            juce::String(
                "3 audio section(s) failed to decode, first at sample 1000. "
                "The audio ended at sample 44100 of the 48511 the file states"
            )
        );
        reader.damage.firstSilencedSample = 3000;
        expect(tracker.getNotice().contains("first at sample 2048"), tracker.getNotice());
    }

    runMessageLoopTest();
    runNullTestFormatTests();
}

/// Writes every sample of the source to a WAV file with the given sample rate, bit depth, and sample type.
/// Returns false when the source cannot be read or the copy cannot be written.
bool UtilsTests::writeWavCopy(
    const juce::File& source,
    const juce::File& destination,
    const double sampleRate,
    const int bitsPerSample,
    const juce::AudioFormatWriterOptions::SampleFormat sampleFormat
)
{
    const auto reader = utils::createAudioReader(source);
    if (reader == nullptr) {
        return false;
    }

    std::unique_ptr<juce::OutputStream> stream = destination.createOutputStream();
    juce::WavAudioFormat format;
    auto const writer = format.createWriterFor(
        stream,
        juce::AudioFormatWriterOptions()
            .withSampleRate(sampleRate)
            .withNumChannels(static_cast<int>(reader->numChannels))
            .withBitsPerSample(bitsPerSample)
            .withSampleFormat(sampleFormat)
    );
    return writer != nullptr && writer->writeFromAudioReader(*reader, 0, reader->lengthInSamples);
}

/// Checks the file chooser's registered-format filter without opening a native picker.
void UtilsTests::runPickerFilterTests()
{
    beginTest("File picker uses every registered analysis format extension");
    const auto& manager = utils::threadLocalFormatManager();
    const auto patterns = manager.getWildcardForAllFormats();
    for (int index = 0; index < manager.getNumKnownFormats(); ++index) {
        for (const auto& extension : manager.getKnownFormat(index)->getFileExtensions()) {
            expect(patterns.containsIgnoreCase("*" + extension), extension);
        }
    }
    for (const auto* extension : {"*.wav", "*.aif", "*.flac", "*.mp3"}) {
        expect(patterns.containsIgnoreCase(extension), extension);
    }
#if JUCE_MAC
    for (const auto* extension : {"*.m4a", "*.aac"}) {
        expect(patterns.containsIgnoreCase(extension), extension);
    }
#endif
}

/// Checks how files are grouped by parent folder for revealing and opening them.
void UtilsTests::runFolderGroupingTests(const juce::File& root)
{
    beginTest("Files group by parent folder in first appearance order without duplicates");
    {
        const auto first = root.getChildFile("AudioBatch reveal one");
        const auto second = root.getChildFile("AudioBatch reveal two");
        const juce::Array<juce::File> files {
            first.getChildFile("b.wav"),
            second.getChildFile("c.wav"),
            first.getChildFile("a.wav"),
            first.getChildFile("b.wav"),
        };
        const auto folders = utils::groupByParentFolder(files, utils::MAXIMUM_REVEAL_FOLDERS);
        expectEquals(static_cast<int>(folders.groups.size()), 2);
        expectEquals(folders.skippedFolders, 0);
        if (folders.groups.size() == 2) {
            expect(folders.groups[0].first == first);
            expect(folders.groups[0].second == juce::Array {first.getChildFile("b.wav"), first.getChildFile("a.wav")});
            expect(folders.groups[1].first == second);
            expect(folders.groups[1].second == juce::Array {second.getChildFile("c.wav")});
        }
        expect(utils::groupByParentFolder({}, utils::MAXIMUM_REVEAL_FOLDERS).groups.empty());
    }

    beginTest("Folder grouping stops at the limit and counts the folders left out");
    {
        juce::Array<juce::File> files;
        for (int index = 0; index < 4; ++index) {
            const auto folder = root.getChildFile(utils::format("AudioBatch reveal limit {}", index));
            files.add(folder.getChildFile("a.wav"));
            files.add(folder.getChildFile("b.wav"));
        }
        files.add(root.getChildFile("AudioBatch reveal limit 0").getChildFile("c.wav"));
        const auto folders = utils::groupByParentFolder(files, 2);
        expectEquals(static_cast<int>(folders.groups.size()), 2);
        expectEquals(folders.skippedFolders, 2);
        if (folders.groups.size() == 2) {
            expectEquals(folders.groups[0].second.size(), 3);
            expectEquals(folders.groups[1].second.size(), 2);
        }
        expectEquals(utils::groupByParentFolder(files, 0).skippedFolders, 4);
        expectEquals(utils::MAXIMUM_REVEAL_FOLDERS, 10);
    }
}

/// Injects same-stat replacements before rendering and at each source destruction boundary.
void UtilsTests::runSourceSafetyTests()
{
    beginTest("A changed status time keeps the file version but blocks source replacement");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        expect(source.replaceWithText("original"));
        const utils::FileIdentity expectedSource(source);
        expect(changeStatusTime(source));
        expect(expectedSource.describes(source));
        expect(expectedSource.isSameVersion(utils::FileIdentity(source)));
        expect(!expectedSource.describes(output));
#if !JUCE_WINDOWS
        expect(!expectedSource.matches(source));
        const utils::OutputTemporaryFile temporary(output);
        expect(temporary.getFile().replaceWithText("rendered"));
        const auto result
            = utils::commitTemporaryOutput(temporary, source, output, false, expectedSource, [](const juce::File&) {
                  return false;
              });
        expect(!result.has_value());
        expect(!output.exists());
        expectEquals(source.loadFileAsString(), juce::String("original"));
#endif
    }

    beginTest("Source replacement preserving size and mtime is refused");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        expect(source.replaceWithText("original"));
        expect(output.replaceWithText("approved"));
        const utils::FileIdentity expectedSource(source);
        const auto modified = source.getLastModificationTime();
        const auto replacement = directory.getChildFile("replacement");
        expect(replacement.replaceWithText("external"));
        expect(replacement.setLastModificationTime(modified));
        expect(replacement.replaceFileIn(source));
        const utils::OutputTemporaryFile temporary(output);
        expect(temporary.getFile().replaceWithText("rendered"));
        const auto result
            = utils::commitTemporaryOutput(temporary, source, output, true, expectedSource, [](const juce::File&) {
                  return false;
              });
        expect(!result.has_value());
        expectEquals(source.loadFileAsString(), juce::String("external"));
        expectEquals(output.loadFileAsString(), juce::String("approved"));
    }

    beginTest("Source replacements at commit boundaries are never adopted or disposed");
    for (const auto& [inPlace, stage] :
         {std::pair {true, "before_publish"}, {false, "before_publish"}, {false, "before_dispose"}})
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = inPlace ? source : directory.getChildFile("song.aif");
        expect(source.replaceWithText("original"));
        if (!inPlace) {
            expect(output.replaceWithText("approved"));
        }
        const utils::FileIdentity expectedSource(source);
        const utils::OutputTemporaryFile temporary(output);
        expect(temporary.getFile().replaceWithText("rendered"));
        bool disposed = false;
        const auto result = utils::commitTemporaryOutput(
            temporary,
            source,
            output,
            true,
            expectedSource,
            [&](const juce::File&) {
                disposed = true;
                return false;
            },
            [&](const juce::String& current) {
                if (current == stage) {
                    const auto replacement = directory.getChildFile("replacement");
                    expect(replacement.replaceWithText("external"));
                    expect(replacement.replaceFileIn(source));
                }
            }
        );
        expect(!result.has_value());
        expect(result.error_or({}).contains("source file changed"));
        expect(!disposed);
        expectEquals(source.loadFileAsString(), juce::String("external"));
        if (!inPlace) {
            expectEquals(output.loadFileAsString(), juce::String("approved"));
        }
    }
}

/// Injects external directory mutations at publication, backup reservation, and rollback boundaries.
void UtilsTests::runOutputOwnershipTests()
{
    runSourceSafetyTests();
    runRecoveryPreservationTests();
    beginTest("Concurrent publication occupants survive either overwrite policy with recoverable rendered audio");
    for (const bool overwrite : {false, true}) {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        expect(source.replaceWithText("source"));
        if (overwrite) {
            expect(output.replaceWithText("approved"));
        }
        const utils::FileIdentity expectedSource(source);
        const utils::OutputTemporaryFile temporary(output);
        expect(temporary.getFile().replaceWithText("rendered"));
        const auto result = utils::commitTemporaryOutput(
            temporary,
            source,
            output,
            overwrite,
            expectedSource,
            [](const juce::File&) { return false; },
            [&](const juce::String& stage) {
                if (stage == "before_publish") {
                    expect(output.replaceWithText("external"));
                }
            }
        );
        expect(!result.has_value());
        expectEquals(output.loadFileAsString(), juce::String("external"));
        expectEquals(source.loadFileAsString(), juce::String("source"));
        expectEquals(directory.getChildFile("song (recovered).aif").loadFileAsString(), juce::String("rendered"));
        if (overwrite) {
            expectEquals(directory.getChildFile(".song.aif.backup").loadFileAsString(), juce::String("approved"));
        }
    }

    beginTest("Rollback keeps an external occupant and its owned backup");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        expect(source.replaceWithText("source"));
        expect(output.replaceWithText("approved"));
        const utils::FileIdentity expectedSource(source);
        const utils::OutputTemporaryFile temporary(output);
        expect(temporary.getFile().replaceWithText("rendered"));
        const auto result = utils::commitTemporaryOutput(
            temporary,
            source,
            output,
            true,
            expectedSource,
            [](const juce::File&) { return false; },
            [&](const juce::String& stage) {
                if (stage == "before_rollback") {
                    expect(output.replaceWithText("external"));
                }
            }
        );
        expect(!result.has_value());
        expectEquals(output.loadFileAsString(), juce::String("external"));
        expectEquals(source.loadFileAsString(), juce::String("source"));
        expectEquals(directory.getChildFile(".song.aif.backup").loadFileAsString(), juce::String("approved"));
        expectEquals(directory.getChildFile("song (recovered).aif").loadFileAsString(), juce::String("rendered"));
    }

    beginTest("Concurrent backup reservation does not overwrite the occupied backup");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        const auto backup = directory.getChildFile(".song.aif.backup");
        expect(source.replaceWithText("source"));
        expect(output.replaceWithText("approved"));
        const utils::FileIdentity expectedSource(source);
        const utils::OutputTemporaryFile temporary(output);
        expect(temporary.getFile().replaceWithText("rendered"));
        const auto result = utils::commitTemporaryOutput(
            temporary,
            source,
            output,
            true,
            expectedSource,
            [](const juce::File& file) { return file.deleteFile(); },
            [&](const juce::String& stage) {
                if (stage == "before_backup_claim" && !backup.exists()) {
                    expect(backup.replaceWithText("external"));
                }
            }
        );
        expect(result.has_value(), result.error_or({}));
        expectEquals(backup.loadFileAsString(), juce::String("external"));
    }

    beginTest("An output that another program replaces before the backup claim is kept without a backup");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        expect(source.replaceWithText("source"));
        expect(output.replaceWithText("approved"));
        const utils::OutputTemporaryFile temporary(output);
        expect(temporary.getFile().replaceWithText("rendered"));
        const auto result = utils::commitTemporaryOutput(
            temporary,
            source,
            output,
            true,
            utils::FileIdentity(source),
            [](const juce::File& file) { return file.deleteFile(); },
            [&](const juce::String& stage) {
                if (stage == "before_backup_claim") {
                    expect(output.replaceWithText("external audio"));
                }
            }
        );
        expect(!result.has_value());
        expectEquals(output.loadFileAsString(), juce::String("external audio"));
        expectEquals(source.loadFileAsString(), juce::String("source"));
        expect(!directory.getChildFile(".song.aif.backup").exists());
    }

#if JUCE_WINDOWS
    beginTest("An output that cannot be removed fails without leaving a backup of it");
    for (const bool locked : {false, true}) {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        expect(source.replaceWithText("source"));
        expect(output.replaceWithText("approved"));
        {
            // The C runtime opens files without sharing them for deletion, as many players do.
            std::ifstream lock;
            if (locked) {
                lock.open(output.getFullPathName().toWideCharPointer());
                expect(lock.is_open());
            } else {
                expect(output.setReadOnly(true));
            }
            const utils::OutputTemporaryFile temporary(output);
            expect(temporary.getFile().replaceWithText("rendered"));
            const auto result = utils::commitTemporaryOutput(
                temporary, source, output, true, utils::FileIdentity(source), [](const juce::File& file) {
                    return file.deleteFile();
                }
            );
            expect(!result.has_value());
            expect(result.error_or({}).contains("existing output"), result.error_or({}));
            expect(locked || !output.hasWriteAccess(), "the output keeps its read-only attribute");
        }
        juce::StringArray remaining;
        for (const auto& file : source.getParentDirectory().findChildFiles(juce::File::findFiles, false)) {
            remaining.add(file.getFileName());
        }
        remaining.sort(false);
        expect(remaining == juce::StringArray({"song.aif", "song.wav"}), remaining.joinIntoString(", "));
        expect(output.setReadOnly(false));
        expectEquals(output.loadFileAsString(), juce::String("approved"));
        expectEquals(source.loadFileAsString(), juce::String("source"));
    }
#endif

    beginTest("A folder without hard links fails a conversion before rendering and keeps nothing");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        expect(source.replaceWithText("source"));
        const auto fileNames = [&source] {
            juce::StringArray names;
            for (const auto& file : source.getParentDirectory().findChildFiles(juce::File::findFiles, false)) {
                names.add(file.getFileName());
            }
            return names;
        };
        int attempts = 0;
        const auto refused
            = utils::checkHardLinkSupport(source, output, [&attempts](const juce::File&, const juce::File&) {
                  ++attempts;
                  return false;
              });
        expectEquals(attempts, 1);
        expectEquals(
            refused.error_or({}),
            juce::String(
                "The output folder does not support hard links, which converting a file requires. "
                "The original file was left unchanged."
            )
        );
        expect(fileNames() == juce::StringArray({"song.wav"}), fileNames().joinIntoString(", "));

        // A real folder passes without leaving its probe behind.
        expect(utils::checkHardLinkSupport(source, output).has_value());
        expect(fileNames() == juce::StringArray({"song.wav"}), fileNames().joinIntoString(", "));

        // Workers that convert files of one folder at the same time each link a name of their own.
        juce::StringArray probes;
        juce::StringArray links;
        const auto record = [&probes, &links](const juce::File& original, const juce::File& link) {
            probes.add(original.getFileName());
            links.add(link.getFileName());
            return true;
        };
        expect(utils::checkHardLinkSupport(source, output, record).has_value());
        expect(utils::checkHardLinkSupport(source, output, record).has_value());
        expectEquals(links.size(), 2);
        expect(links[0] != links[1], links.joinIntoString(", "));
        expectEquals(links[0], probes[0] + ".link");
        expectEquals(links[1], probes[1] + ".link");

        // A source rewritten in place is replaced without a link, so nothing is probed.
        expect(utils::checkHardLinkSupport(output, output, [&attempts](const juce::File&, const juce::File&) {
                   ++attempts;
                   return false;
               }).has_value());
        expectEquals(attempts, 1);
    }

#if JUCE_WINDOWS
    beginTest("A source that cannot be replaced in place keeps no recovered copy");
    for (const bool locked : {false, true}) {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.aif");
        expect(source.replaceWithText("original"));
        const juce::String expectedError(
            "Could not replace the original file with the new audio. The original file was left unchanged."
        );
        {
            // The C runtime opens files without sharing them for deletion, as many players do.
            std::ifstream lock;
            if (locked) {
                lock.open(source.getFullPathName().toWideCharPointer());
                expect(lock.is_open());
            } else {
                expect(source.setReadOnly(true));
            }
            expectEquals(utils::checkSourceReplaceable(source).error_or({}), expectedError);
            const utils::OutputTemporaryFile temporary(source);
            expect(temporary.getFile().replaceWithText("rendered"));
            const auto result = utils::commitTemporaryOutput(
                temporary, source, source, false, utils::FileIdentity(source), [](const juce::File& file) {
                    return file.deleteFile();
                }
            );
            expectEquals(result.error_or({}), expectedError);
        }
        juce::StringArray remaining;
        for (const auto& file : source.getParentDirectory().findChildFiles(juce::File::findFiles, false)) {
            remaining.add(file.getFileName());
        }
        expect(remaining == juce::StringArray({"song.aif"}), remaining.joinIntoString(", "));
        expect(source.setReadOnly(false));
        expect(utils::checkSourceReplaceable(source).has_value());
        expectEquals(source.loadFileAsString(), juce::String("original"));
    }
#endif
}

/// Forces recovery filesystem failures and exhausted names without deleting completed audio.
void UtilsTests::runRecoveryPreservationTests()
{
    beginTest("Recovery filesystem failures retain the temporary file at its actual path");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("missing/song.aif");
        expect(source.replaceWithText("source"));
        juce::File retained;
        {
            const utils::OutputTemporaryFile temporary(directory.getChildFile("render.aif"));
            retained = temporary.getFile();
            expect(retained.replaceWithText("rendered"));
            const auto result = utils::commitTemporaryOutput(
                temporary, source, output, false, utils::FileIdentity(source), [](const juce::File&) { return false; }
            );
            expect(result.error_or({}).contains(retained.getFullPathName()));
        }
        expectEquals(retained.loadFileAsString(), juce::String("rendered"));
    }

    beginTest("Recovery name exhaustion retains the actual temporary path after its owner is destroyed");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.wav");
        const auto output = directory.getChildFile("song.aif");
        expect(source.replaceWithText("source"));
        for (int index = 1; index <= 1000; ++index) {
            const auto suffix = index == 1 ? juce::String() : juce::String(index);
            expect(directory.getChildFile("song (recovered)" + suffix + ".aif").replaceWithText("occupied"));
        }
        juce::File retained;
        {
            const utils::OutputTemporaryFile temporary(output);
            retained = temporary.getFile();
            expect(retained.replaceWithText("rendered"));
            const auto result = utils::commitTemporaryOutput(
                temporary,
                source,
                output,
                false,
                utils::FileIdentity(source),
                [](const juce::File&) { return false; },
                [&](const juce::String& stage) {
                    if (stage == "before_publish") {
                        expect(output.replaceWithText("external"));
                    }
                }
            );
            expect(result.error_or({}).contains(retained.getFullPathName()));
        }
        expectEquals(retained.loadFileAsString(), juce::String("rendered"));
    }
}

/// Checks that written audio is validated against the expected channel count, sample rate, and length.
void UtilsTests::runWrittenAudioValidationTests(const juce::File& root)
{
    beginTest("Written audio is validated against the expected layout and length");
    auto& formatManager = utils::threadLocalFormatManager();
    const auto fixture = fixtureFile("sine_stereo_44100_16.wav");
    const std::unique_ptr<juce::AudioFormatReader> reader(formatManager.createReaderFor(fixture));
    expect(reader != nullptr, "the WAV fixture must be readable");
    if (reader == nullptr) {
        return;
    }
    const auto length = reader->lengthInSamples;

    const auto validationError
        = [&formatManager](
              const juce::File& file, const int channels, const double sampleRate, const juce::int64 samples
          ) { return utils::validateWrittenAudio(formatManager, file, channels, sampleRate, samples).error_or({}); };

    expect(utils::validateWrittenAudio(formatManager, fixture, 2, 44'100.0, length).has_value());
    expect(validationError(fixture, 1, 44'100.0, length).contains("channels"));
    expect(validationError(fixture, 2, 48'000.0, length).contains("sample rate"));
    expect(validationError(fixture, 2, 44'100.0, length + 1).contains("samples"));
    expect(validationError(root.getChildFile("missing.aif"), 2, 44'100.0, length).contains("cannot be read"));
}

/// Checks in a helper process that the message loop of a console app dispatches messages until it is stopped.
/// Stopping the loop ends it for good, and running it dispatches every queued message,
/// so the check leaves the loop of the tests alone, whatever runs before or after it.
/// The CLI plugin scan worker relies on this loop to receive its scan requests.
void UtilsTests::runMessageLoopTest()
{
    beginTest("The message loop of a console app dispatches messages until it is stopped");
    juce::ChildProcess helper;
    expect(startHelperProcess(helper, juce::StringArray(MESSAGE_LOOP_HELPER_ARGUMENT)));
    const auto finished = helper.waitForProcessToFinish(30'000);
    expect(finished, "the message loop helper did not finish");
    if (!finished) {
        helper.kill();
    }
    expectEquals(static_cast<int>(helper.getExitCode()), 0);
}

/// Checks that the null test also compares the sample rate, the bit depth, and the sample type,
/// using WAV copies of a 16-bit tone that hold exactly the same 16-bit sample values.
void UtilsTests::runNullTestFormatTests()
{
    beginTest("The null test requires the same sample rate, bit depth, and sample type to cancel");
    const TemporaryDirectory directory;
    const auto source = fixtureFile("sine_stereo_44100_16.wav");
    const auto sameFormat = directory.getChildFile("same.wav");
    const auto deeper = directory.getChildFile("deeper.wav");
    const auto floating = directory.getChildFile("floating.wav");
    const auto relabelled = directory.getChildFile("relabelled.wav");
    using SampleFormat = juce::AudioFormatWriterOptions::SampleFormat;
    expect(writeWavCopy(source, sameFormat, 44'100.0, 16, SampleFormat::integral));
    expect(writeWavCopy(source, deeper, 44'100.0, 24, SampleFormat::integral));
    expect(writeWavCopy(source, floating, 44'100.0, 32, SampleFormat::floatingPoint));
    expect(writeWavCopy(source, relabelled, 48'000.0, 16, SampleFormat::integral));

    const auto same = nullTestFiles(source, sameFormat);
    expect(same.cancels(), same.describe());

    for (const auto& copy : {deeper, floating, relabelled}) {
        const auto result = nullTestFiles(source, copy);
        expect(result.readable, copy.getFileName());
        expectEquals(result.differingSamples, juce::int64 {0}, copy.getFileName());
        expect(!result.expectedFormat.matches(result.actualFormat), copy.getFileName());
        expect(!result.cancels(), copy.getFileName());
    }

    const auto floatingResult = nullTestFiles(source, floating);
    expect(floatingResult.actualFormat.floatingPoint);
    expect(floatingResult.describe().contains("32-bit float"), floatingResult.describe());
    expectEquals(nullTestFiles(source, deeper).actualFormat.bitsPerSample, 24);
    expectWithinAbsoluteError(nullTestFiles(source, relabelled).actualFormat.sampleRate, 48'000.0, 0.001);
}

/// Checks that MP3 files decode with the timing and length of the audio that was encoded.
void UtilsTests::runMp3TimingTests()
{
    beginTest("MP3 files decode with the start and length of the encoded audio");
    {
        const auto click = fixtureFile("click_mono_44100_320k.mp3");
        const auto reader = utils::createAudioReader(click);
        expect(reader != nullptr);
        if (reader != nullptr) {
            expectEquals(reader->getFormatName(), juce::String("MP3 file"));
            expectEquals(reader->lengthInSamples, CLICK_FIXTURE_LENGTH);
        }
        expectEquals(peakSamplePosition(click), CLICK_FIXTURE_POSITION);

        for (const auto* fixtureName :
             {"sine_stereo_44100_320k.mp3", "sine_joint_stereo_44100_192k.mp3", "sine_mono_44100_128k.mp3"})
        {
            const auto sine = utils::createAudioReader(fixtureFile(fixtureName));
            expect(sine != nullptr && sine->lengthInSamples == 44'100, fixtureName);
        }

        const auto noXing = utils::createAudioReader(fixtureFile("sine_stereo_44100_192k_no_xing.mp3"));
        expect(noXing != nullptr && noXing->lengthInSamples == NO_XING_FIXTURE_LENGTH);
    }

#if JUCE_MAC
    beginTest("AAC files decode without the priming and padding recorded in the MP4 edit list");
    {
        const auto aac = utils::createAudioReader(fixtureFile("sine_stereo_44100_aac.m4a"));
        expect(aac != nullptr && aac->lengthInSamples == 44'100);
        if (aac != nullptr) {
            expectEquals(analysis::resolveSourceBitsPerSample(*aac, fixtureFile("sine_stereo_44100_aac.m4a")), 16);
        }
    }
#endif
}

/// Checks moving to the trash and the backups of originals, without touching the system trash.
void UtilsTests::runDisposalTests()
{
    beginTest("Background runner publishes with the run id only while the run is current");
    {
        BackgroundRunner backgroundRunner(1, 1000);
        RunCallback<int, int> callback;
        std::vector<std::pair<int, int>> calls;
        callback.set([&calls](const int value, const int runId) { calls.emplace_back(value, runId); });

        const auto runId = backgroundRunner.getCurrentRunId();
        const auto isCancelled = backgroundRunner.makeCancellationCheck(runId);
        backgroundRunner.publish(callback, runId, 7);
        expect(!isCancelled());

        backgroundRunner.cancel();
        backgroundRunner.publish(callback, runId, 8);
        expect(isCancelled());
        expect(!backgroundRunner.isCurrent(runId));

        callback.set({});
        backgroundRunner.publish(callback, backgroundRunner.getCurrentRunId(), 9);

        expectEquals(static_cast<int>(calls.size()), 1);
        expect(calls.front() == std::pair(7, runId));
    }

    beginTest("Cancelling a background run waits for its running job to finish");
    {
        BackgroundRunner backgroundRunner(1, 5000);
        std::atomic<bool> started {false};
        std::atomic<bool> finished {false};
        backgroundRunner.addJob([&started, &finished] {
            started = true;
            juce::Thread::sleep(50);
            finished = true;
        });
        while (!started.load()) {
            juce::Thread::yield();
        }
        backgroundRunner.cancelAndWait();
        expect(finished.load());
        backgroundRunner.waitForAllJobs();
    }

    beginTest("Moving a missing file to the trash reports it as already missing");
    {
        const TemporaryDirectory directory;
        const auto missing = directory.getChildFile("missing.aif");
        expect(utils::moveToTrash(missing) == utils::TrashResult::alreadyMissing);
        expect(utils::trashFile(missing));
    }

#if JUCE_WINDOWS
    // Only on CI, so local test runs leave the developer's recycle bin alone.
    if (juce::SystemStats::getEnvironmentVariable("CI", {}).isNotEmpty()) {
        beginTest("Moving a file to the recycle bin removes it from its folder");
        {
            const TemporaryDirectory directory;
            const auto file = directory.getChildFile("recycled.aif");
            expect(file.replaceWithText("recycled"));
            expect(utils::moveToTrash(file) == utils::TrashResult::moved);
            expect(!file.exists());
        }
    }
#endif

    beginTest("Concurrent backups of files with the same name each dispose of their own copy");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("song.aif");
        expect(source.replaceWithText("original"));
        constexpr int workerCount {4};
        constexpr int backupsPerWorker {10};
        std::atomic<int> failedBackups {0};
        std::atomic<int> foreignCopies {0};

        const auto backUp = [&] {
            for (int backup = 0; backup < backupsPerWorker; ++backup) {
                const auto disposed = utils::disposeOfCopy(source, [&](const juce::File& copy) {
                    if (copy.loadFileAsString() != "original") {
                        ++foreignCopies;
                    }
                    return copy.deleteFile();
                });

                if (!disposed) {
                    ++failedBackups;
                }
            }
        };

        {
            std::vector<std::jthread> workers;
            workers.reserve(workerCount);

            for (int worker = 0; worker < workerCount; ++worker) {
                workers.emplace_back(backUp);
            }
        }

        expectEquals(failedBackups.load(), 0);
        expectEquals(foreignCopies.load(), 0);
        expectEquals(source.loadFileAsString(), juce::String("original"));
    }
}

std::unique_ptr<juce::UnitTest> createUtilsTests()
{
    return std::make_unique<UtilsTests>();
}
}  // namespace audiobatch::tests
