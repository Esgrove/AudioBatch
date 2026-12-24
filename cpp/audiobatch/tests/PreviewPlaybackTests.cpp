/// Device-free regression tests for the live preview renderer and the plugin chain it plays through.
/// Synthetic processors expose latency, gain edits, ordering, EOF tails, and invalid output,
/// and chains of plugins that are not installed check the slot latency totals and the slot ids.
/// Slots also keep the position of their editor window, which reopens on a connected display.
/// The preview player, its output device, and its preferences have their own suite in PreviewPlayerTests.cpp.

#include "analysis/AudioAnalysisTypes.h"
#include "gui/LiveChain.h"
#include "gui/LiveSlot.h"
#include "plugins/PluginChainPreparation.h"
#include "plugins/PluginLibrary.h"
#include "plugins/PluginPreviewSource.h"
#include "TestHelpers.h"
#include "TestSuites.h"
#include "utils/CallbackAccess.h"
#include "utils/GuiUtils.h"

#include <algorithm>
#include <cstring>
#include <limits>
#include <memory>
#include <span>
#include <utility>
#include <vector>

namespace audiobatch::tests
{
namespace
{
constexpr double PREVIEW_TEST_RATE {8000.0};
constexpr int PREVIEW_TEST_BLOCK_SIZE {64};

/// Editable behavior shared by the test processor and its simulated editor.
struct PreviewTestSettings {
    bool invalid {false};
    double reportedTail {-1.0};
    float gain {1.0f};
    float offset {0.0f};
    int delay {0};
    int echo {0};
};

/// Small mutable effect whose editor-equivalent gain field is read directly by the renderer.
class PreviewTestPlugin final : public juce::AudioPluginInstance
{
public:
    /// Uses stereo buses so the same processor can exercise mono duplication and stereo output.
    PreviewTestPlugin() :
        juce::AudioPluginInstance(
            BusesProperties()
                .withInput("Input", juce::AudioChannelSet::stereo())
                .withOutput("Output", juce::AudioChannelSet::stereo())
        )
    {}

    /// Provides editor-equivalent access without replacing the running processor.
    PreviewTestSettings& getSettings()
    {
        return settings;
    }

    /// Names the processor for error diagnostics.
    const juce::String getName() const override
    {
        return "Preview test effect";
    }

    /// Does not name the program.
    const juce::String getProgramName(int /*index*/) override
    {
        return {};
    }

    /// Does not receive MIDI.
    bool acceptsMidi() const override
    {
        return false;
    }

    /// Needs no native editor in device-free tests.
    bool hasEditor() const override
    {
        return false;
    }

    /// Does not produce MIDI.
    bool producesMidi() const override
    {
        return false;
    }

    /// Reports the echo or an explicitly overridden synthetic tail.
    double getTailLengthSeconds() const override
    {
        return settings.reportedTail >= 0.0 ? settings.reportedTail : settings.echo / rate;
    }

    /// Always uses that program.
    int getCurrentProgram() override
    {
        return 0;
    }

    /// Has a single program.
    int getNumPrograms() override
    {
        return 1;
    }

    /// Ignores program renaming.
    void changeProgramName(int /*index*/, const juce::String& /*name*/) override {}

    /// Describes the test effect without relying on a plugin installation.
    void fillInPluginDescription(juce::PluginDescription& description) const override
    {
        description.name = getName();
    }

    /// Serializes the current editable gain for state-retention checks.
    void getStateInformation(juce::MemoryBlock& state) override
    {
        state.replaceAll(&settings.gain, sizeof(settings.gain));
    }

    /// Allocates delay history before rendering and reports the configured latency.
    void prepareToPlay(const double sampleRate, int /*maximumExpectedSamplesPerBlock*/) override
    {
        rate = sampleRate;
        setLatencySamples(settings.delay);
        history.setSize(2, settings.delay + settings.echo + 1);
        reset();
    }

