/// Tests the stereo scope tap of MSControlProcessor:
/// the queue carries exactly the stereo output while the tap is enabled and nothing otherwise,
/// a reopened tap or a new sample rate invalidates earlier frames, and the tap never changes the output.

#include "dsp/StripControls.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "tests/TestSignals.h"
#include <stop_token>

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cstddef>
#include <memory>
#include <span>
#include <string>
#include <thread>
#include <vector>

namespace esgrove::ms_control::test
{
namespace
{
/// Largest block the tests process.
constexpr int SCOPE_BLOCK {512};
/// Length of a render, beyond the linear-phase latency and short enough to fit in the queue.
constexpr int SCOPE_SAMPLES {12'000};
/// Block sizes of a render in equal blocks.
constexpr std::array EQUAL_BLOCKS {SCOPE_BLOCK};
/// Block sizes that a render in irregular blocks repeats, with an empty block and single samples.
constexpr std::array IRREGULAR_BLOCKS {1, 37, 0, 256, 511};

/// A supported main bus layout by its channel counts.
struct ScopeLayout final {
    /// Input channels.
    int inputs {2};
    /// Output channels.
    int outputs {2};
};

/// The layouts whose output reaches the scope.
constexpr std::array STEREO_LAYOUTS {ScopeLayout {.inputs = 2, .outputs = 2}, ScopeLayout {.inputs = 1, .outputs = 2}};
/// The layout without a Side.
constexpr ScopeLayout MONO_LAYOUT {.inputs = 1, .outputs = 1};

/// The frames popped from the scope queue.
struct ScopeFrames final {
    /// Stereo audio.
    juce::AudioBuffer<float> audio;
    /// Source epoch of each frame.
    std::vector<plugin_shared::AnalyzerEpoch> epochs;
};

/// Sets a parameter to a plain value, as a host would.
void setPlain(MSControlProcessor& processor, const juce::String& parameterId, const float value)
{
    auto* parameter = processor.getParameters().getParameter(parameterId);
    ASSERT_NE(parameter, nullptr) << parameterId;
    parameter->setValueNotifyingHost(parameter->convertTo0to1(value));
}

/// Creates a prepared processor with controls that change both Mid and Side.
std::unique_ptr<MSControlProcessor> makeProcessor(
    const ScopeLayout layout,
    const plugin_shared::PhaseMode mode = plugin_shared::PhaseMode::minimum
)
{
    auto processor = std::make_unique<MSControlProcessor>();
    juce::AudioProcessor::BusesLayout buses;
    buses.inputBuses.add(juce::AudioChannelSet::canonicalChannelSet(layout.inputs));
    buses.outputBuses.add(juce::AudioChannelSet::canonicalChannelSet(layout.outputs));
    EXPECT_TRUE(processor->setBusesLayout(buses));
    setPlain(*processor, PHASE_ID, static_cast<float>(mode));
    setPlain(*processor, MID_ID, -3.0F);
    setPlain(*processor, SIDE_ID, 2.0F);
    setPlain(*processor, PAN_ID, 25.0F);
    setPlain(*processor, bandMidParameterId(0), 1.5F);
    processor->prepareToPlay(TEST_SAMPLE_RATE, SCOPE_BLOCK);
    return processor;
}

/// Processes a buffer in place, repeating the given block sizes, bypassed by the host when asked.
void renderSplit(
    MSControlProcessor& processor,
    juce::AudioBuffer<float>& buffer,
    const std::span<const int> split,
    const bool hostBypassed = false
)
{
    juce::MidiBuffer midi;
    std::size_t index = 0;
    for (int start = 0; start < buffer.getNumSamples();) {
        const int length = std::min(split[index++ % split.size()], buffer.getNumSamples() - start);
        juce::AudioBuffer<float> block(buffer.getArrayOfWritePointers(), buffer.getNumChannels(), start, length);
        if (hostBypassed) {
            processor.processBlockBypassed(block, midi);
        } else {
            processor.processBlock(block, midi);
        }
        start += length;
    }
}

/// Renders the analytical signal and returns the output.
juce::AudioBuffer<float> renderSignal(MSControlProcessor& processor, const int samples = SCOPE_SAMPLES)
{
    auto buffer = analyticalBuffer(processor.getTotalNumOutputChannels(), samples);
    renderSplit(processor, buffer, EQUAL_BLOCKS);
    return buffer;
}

/// Pops every queued frame.
ScopeFrames popAll(MSControlProcessor& processor)
{
    constexpr auto capacity = static_cast<std::size_t>(plugin_shared::ANALYZER_FIFO_FRAMES);
    std::vector<float> left(capacity);
    std::vector<float> right(capacity);
    ScopeFrames frames {.audio = {}, .epochs = std::vector<plugin_shared::AnalyzerEpoch>(capacity)};
    const int count = processor.getScopeFifo().pop(left, right, frames.epochs);
    frames.audio.setSize(2, count);
    frames.audio.copyFrom(0, 0, left.data(), count);
    frames.audio.copyFrom(1, 0, right.data(), count);
    frames.epochs.resize(static_cast<std::size_t>(count));
    return frames;
}
}  // namespace

/// The tap is off by default and after disabling it, and then no layout queues a frame, even while metering.
TEST(ScopeTap, DisabledTapQueuesNothing)
{
    for (const auto layout : {STEREO_LAYOUTS[0], STEREO_LAYOUTS[1], MONO_LAYOUT}) {
        SCOPED_TRACE(std::to_string(layout.inputs) + " to " + std::to_string(layout.outputs));
        const auto processor = makeProcessor(layout);
        processor->setMeteringEnabled(true);
        renderSignal(*processor);
        EXPECT_EQ(popAll(*processor).audio.getNumSamples(), 0);
        processor->setScopeTapEnabled(true);
        processor->setScopeTapEnabled(false);
        renderSignal(*processor);
        EXPECT_EQ(popAll(*processor).audio.getNumSamples(), 0);
    }
}

/// The queued frames are the output bit for bit for both stereo output layouts and phase modes,
/// with the Bypass parameter and the host bypass, and for any block split.
TEST(ScopeTap, QueuedFramesAreTheOutput)
{
    for (const auto layout : STEREO_LAYOUTS) {
        for (const auto mode : {plugin_shared::PhaseMode::minimum, plugin_shared::PhaseMode::linear}) {
            for (const auto split : {std::span<const int>(EQUAL_BLOCKS), std::span<const int>(IRREGULAR_BLOCKS)}) {
                SCOPED_TRACE(
                    std::to_string(layout.inputs) + " inputs, mode " + std::to_string(static_cast<int>(mode))
                    + ", first block " + std::to_string(split.front())
                );
                const auto processor = makeProcessor(layout, mode);
                processor->setScopeTapEnabled(true);
                const auto expectTapped = [&](const bool hostBypassed) {
                    auto output = analyticalBuffer(2, SCOPE_SAMPLES);
                    renderSplit(*processor, output, split, hostBypassed);
                    EXPECT_GT(output.getMagnitude(0, SCOPE_SAMPLES), 0.0F);
                    EXPECT_TRUE(bitIdentical(popAll(*processor).audio, output));
                };
                expectTapped(false);
                expectTapped(true);
                setPlain(*processor, BYPASS_ID, 1.0F);
                expectTapped(false);
            }
        }
    }
}

/// The tap follows Listen, Delta, Output, and Mono, and the fades of a phase mode switch, all but Listen Side as it is.
TEST(ScopeTap, TapsAfterEveryOutputStage)
{
    const auto processor = makeProcessor(STEREO_LAYOUTS[0]);
    processor->setScopeTapEnabled(true);
    const auto expectTapped = [&](const juce::String& parameterId, const float value) {
        SCOPED_TRACE(parameterId);
        setPlain(*processor, parameterId, value);
        const auto output = renderSignal(*processor);
        EXPECT_TRUE(bitIdentical(popAll(*processor).audio, output));
    };
    expectTapped(LISTEN_ID, static_cast<float>(Listen::mid));
    expectTapped(LISTEN_ID, static_cast<float>(Listen::stereo));
    expectTapped(OUTPUT_GAIN_ID, -6.0F);
    expectTapped(PHASE_ID, static_cast<float>(plugin_shared::PhaseMode::linear));
    expectTapped(DELTA_ID, 1.0F);
    expectTapped(MONO_ID, 1.0F);
}

/// Listen Side plays Side on both channels, and the tap turns it back to opposite channels, where Side lies.
/// Both glide together, also through Mono, while the output keeps the same signal on both channels.
/// Bypass plays the input, which the tap leaves as it is.
TEST(ScopeTap, SideSoloKeepsTheDirectionOfSide)
{
    for (const auto mode : {plugin_shared::PhaseMode::minimum, plugin_shared::PhaseMode::linear}) {
        for (const auto split : {std::span<const int>(EQUAL_BLOCKS), std::span<const int>(IRREGULAR_BLOCKS)}) {
            const auto processor = makeProcessor(STEREO_LAYOUTS[0], mode);
            processor->setScopeTapEnabled(true);
            const auto render = [&] {
                auto output = analyticalBuffer(2, SCOPE_SAMPLES);
                renderSplit(*processor, output, split);
                return output;
            };
            constexpr int settled {static_cast<int>(TEST_SAMPLE_RATE * SMOOTHING_SECONDS) + 1};
            const auto expectShare = [&](const juce::AudioBuffer<float>& output, const float first, const float last) {
                const auto tapped = popAll(*processor).audio;
                ASSERT_EQ(tapped.getNumSamples(), SCOPE_SAMPLES);
                for (int sample = 0; sample < SCOPE_SAMPLES; ++sample) {
                    const float share = juce::jmap(
                        std::min(static_cast<float>(sample + 1) / static_cast<float>(settled - 1), 1.0F), first, last
                    );
                    ASSERT_EQ(tapped.getSample(0, sample), output.getSample(0, sample)) << sample;
                    ASSERT_NEAR(
                        tapped.getSample(1, sample), output.getSample(1, sample) * (1.0F - 2.0F * share), 1.0e-4F
                    ) << sample;
                }
            };
            setPlain(*processor, LISTEN_ID, static_cast<float>(Listen::side));
            const auto soloed = render();
            EXPECT_GT(soloed.getMagnitude(settled, SCOPE_SAMPLES - settled), 0.0F);
            expectShare(soloed, 0.0F, 1.0F);
            setPlain(*processor, MONO_ID, 1.0F);
            expectShare(render(), 1.0F, 1.0F);
            setPlain(*processor, BYPASS_ID, 1.0F);
            expectShare(render(), 1.0F, 0.0F);
        }
    }
}

/// Mono output has no Side, so an enabled tap queues nothing.
TEST(ScopeTap, MonoOutputQueuesNothing)
{
    for (const auto mode : {plugin_shared::PhaseMode::minimum, plugin_shared::PhaseMode::linear}) {
        const auto processor = makeProcessor(MONO_LAYOUT, mode);
        processor->setScopeTapEnabled(true);
        renderSignal(*processor);
        EXPECT_EQ(popAll(*processor).audio.getNumSamples(), 0);
    }
}

/// Frames queued before the tap was reopened, or before a new sample rate, are not of the current epoch,
/// and the frames after either change are.
TEST(ScopeTap, ReopeningAndNewSampleRatesInvalidateEarlierFrames)
{
    const auto processor = makeProcessor(STEREO_LAYOUTS[0]);
    const auto& fifo = processor->getScopeFifo();
    processor->setScopeTapEnabled(true);
    const auto expectInvalidatedBy = [&](const auto& change) {
        renderSignal(*processor, SCOPE_BLOCK);
        change();
        renderSignal(*processor, SCOPE_BLOCK);
        const auto epochs = popAll(*processor).epochs;
        ASSERT_EQ(epochs.size(), static_cast<std::size_t>(2 * SCOPE_BLOCK));
        const auto earlier = std::span(epochs).first(SCOPE_BLOCK);
        const auto later = std::span(epochs).last(SCOPE_BLOCK);
        EXPECT_FALSE(std::ranges::contains(earlier, fifo.getEpoch()));
        EXPECT_EQ(std::ranges::count(later, fifo.getEpoch()), SCOPE_BLOCK);
    };
    expectInvalidatedBy([&] {
        processor->setScopeTapEnabled(false);
        processor->setScopeTapEnabled(true);
    });
    EXPECT_DOUBLE_EQ(fifo.getSampleRate(), TEST_SAMPLE_RATE);
    constexpr double newSampleRate {96'000.0};
    expectInvalidatedBy([&] { processor->prepareToPlay(newSampleRate, SCOPE_BLOCK); });
    EXPECT_DOUBLE_EQ(fifo.getSampleRate(), newSampleRate);
}

/// The output is the same with the tap on and off, also once the queue is full.
/// A full queue keeps its first frames and drops the ones that do not fit.
TEST(ScopeTap, FullQueueDropsFramesWithoutChangingTheOutput)
{
    constexpr int capacity {plugin_shared::ANALYZER_FIFO_FRAMES - 1};
    constexpr int samples {plugin_shared::ANALYZER_FIFO_FRAMES + SCOPE_SAMPLES};
    for (const auto mode : {plugin_shared::PhaseMode::minimum, plugin_shared::PhaseMode::linear}) {
        const auto tapped = makeProcessor(STEREO_LAYOUTS[0], mode);
        const auto untapped = makeProcessor(STEREO_LAYOUTS[0], mode);
        tapped->setScopeTapEnabled(true);
        auto output = renderSignal(*tapped, samples);
        EXPECT_TRUE(bitIdentical(output, renderSignal(*untapped, samples)));
        output.setSize(2, capacity, true);
        EXPECT_TRUE(bitIdentical(popAll(*tapped).audio, output));
    }
}

/// The host state does not depend on the tap, so a restored project starts with the scope closed.
TEST(ScopeTap, TapIsNotSaved)
{
    const auto processor = makeProcessor(STEREO_LAYOUTS[0]);
    juce::MemoryBlock closed;
    processor->getStateInformation(closed);
    processor->setScopeTapEnabled(true);
    juce::MemoryBlock open;
    processor->getStateInformation(open);
    EXPECT_EQ(open, closed);
}

/// Reopening the tap while audio runs on another thread never lets a block from before the change count as current.
/// Every block holds its own number, which the neutral processing passes through unchanged.
TEST(ScopeTap, ReopensWhileAudioRuns)
{
    constexpr int reopenings {50};
    constexpr int blockSize {64};
    constexpr std::chrono::seconds timeout {10};
    MSControlProcessor processor;
    processor.prepareToPlay(TEST_SAMPLE_RATE, blockSize);
    std::atomic<int> startedBlock {0};
    const std::jthread audio([&](const std::stop_token& stop) {
        juce::AudioBuffer<float> buffer(2, blockSize);
        juce::MidiBuffer midi;
        for (int block = 1; !stop.stop_requested(); ++block) {
            for (int channel = 0; channel < 2; ++channel) {
                juce::FloatVectorOperations::fill(
                    buffer.getWritePointer(channel), static_cast<float>(block), blockSize
                );
            }
            startedBlock.store(block);
            processor.processBlock(buffer, midi);
            std::this_thread::yield();
        }
    });
    for (int reopening = 0; reopening < reopenings; ++reopening) {
        processor.setScopeTapEnabled(false);
        const auto firstBlock = static_cast<float>(startedBlock.load());
        processor.setScopeTapEnabled(true);
        const auto epoch = processor.getScopeFifo().getEpoch();
        const auto deadline = std::chrono::steady_clock::now() + timeout;
        bool received = false;
        while (!received && std::chrono::steady_clock::now() < deadline) {
            const auto frames = popAll(processor);
            for (std::size_t frame = 0; frame < frames.epochs.size(); ++frame) {
                if (frames.epochs[frame] == epoch) {
                    received = true;
                    ASSERT_GE(frames.audio.getSample(0, static_cast<int>(frame)), firstBlock);
                }
            }
        }
        ASSERT_TRUE(received) << "No current frame after reopening " << reopening;
    }
}
}  // namespace esgrove::ms_control::test
