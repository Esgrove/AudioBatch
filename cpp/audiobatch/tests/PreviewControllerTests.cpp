/// Tests for PreviewController:
/// the transitions between an empty, released, and loaded preview, and which file each state keeps.

#include "analysis/AudioAnalysisTypes.h"
#include "gui/AudioPreviewPlayer.h"
#include "gui/PreviewController.h"
#include "TestHelpers.h"
#include "TestSuites.h"
#include "utils/FileUtils.h"

#include <cstdint>
#include <memory>
#include <variant>

namespace audiobatch::tests
{
/// Checks how loading, releasing, and clearing move the preview between its states.
class PreviewControllerTests final : public juce::UnitTest
{
public:
    PreviewControllerTests() : juce::UnitTest("Preview controller", "AudioBatch") {}

    /// Runs the preview state checks.
    void runTest() override
    {
        TestAudioDeviceState device;
        AudioPreviewPlayer player;
        installTestAudioDevice(player.getDeviceManager(), device);
        PreviewController preview(player, [](const utils::FileIdentity&, std::uint64_t) {});
        const auto file = fixtureFile("silence_stereo_44100_16.wav");

        beginTest("A new preview is empty");
        {
            expect(std::holds_alternative<NoPreview>(preview.getState()));
            expect(preview.getFile() == juce::File());
            expect(!preview.isWaveformLoadedFromCache());
        }

        beginTest("Loading a file keeps its identity and a fresh waveform flag");
        {
            expect(preview.load(file, false));
            const auto* loaded = std::get_if<LoadedPreview>(&preview.getState());
            expect(loaded != nullptr);
            expect(loaded != nullptr && loaded->identity.describes(file));
            expect(preview.getFile() == file);
            expect(!preview.needsReload(file));
            expect(player.hasLoadedSource());
            expect(!preview.isWaveformLoadedFromCache());
            preview.setWaveformLoadedFromCache(true);
            expect(preview.isWaveformLoadedFromCache());
        }

        beginTest("Releasing keeps the file selected but closes the player");
        {
            preview.release();
            expect(std::holds_alternative<ReleasedPreview>(preview.getState()));
            expect(preview.getFile() == file);
            expect(!player.hasLoadedSource());
            expect(preview.needsReload(file));
            expect(preview.load(file, false));
            expect(!preview.needsReload(file));
            preview.release();
            expect(!preview.isWaveformLoadedFromCache());
            expect(preview.getSeratoData() == nullptr);
            expect(!preview.adoptSeratoData(utils::FileIdentity(file), 1, nullptr));
        }

        beginTest("A file that fails to load stays selected as a released preview");
        {
            const auto missing = file.getSiblingFile("missing preview file.wav");
            expect(!preview.load(missing, false));
            expect(std::holds_alternative<ReleasedPreview>(preview.getState()));
            expect(preview.getFile() == missing);
            expect(!player.hasLoadedSource());
        }

        beginTest("A failed source is retried at the same path only after the file changes");
        {
            const TemporaryDirectory directory;
            const auto retry = directory.getChildFile("retry.wav");
            expect(retry.replaceWithText("not an audio source"));
            expect(!preview.load(retry, false));
            expect(preview.getFile() == retry);
            expect(!preview.needsReload(retry));
            preview.release();
            expect(!preview.needsReload(retry));
            expect(file.copyFileTo(retry));
            expect(preview.needsReload(retry));
            expect(preview.load(retry, false));
            expect(!preview.needsReload(retry));
        }

        beginTest("A file that cannot be decoded is reported once until it changes or another file is selected");
        {
            const TemporaryDirectory directory;
            const auto broken = directory.copyFixture("broken.wav");
            int errorCount = 0;
            player.setErrorCallback([&errorCount](const juce::String&) { ++errorCount; });
            // The main view loads the selected file whenever the controller asks for a reload:
            // on the selection change, on the refresh of the information panel that follows it,
            // and on every gain step.
            const auto showSelected = [&preview](const juce::File& selected) {
                if (preview.needsReload(selected)) {
                    const auto loaded = preview.load(selected, false);
                    juce::ignoreUnused(loaded);
                }
            };

            showSelected(broken);
            showSelected(broken);
            expectEquals(errorCount, 1);
            expect(std::holds_alternative<ReleasedPreview>(preview.getState()));
            expect(preview.getFile() == broken);
            expect(!player.hasLoadedSource());

            // A gain step refreshes the information panel of the same file.
            showSelected(broken);
            expectEquals(errorCount, 1);

            showSelected(file);
            expect(player.hasLoadedSource());
            expectEquals(errorCount, 1);
            showSelected(broken);
            showSelected(broken);
            expectEquals(errorCount, 2);

            expect(file.copyFileTo(broken));
            expect(preview.needsReload(broken));
            showSelected(broken);
            expectEquals(errorCount, 2);
            expect(player.hasLoadedSource());
            expect(preview.getFile() == broken);
            expect(!preview.needsReload(broken));
            player.setErrorCallback({});
        }

        beginTest("A file with more than two channels is reported once");
        {
            const auto multichannel = fixtureFile("sine_3ch_44100_16.aif");
            int errorCount = 0;
            player.setErrorCallback([&errorCount](const juce::String&) { ++errorCount; });
            for (int attempt = 0; attempt < 3; ++attempt) {
                if (preview.needsReload(multichannel)) {
                    expect(!preview.load(multichannel, false));
                }
            }
            expectEquals(errorCount, 1);
            expect(preview.getFile() == multichannel);
            expect(!player.hasLoadedSource());
            player.setErrorCallback({});
        }

        beginTest("Clearing forgets the file");
        {
            expect(preview.load(file, false));
            preview.clear();
            expect(std::holds_alternative<NoPreview>(preview.getState()));
            expect(preview.getFile() == juce::File());
            expect(!player.hasLoadedSource());
        }

        beginTest("Source histories require ready analysis and matching selected, loaded and on-disk identities");
        {
            const TemporaryDirectory directory;
            const auto selected = directory.copyFixture("silence_stereo_44100_16.wav", "selected.wav");
            expect(preview.load(selected, false));
            const utils::FileIdentity identity(selected);
            AudioAnalysisRecord record;
            record.file = selected;
            record.fullPath = identity.path;
            record.fileSize = identity.fileSize;
            record.modifiedTimeMs = identity.modifiedTimeMs;
            record.status = AudioAnalysisStatus::analyzed;
            expect(preview.canDisplayAnalysis(record));
            record.status = AudioAnalysisStatus::cached;
            expect(preview.canDisplayAnalysis(record));
            record.customGain = Decibels {-12.0f};
            expect(preview.canDisplayAnalysis(record));

            record.status = AudioAnalysisStatus::pending;
            expect(!preview.canDisplayAnalysis(record));
            record.status = AudioAnalysisStatus::failed;
            expect(!preview.canDisplayAnalysis(record));
            record.status = AudioAnalysisStatus::analyzed;
            ++record.fileSize;
            expect(!preview.canDisplayAnalysis(record));
            record.fileSize = identity.fileSize;
            ++record.modifiedTimeMs;
            expect(!preview.canDisplayAnalysis(record));
            record.modifiedTimeMs = identity.modifiedTimeMs;
            record.file = file;
            expect(!preview.canDisplayAnalysis(record));
            record.file = selected;
            record.fullPath = file.getFullPathName();
            expect(!preview.canDisplayAnalysis(record));
            record.fullPath = identity.path;

            expect(selected.setLastModificationTime(selected.getLastModificationTime() + juce::RelativeTime::hours(1)));
            expect(!preview.canDisplayAnalysis(record));
            expect(preview.needsReload(selected));
            record.modifiedTimeMs = selected.getLastModificationTime().toMilliseconds();
            expect(!preview.canDisplayAnalysis(record));
            expect(preview.load(selected, false));
            expect(preview.canDisplayAnalysis(record));
            preview.release();
            expect(!preview.canDisplayAnalysis(record));
            preview.clear();
            expect(!preview.canDisplayAnalysis(record));
        }

        beginTest("A changed status time alone keeps the loaded preview");
        {
            const TemporaryDirectory directory;
            const auto selected = directory.copyFixture("silence_stereo_44100_16.wav", "selected.wav");
            expect(preview.load(selected, false));
            preview.requestSeratoData();
            const utils::FileIdentity identity(selected);
            AudioAnalysisRecord record = AudioAnalysisRecord::fromFile(selected);
            record.status = AudioAnalysisStatus::analyzed;

            expect(changeStatusTime(selected));
            expect(!preview.needsReload(selected));
            expect(preview.canDisplayAnalysis(record));
            expect(preview.adoptSeratoData(utils::FileIdentity(selected), preview.getGeneration(), nullptr));
            expect(!preview.isSeratoDataOutdated(selected));
            expect(preview.adoptSeratoData(identity, preview.getGeneration(), nullptr));
            preview.clear();
        }

        beginTest("Artifact generations reject A to B to A and preserve the loaded transport");
        {
            expect(preview.load(file, false));
            preview.requestSeratoData();
            const auto firstGeneration = preview.getGeneration();
            const utils::FileIdentity identity(file);
            const auto another = fixtureFile("sine_stereo_44100_16.wav");
            expect(preview.load(another, false));
            expect(preview.load(file, false));
            preview.requestSeratoData();
            expect(preview.getGeneration() != firstGeneration);
            expect(!preview.adoptSeratoData(identity, firstGeneration, nullptr));
            player.setPosition(0.25);
            const auto position = player.getCurrentPosition();
            expect(preview.adoptSeratoData(identity, preview.getGeneration(), nullptr));
            expectWithinAbsoluteError(player.getCurrentPosition(), position, 1.0e-12);
            expect(player.hasLoadedSource());
        }

        preview.stop();
    }
};

std::unique_ptr<juce::UnitTest> createPreviewControllerTests()
{
    return std::make_unique<PreviewControllerTests>();
}
}  // namespace audiobatch::tests