    /// Delays input and optionally adds an echo, then applies editable gain and offset.
    void processBlock(juce::AudioBuffer<float>& buffer, juce::MidiBuffer& /*midiMessages*/) override
    {
        for (int sample = 0; sample < buffer.getNumSamples(); ++sample) {
            for (int channel = 0; channel < 2; ++channel) {
                history.setSample(channel, historyPosition, buffer.getSample(channel, sample));
                const auto delayed
                    = (historyPosition + history.getNumSamples() - settings.delay) % history.getNumSamples();
                float output = history.getSample(channel, delayed);
                if (settings.echo > 0) {
                    const auto echoed = (historyPosition + history.getNumSamples() - settings.delay - settings.echo)
                        % history.getNumSamples();
                    output += 0.5f * history.getSample(channel, echoed);
                }
                buffer.setSample(
                    channel,
                    sample,
                    settings.invalid ? std::numeric_limits<float>::quiet_NaN()
                                     : output * settings.gain + settings.offset
                );
            }
            historyPosition = (historyPosition + 1) % history.getNumSamples();
        }
    }

    /// Owns no external resources.
    void releaseResources() override {}

    /// Erases all delayed input without changing gain, as a seek must do.
    void reset() override
    {
        history.clear();
        historyPosition = 0;
    }

    /// Ignores program selection.
    void setCurrentProgram(int /*index*/) override {}

    /// Restores a correctly sized saved gain.
    void setStateInformation(const void* data, const int size) override
    {
        if (std::cmp_equal(size, sizeof(settings.gain))) {
            std::memcpy(&settings.gain, data, sizeof(settings.gain));
        }
    }

private:
    /// Supplies no editor.
    juce::AudioProcessorEditor* createEditor() override
    {
        return nullptr;
    }

    juce::AudioBuffer<float> history;
    PreviewTestSettings settings;
    double rate {PREVIEW_TEST_RATE};
    int historyPosition {0};
};

/// Stores the application settings of a test in the given temporary directory, so the user's settings stay untouched.
void useTemporarySettings(juce::ApplicationProperties& properties, const TemporaryDirectory& temporary)
{
    juce::PropertiesFile::Options options;
    options.applicationName = "PreviewChainTests";
    options.filenameSuffix = ".xml";
    options.folderName = temporary.getChildFile("properties").getFullPathName();
    options.osxLibrarySubFolder = "Application Support";
    options.storageFormat = juce::PropertiesFile::storeAsXML;
    properties.setStorageParameters(options);
}

/// Stores a chain of disabled slots for plugins that are not installed, one slot per name, each with the given state.
void storeUnavailableChain(
    juce::PropertiesFile& settings,
    const juce::StringArray& pluginNames,
    const juce::MemoryBlock& savedState
)
{
    juce::XmlElement chainXml("PLUGIN_CHAIN");
    for (const auto& name : pluginNames) {
        juce::PluginDescription description;
        description.name = name;
        description.pluginFormatName = "Unavailable test format";
        description.fileOrIdentifier = "not-installed";
        auto* slotXml = chainXml.createNewChildElement("SLOT");
        slotXml->setAttribute("enabled", 0);
        slotXml->setAttribute("state", juce::Base64::toBase64(savedState.getData(), savedState.getSize()));
        slotXml->addChildElement(description.createXml().release());
    }
    settings.setValue("pluginChain", chainXml.toString());
}

/// Collects callback output until the renderer finishes, including any trailing zero padding in the final callback.
std::vector<float> renderPreview(PluginPreviewSource& source, const int blockSize = PREVIEW_TEST_BLOCK_SIZE)
{
    std::vector<float> samples;
    juce::AudioBuffer<float> output(2, blockSize);
    constexpr int maximumTestBlocks = 1000;
    for (int block = 0; block < maximumTestBlocks && source.isPlaying(); ++block) {
        source.getNextAudioBlock({&output, 0, blockSize});
        const std::span blockSamples(output.getReadPointer(0), static_cast<std::size_t>(blockSize));
        samples.insert(samples.end(), blockSamples.begin(), blockSamples.end());
    }
    return samples;
}

/// Builds preparation data from already prepared in-process processors.
plugin_processing::ChainPreparation previewPreparation(const std::vector<juce::AudioPluginInstance*>& plugins)
{
    plugin_processing::ChainPreparation result;
    result.processChannelCount = 2;
    for (const auto* plugin : plugins) {
        result.latencySamples += plugin->getLatencySamples();
        result.tailSamples += plugin_processing::getPluginTailSamples(*plugin, PREVIEW_TEST_RATE);
    }
    return result;
}
}  // namespace

/// Covers the actual live rendering and preference policy, not GUI rendering or screenshots.
class PreviewPlaybackTests final : public juce::UnitTest
{
public:
    /// Registers a lightweight suite with the existing factory-driven runner.
    PreviewPlaybackTests() : juce::UnitTest("Preview playback", "AudioBatch") {}

    void runTest() override;

private:
    void testCursor();
    void testEditorPositions();
    void testGainAndEdits();
    void testInvalidOutput();
    void testLatency();
    void testLatencyFormattingAndTailLimit();

    void testResampling();
    void testSlotIds();
    void testStopRampAndTailUpdates();
    void testTailAndReset();
    void testUnavailableSlotLatency();
};

/// Runs device-independent signal and persistence checks.
void PreviewPlaybackTests::runTest()
{
    testLatency();
    testCursor();
    testGainAndEdits();
    testTailAndReset();
    testStopRampAndTailUpdates();
    testInvalidOutput();
    testResampling();
    testLatencyFormattingAndTailLimit();
    testUnavailableSlotLatency();
    testSlotIds();
    testEditorPositions();
}

/// Holds the audible clock while the chain delays the file, at latencies that are no multiple of the block size.
/// The delay is silent priming with compensation, and part of the output without it.
/// The Rust `swaps_and_compensation_changes_rebuffer_from_the_audible_cursor` test expects the same waiting playhead.
void PreviewPlaybackTests::testCursor()
{
    beginTest("The cursor waits for the latency of the chain with and without compensation");
    for (const bool compensate : {false, true}) {
        juce::AudioBuffer<float> audio(2, 512);
        audio.clear();
        juce::MemoryAudioSource input(audio, false);
        PreviewTestPlugin plugin;
        plugin.getSettings().delay = 131;
        plugin.prepareToPlay(PREVIEW_TEST_RATE, PREVIEW_TEST_BLOCK_SIZE);
        PluginPreviewSource source;
        source.setInput(&input, 512.0 / PREVIEW_TEST_RATE, 2);
        source.setChain({&plugin}, previewPreparation({&plugin}), true, compensate);
        source.prepareToPlay(PREVIEW_TEST_BLOCK_SIZE, PREVIEW_TEST_RATE);
        source.start();
        juce::AudioBuffer<float> output(2, PREVIEW_TEST_BLOCK_SIZE);
        source.getNextAudioBlock({&output, 0, PREVIEW_TEST_BLOCK_SIZE});
        source.getNextAudioBlock({&output, 0, PREVIEW_TEST_BLOCK_SIZE});
        expectWithinAbsoluteError(source.getCurrentPosition(), 0.0, 0.000001);
        source.getNextAudioBlock({&output, 0, PREVIEW_TEST_BLOCK_SIZE});
        expectWithinAbsoluteError(source.getCurrentPosition(), 61.0 / PREVIEW_TEST_RATE, 0.000001);

        // A seek starts the wait again from its target.
        input.setNextReadPosition(100);
        source.setPosition(100.0 / PREVIEW_TEST_RATE);
        source.start();
        source.getNextAudioBlock({&output, 0, PREVIEW_TEST_BLOCK_SIZE});
        source.getNextAudioBlock({&output, 0, PREVIEW_TEST_BLOCK_SIZE});
        expectWithinAbsoluteError(source.getCurrentPosition(), 100.0 / PREVIEW_TEST_RATE, 0.000001);
        source.getNextAudioBlock({&output, 0, PREVIEW_TEST_BLOCK_SIZE});
        expectWithinAbsoluteError(source.getCurrentPosition(), 161.0 / PREVIEW_TEST_RATE, 0.000001);
        source.stop();
        expect(!source.isPlaying());
    }
}

/// Stops bad output before non-finite values can reach the device.
void PreviewPlaybackTests::testInvalidOutput()
{
    beginTest("Non-finite output is an explicit stopped failure");
    juce::AudioBuffer<float> audio(2, 256);
    audio.clear();
    juce::MemoryAudioSource input(audio, false);
    PreviewTestPlugin plugin;
    plugin.getSettings().invalid = true;
    plugin.prepareToPlay(PREVIEW_TEST_RATE, PREVIEW_TEST_BLOCK_SIZE);
    PluginPreviewSource source;
    source.setInput(&input, 256.0 / PREVIEW_TEST_RATE, 2);
    source.setChain({&plugin}, previewPreparation({&plugin}), true, true);
    source.prepareToPlay(PREVIEW_TEST_BLOCK_SIZE, PREVIEW_TEST_RATE);
    source.start();
    juce::AudioBuffer<float> output(2, 64);
    source.getNextAudioBlock({&output, 0, 64});
    expect(source.hasFailed());
    expect(!source.isPlaying());
    expectEquals(output.getMagnitude(0, 64), 0.0f);
    expect(source.describeFailure().contains("plugin"), source.describeFailure());

    beginTest("Non-finite source audio is reported as such and never as a plugin failure");
    for (const bool wet : {false, true}) {
        for (const float invalidSample :
             {std::numeric_limits<float>::quiet_NaN(), std::numeric_limits<float>::infinity()})
        {
            audio.clear();
            audio.setSample(1, 100, invalidSample);
            input.setNextReadPosition(0);
            plugin.getSettings().invalid = false;
            source.setChain({&plugin}, previewPreparation({&plugin}), wet, true);
            source.setPosition(0.0);
            source.start();
            output.clear();
            source.getNextAudioBlock({&output, 0, 64});
            expect(source.isPlaying() && !source.hasFailed());
            source.getNextAudioBlock({&output, 0, 64});
            expect(source.hasFailed());
            expect(!source.isPlaying());
            expectEquals(output.getMagnitude(0, 64), 0.0f);
            expectEquals(source.describeFailure(), juce::String("Non-finite decoded sample"));
        }
    }

    beginTest("A plugin failure after a source failure names the plugin again");
    audio.clear();
    input.setNextReadPosition(0);
    plugin.getSettings().invalid = true;
    source.setPosition(0.0);
    source.start();
    source.getNextAudioBlock({&output, 0, 64});
    expect(source.hasFailed());
    expect(source.describeFailure().contains("plugin"), source.describeFailure());
}

/// Preserves the first and last source samples across zero, short, and multi-block latency.
void PreviewPlaybackTests::testLatency()
{
    beginTest("Compensation discards exactly the delay while preserving final source audio");
    for (const auto delay : {0, 5, 131, 511}) {
        for (const bool compensate : {false, true}) {
            juce::AudioBuffer<float> audio(2, 512);
            audio.clear();
            audio.setSample(0, 100, 0.5f);
            audio.setSample(0, 511, 0.25f);
            juce::MemoryAudioSource input(audio, false);
            PreviewTestPlugin plugin;
            plugin.getSettings().delay = delay;
            plugin.prepareToPlay(PREVIEW_TEST_RATE, PREVIEW_TEST_BLOCK_SIZE);
            PluginPreviewSource source;
            source.setInput(&input, 512.0 / PREVIEW_TEST_RATE, 2);
            source.setChain({&plugin}, previewPreparation({&plugin}), true, compensate);
            source.prepareToPlay(PREVIEW_TEST_BLOCK_SIZE, PREVIEW_TEST_RATE);
            source.start();
            const auto output = renderPreview(source);
            expect(!source.isPlaying());
            expect(!source.hasFailed());
            expect(output.size() >= 512 + static_cast<std::size_t>(delay));
            if (output.size() >= 512 + static_cast<std::size_t>(delay)) {
                expectWithinAbsoluteError(output[100 + static_cast<std::size_t>(delay)], 0.5f, 0.00001f);
                expectWithinAbsoluteError(output[511 + static_cast<std::size_t>(delay)], 0.25f, 0.00001f);
            }
            expectWithinAbsoluteError(source.getCurrentPosition(), 512.0 / PREVIEW_TEST_RATE, 0.000001);
            source.releaseResources();
        }
    }
}

/// Checks that input gain applies only in front of enabled plugins, serial ordering,
/// and direct mutable processor edits without a restart.
void PreviewPlaybackTests::testGainAndEdits()
{
    beginTest("Dry bypass and an empty chain ignore custom gain, and live parameter edits affect the next block");
    juce::AudioBuffer<float> audio(1, 1024);
    juce::FloatVectorOperations::fill(audio.getWritePointer(0), 0.5f, audio.getNumSamples());
    juce::MemoryAudioSource input(audio, false);
    PreviewTestPlugin first;
    PreviewTestPlugin second;
    first.getSettings().gain = 2.0f;
    first.getSettings().offset = 0.1f;
    second.getSettings().gain = 0.5f;
    second.getSettings().offset = 0.2f;
    first.prepareToPlay(PREVIEW_TEST_RATE, PREVIEW_TEST_BLOCK_SIZE);
    second.prepareToPlay(PREVIEW_TEST_RATE, PREVIEW_TEST_BLOCK_SIZE);
    PluginPreviewSource source;
    source.setInput(&input, 1024.0 / PREVIEW_TEST_RATE, 1);
    source.setChain({}, plugin_processing::ChainPreparation(), false, true);
    source.setInputGain(LinearGain {2.0f}, true);
    source.prepareToPlay(PREVIEW_TEST_BLOCK_SIZE, PREVIEW_TEST_RATE);
    source.start();
    juce::AudioBuffer<float> output(2, 128);
    source.getNextAudioBlock({&output, 0, 128});
    expectWithinAbsoluteError(output.getSample(0, 127), 0.5f, 0.00001f);
    source.stop();
    input.setNextReadPosition(0);
    source.setChain({&first, &second}, previewPreparation({&first, &second}), true, true);
    source.setPosition(0.0);
    source.start();
    source.getNextAudioBlock({&output, 0, 128});
    expectWithinAbsoluteError(output.getSample(0, 127), 1.25f, 0.00001f);
    expectWithinAbsoluteError(output.getSample(1, 127), 1.25f, 0.00001f);
    second.getSettings().gain = 0.25f;
    source.getNextAudioBlock({&output, 0, 128});
    expect(source.isPlaying());
    expectWithinAbsoluteError(output.getSample(0, 127), 0.725f, 0.00001f);
    source.stop();
    input.setNextReadPosition(0);
    source.setChain({}, plugin_processing::ChainPreparation(), true, true);
    source.setPosition(0.0);
    source.start();
    source.getNextAudioBlock({&output, 0, 128});
    expectWithinAbsoluteError(output.getSample(0, 127), 0.5f, 0.00001f);
}

/// Verifies exact display units and the existing finite/infinite tail limit without rendering a long tail.
void PreviewPlaybackTests::testLatencyFormattingAndTailLimit()
{
    beginTest("Latency uses processing-rate milliseconds and effect tails retain the batch bound");
    expectEquals(plugin_processing::formatPluginLatency(512, 48'000.0), juce::String("512 samples (10.67 ms)"));
    expectEquals(plugin_processing::formatPluginLatency(0, 44'100.0), juce::String("0 samples (0.00 ms)"));
    expectEquals(formatPluginPreviewRate(48'000.0, true), juce::String("Preview rate: 48000 Hz."));
    expectEquals(formatPluginPreviewRate(44'100.0, true), juce::String("Preview rate: 44100 Hz."));
    expectEquals(formatPluginPreviewRate(48'000.0, false), juce::String("No audio device. Inspection rate: 48000 Hz."));
    expectEquals(formatPluginPreviewRate(44'100.0, false), juce::String("No audio device. Inspection rate: 44100 Hz."));
    PreviewTestPlugin plugin;
    plugin.getSettings().reportedTail = std::numeric_limits<double>::infinity();
    expectEquals(plugin_processing::getPluginTailSamples(plugin, PREVIEW_TEST_RATE), juce::int64 {160'000});
    plugin.getSettings().reportedTail = 0.001;
    expectEquals(plugin_processing::getPluginTailSamples(plugin, PREVIEW_TEST_RATE), juce::int64 {8});
}

/// Drains the delayed final sample and echo, then clears effect history on a seek/restart.
void PreviewPlaybackTests::testTailAndReset()
{
    beginTest("EOF drains latency and the reported tail, and restarting clears the old tail");
    for (const bool compensate : {false, true}) {
        juce::AudioBuffer<float> audio(2, 256);
        audio.clear();
        audio.setSample(0, 255, 1.0f);
        juce::MemoryAudioSource input(audio, false);
        PreviewTestPlugin plugin;
        plugin.getSettings().delay = 17;
        plugin.getSettings().echo = 23;
        plugin.prepareToPlay(PREVIEW_TEST_RATE, PREVIEW_TEST_BLOCK_SIZE);
        PluginPreviewSource source;
        source.setInput(&input, 256.0 / PREVIEW_TEST_RATE, 2);
        source.setChain({&plugin}, previewPreparation({&plugin}), true, compensate);
        source.prepareToPlay(PREVIEW_TEST_BLOCK_SIZE, PREVIEW_TEST_RATE);
        source.start();
        const auto output = renderPreview(source, 37);
        expect(output.size() >= 296);
        if (output.size() >= 296) {
            expectWithinAbsoluteError(output[272], 1.0f, 0.00001f);
            expectWithinAbsoluteError(output[295], 0.5f, 0.00001f);
        }
        input.setNextReadPosition(0);
        source.setPosition(0.0);
        source.start();
        juce::AudioBuffer<float> fresh(2, 64);
        source.getNextAudioBlock({&fresh, 0, 64});
        expectWithinAbsoluteError(fresh.getMagnitude(0, 64), 0.0f, 0.00001f);
    }
}

/// Checks that slot ids follow their slots when the chain is reordered, and stop matching once a slot is removed.
void PreviewPlaybackTests::testSlotIds()
{
    beginTest("Slot ids follow their slots through moves and removals");
    const TemporaryDirectory temporary;
    juce::ApplicationProperties properties;
    useTemporarySettings(properties, temporary);
    storeUnavailableChain(*properties.getUserSettings(), {"First", "Second", "Third"}, {});
    utils::CallbackAccess renderingAccess;
    juce::AudioDeviceManager previewDeviceManager;
    PluginLibrary library(properties);
    LiveChain chain(library, properties, renderingAccess, previewDeviceManager);

    const auto slotIds = chain.getSlotIds();
    expectEquals(static_cast<int>(slotIds.size()), 3);
    if (slotIds.size() != 3) {
        return;
    }
    expect(slotIds[0] != slotIds[1] && slotIds[1] != slotIds[2] && slotIds[0] != slotIds[2]);

    chain.moveSlot(slotIds[0], 2);
    expect(chain.getSlotIds() == std::vector {slotIds[1], slotIds[2], slotIds[0]});
    expectEquals(chain.getSlotIndex(slotIds[0]).value_or(-1), 2);
    expectEquals(chain.getSlotDescription(slotIds[0]).name, juce::String("First"));

    chain.removeSlot(slotIds[2]);
    expect(!chain.getSlotIndex(slotIds[2]).has_value());
    expect(chain.getSlotDescription(slotIds[2]).name.isEmpty());
    expect(chain.getSlotIds() == std::vector {slotIds[1], slotIds[0]});

    chain.setSlotEnabled(slotIds[0], true);
    expect(chain.isSlotEnabled(slotIds[0]));
    expect(!chain.isSlotEnabled(slotIds[1]));

    // Acting on a removed slot changes nothing.
    chain.moveSlot(slotIds[2], 0);
    chain.removeSlot(slotIds[2]);
    expect(chain.getSlotIds() == std::vector {slotIds[1], slotIds[0]});
}

/// Checks that a slot's remembered editor position moves with the slot,
/// and that a window restored at a position off every display comes back on screen with its frame.
void PreviewPlaybackTests::testEditorPositions()
{
    beginTest("Editor window positions follow their slots and reopen on screen");
    LiveSlot slot;
    slot.editorPosition = juce::Point<int> {120, 80};
    LiveSlot moved(std::move(slot));
    expect(moved.editorPosition == juce::Point<int> {120, 80});
    LiveSlot assigned;
    assigned = std::move(moved);
    expect(assigned.editorPosition == juce::Point<int> {120, 80});

    const auto* display = juce::Desktop::getInstance().getDisplays().getPrimaryDisplay();
    if (display == nullptr) {
        return;
    }
    const juce::BorderSize<int> frame {30, 8, 8, 8};
    const juce::Rectangle<int> offscreen {
        static_cast<int>(display->userBounds.getRight()) + 5000,
        static_cast<int>(display->userBounds.getY()) - 5000,
        400,
        300
    };
    const auto restored = utils::boundsOnScreen(offscreen, frame);
    expect(std::ranges::any_of(juce::Desktop::getInstance().getDisplays().displays, [&](const auto& candidate) {
        return candidate.userBounds.contains(frame.addedTo(restored).toFloat());
    }));
    expectEquals(restored.getWidth(), 400);
    expectEquals(restored.getHeight(), 300);

    const auto inside = display->userBounds.getCentre().roundToInt().translated(-200, -150);
    const juce::Rectangle<int> visible {inside.x, inside.y, 400, 300};
    expect(utils::boundsOnScreen(visible, frame) == visible);
}

/// Allows live tail changes without a restart, while an explicit stop immediately cancels continuation intent.
void PreviewPlaybackTests::testStopRampAndTailUpdates()
{
    beginTest("Tail updates preserve the cursor, and user Stop fades without retaining playing intent");
    juce::AudioBuffer<float> audio(2, 256);
    juce::FloatVectorOperations::fill(audio.getWritePointer(0), 0.5f, 256);
    juce::FloatVectorOperations::fill(audio.getWritePointer(1), 0.5f, 256);
    juce::MemoryAudioSource input(audio, false);
    PreviewTestPlugin plugin;
    plugin.prepareToPlay(PREVIEW_TEST_RATE, 64);
    PluginPreviewSource source;
    source.setInput(&input, 256.0 / PREVIEW_TEST_RATE, 2);
    source.setChain({&plugin}, previewPreparation({&plugin}), true, true);
    source.prepareToPlay(64, PREVIEW_TEST_RATE);
    source.start();
    juce::AudioBuffer<float> output(2, 64);
    source.getNextAudioBlock({&output, 0, 64});
    const auto position = source.getCurrentPosition();
    source.setTailSamples(23);
    expectWithinAbsoluteError(source.getCurrentPosition(), position, 0.000001);
    expect(source.isPlaying());
    const auto tailOutput = renderPreview(source);
    expectEquals(static_cast<int>(tailOutput.size()), 256);
    if (tailOutput.size() >= 192) {
        expectWithinAbsoluteError(tailOutput[191], 0.5f, 0.00001f);
        expectEquals(tailOutput.back(), 0.0f);
    }
    input.setNextReadPosition(0);
    source.setPosition(0.0);
    source.start();
    source.getNextAudioBlock({&output, 0, 64});
    source.requestStop();
    expect(!source.isPlaying());
    source.getNextAudioBlock({&output, 0, 64});
    expectWithinAbsoluteError(output.getSample(0, 0), 0.5f, 0.00001f);
    expect(output.getSample(0, 63) < 0.01f);
    source.getNextAudioBlock({&output, 0, 64});
    expectEquals(output.getMagnitude(0, 64), 0.0f);

    beginTest("A user Stop that fades out across the end of the file is not a natural end");
    source.setTailSamples(0);
    input.setNextReadPosition(0);
    source.setPosition(0.0);
    source.start();
    for (int block = 0; block < 3; ++block) {
        source.getNextAudioBlock({&output, 0, 64});
    }
    source.getNextAudioBlock({&output, 0, 32});
    source.requestStop();
    source.getNextAudioBlock({&output, 0, 64});
    expect(!source.isPlaying() && !source.isStopping());
    expect(!source.takeEnded(), "a stop that reaches the end must not advance to the next file");
}

/// Exercises real JUCE resampling before device-rate processing, including final partial buffers.
void PreviewPlaybackTests::testResampling()
{
    beginTest("The audible duration remains in seconds when source and device rates differ");
    juce::AudioBuffer<float> audio(2, 441);
    audio.clear();
    juce::MemoryAudioSource input(audio, false);
    juce::ResamplingAudioSource resampler(&input, false, 2);
    resampler.setResamplingRatio(44'100.0 / 48'000.0);
    PluginPreviewSource source;
    source.setInput(&resampler, 0.01, 2);
    source.setChain({}, plugin_processing::ChainPreparation(), false, true);
    source.prepareToPlay(64, 48'000.0);
    source.start();
    const auto output = renderPreview(source, 37);
    expectEquals(static_cast<int>(output.size()), 481);
    expectWithinAbsoluteError(source.getCurrentPosition(), 0.01, 0.000001);
}

/// Exercises disabled-slot totals and failed loading through the real slot model without opening editors.
void PreviewPlaybackTests::testUnavailableSlotLatency()
{
    beginTest("Unavailable enabled slots cannot masquerade as zero latency or lose their saved state");
    const TemporaryDirectory temporary;
    juce::ApplicationProperties properties;
    useTemporarySettings(properties, temporary);
    auto* settings = properties.getUserSettings();
    expect(settings->getFile().isAChildOf(temporary.getChildFile("properties")));
    const juce::MemoryBlock savedState("saved plugin state", 18);
    storeUnavailableChain(*settings, {"Unavailable test effect"}, savedState);
    utils::CallbackAccess renderingAccess;
    juce::AudioDeviceManager previewDeviceManager;
    PluginLibrary library(properties);
    LiveChain chain(library, properties, renderingAccess, previewDeviceManager);
    expect(!chain.hasOpenPreviewDevice());
    expectEquals(chain.getNumSlots(), 1);
    const auto slotIds = chain.getSlotIds();
    const auto slotId = slotIds.empty() ? PluginSlotId {} : slotIds.front();
    expect(!chain.getSlotLatency(slotId).has_value());
    expect(chain.getTotalLatency().has_value());
    expectEquals(chain.getTotalLatency().value_or(-1), juce::int64 {0});
    const auto disabled = chain.preparePreview(44'100.0, 128, false, false);
    expect(disabled.instances.empty());
    expectWithinAbsoluteError(chain.getPreviewSampleRate(), 44'100.0, 0.001);
    chain.setSlotEnabled(slotId, true);
    expect(!chain.getTotalLatency().has_value());
    const auto unavailable = chain.preparePreview(44'100.0, 128);
    expect(unavailable.preparation.errorMessage.isNotEmpty());
    expect(unavailable.instances.empty());
    expect(!chain.getTotalLatency().has_value());
    const auto enabled = chain.getEnabledPlugins();
    expectEquals(static_cast<int>(enabled.size()), 1);
    if (!enabled.empty()) {
        expect(enabled.front().descriptorRef.state == savedState);
    }
    chain.clearChain();
    expectEquals(chain.getNumSlots(), 0);
    expectEquals(chain.getTotalLatency().value_or(-1), juce::int64 {0});
}

/// Creates the device-free live preview suite for explicit test registration.
std::unique_ptr<juce::UnitTest> createPreviewPlaybackTests()
{
    return std::make_unique<PreviewPlaybackTests>();
}
}  // namespace audiobatch::tests
