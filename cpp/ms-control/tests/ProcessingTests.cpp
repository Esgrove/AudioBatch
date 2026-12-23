/// Tests MS Control's processing through the real processor and its parameters:
/// the exact neutral output in every layout, parameter values reaching the processing,
/// identical real-time and offline automation, and bypass transitions.

#include "dsp/StripControls.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/ParameterSupport.h"
#include "tests/TestSignals.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>

#include <algorithm>
#include <cmath>
#include <utility>
#include <vector>

namespace esgrove::ms_control::test
{
namespace
{
/// Block size of the processing tests.
constexpr int PROCESSING_BLOCK {256};
/// Number of blocks a test renders.
constexpr int PROCESSING_BLOCKS {16};
/// Samples one glide takes at the test sample rate.
constexpr int GLIDE_SAMPLES {static_cast<int>(SMOOTHING_SECONDS * TEST_SAMPLE_RATE)};

/// A parameter change at the start of a rendered block.
struct ParameterChange final {
    /// Block the change happens before.
    int block {0};
    /// Parameter id.
    juce::String parameterId;
    /// New plain value.
    float value {0.0F};
};

/// Builds a layout with one main input and one main output bus.
juce::AudioProcessor::BusesLayout busLayout(const juce::AudioChannelSet& input, const juce::AudioChannelSet& output)
{
    juce::AudioProcessor::BusesLayout buses;
    buses.inputBuses.add(input);
    buses.outputBuses.add(output);
    return buses;
}

/// Sets a parameter to a plain value, as a host would, failing the test when the id is unknown.
void setPlain(MSControlProcessor& processor, const juce::String& parameterId, const float value)
{
    auto* parameter = processor.getParameters().getParameter(parameterId);
    ASSERT_NE(parameter, nullptr) << parameterId;
    parameter->setValueNotifyingHost(parameter->convertTo0to1(value));
}

/// Renders the analytical signal through a prepared stereo processor block by block,
/// applying each change before its block, and returns the output.
juce::AudioBuffer<float> render(const std::vector<ParameterChange>& changes, const bool nonRealtime)
{
    MSControlProcessor processor;
    processor.setNonRealtime(nonRealtime);
    processor.prepareToPlay(TEST_SAMPLE_RATE, PROCESSING_BLOCK);
    auto output = analyticalBuffer(2, PROCESSING_BLOCK * PROCESSING_BLOCKS);
    juce::MidiBuffer midi;
    for (int block = 0; block < PROCESSING_BLOCKS; ++block) {
        for (const auto& change : changes) {
            if (change.block == block) {
                setPlain(processor, change.parameterId, change.value);
            }
        }
        juce::AudioBuffer<float> view(output.getArrayOfWritePointers(), 2, block * PROCESSING_BLOCK, PROCESSING_BLOCK);
        processor.processBlock(view, midi);
    }
    processor.releaseResources();
    return output;
}
}  // namespace

/// The default parameters pass every supported layout through bit for bit, processed or bypassed by the host.
TEST(Processing, DefaultsPassEveryLayoutThroughBitForBit)
{
    const auto mono = juce::AudioChannelSet::mono();
    const auto stereo = juce::AudioChannelSet::stereo();
    for (const auto& [input, output] : {std::pair {mono, mono}, std::pair {stereo, stereo}, std::pair {mono, stereo}}) {
        SCOPED_TRACE(input.getDescription() + " to " + output.getDescription());
        MSControlProcessor processor;
        ASSERT_TRUE(processor.setBusesLayout(busLayout(input, output)));
        processor.prepareToPlay(TEST_SAMPLE_RATE, PROCESSING_BLOCK);
        const int channels = output.size();
        auto buffer = analyticalBuffer(channels, PROCESSING_BLOCK);
        auto expected = analyticalBuffer(channels, PROCESSING_BLOCK);
        if (input.size() == 1 && channels == 2) {
            buffer.clear(1, 0, PROCESSING_BLOCK);
            expected.copyFrom(1, 0, expected, 0, 0, PROCESSING_BLOCK);
        }
        juce::MidiBuffer midi;
        processor.processBlock(buffer, midi);
        EXPECT_TRUE(bitIdentical(buffer, expected));
        processor.releaseResources();
    }
}

/// The parameter values reach the processing in their documented units.
TEST(Processing, ParametersReachTheProcessing)
{
    MSControlProcessor processor;
    setPlain(processor, MID_ID, 6.0F);
    setPlain(processor, SIDE_ID, plugin_shared::GAIN_OFF_DB);
    setPlain(processor, PAN_ID, 50.0F);
    setPlain(processor, PAN_LAW_ID, 1.0F);
    setPlain(processor, OUTPUT_GAIN_ID, -6.0F);
    processor.prepareToPlay(TEST_SAMPLE_RATE, PROCESSING_BLOCK);
    auto buffer = analyticalBuffer(2, PROCESSING_BLOCK);
    juce::MidiBuffer midi;
    processor.processBlock(buffer, midi);
    const float midGain = juce::Decibels::decibelsToGain(6.0F);
    const float outputGain = juce::Decibels::decibelsToGain(-6.0F);
    for (int sample = 0; sample < PROCESSING_BLOCK; ++sample) {
        const float mid = 0.5F * (analyticalLeft(sample) + analyticalRight(sample)) * midGain;
        ASSERT_NEAR(buffer.getSample(0, sample), 0.5F * mid * outputGain, 1.0e-6F);
        ASSERT_NEAR(buffer.getSample(1, sample), mid * outputGain, 1.0e-6F);
    }
}

/// Delta, Mono, and the band solos reach the processing:
/// Delta leaves what the Mid gain adds, Mono folds the output,
/// the Delta choice of Listen equals the Delta switch, and a solo plays what turning the other band off plays.
TEST(Processing, AuditionSwitchesReachTheProcessing)
{
    const auto renderWith = [](const std::vector<std::pair<juce::String, float>>& settings) {
        MSControlProcessor processor;
        for (const auto& [parameterId, value] : settings) {
            setPlain(processor, parameterId, value);
        }
        processor.prepareToPlay(TEST_SAMPLE_RATE, PROCESSING_BLOCK);
        auto buffer = analyticalBuffer(2, PROCESSING_BLOCK);
        juce::MidiBuffer midi;
        processor.processBlock(buffer, midi);
        return buffer;
    };
    const float midGain = juce::Decibels::decibelsToGain(6.0F);
    const auto delta = renderWith({{MID_ID, 6.0F}, {DELTA_ID, 1.0F}});
    const auto mono = renderWith({{MID_ID, 6.0F}, {MONO_ID, 1.0F}});
    for (int sample = 0; sample < PROCESSING_BLOCK; ++sample) {
        const float mid = 0.5F * (analyticalLeft(sample) + analyticalRight(sample));
        ASSERT_NEAR(delta.getSample(0, sample), mid * (midGain - 1.0F), 1.0e-6F);
        ASSERT_NEAR(delta.getSample(1, sample), mid * (midGain - 1.0F), 1.0e-6F);
        ASSERT_NEAR(mono.getSample(0, sample), mid * midGain, 1.0e-6F);
        ASSERT_NEAR(mono.getSample(1, sample), mid * midGain, 1.0e-6F);
    }
    EXPECT_TRUE(bitIdentical(delta, renderWith({{MID_ID, 6.0F}, {LISTEN_ID, static_cast<float>(Listen::delta)}})));

    const auto soloed = renderWith({{BAND_COUNT_ID, 0.0F}, {MID_ID, 3.0F}, {bandSoloParameterId(1), 1.0F}});
    const auto trimmed = renderWith({
        {BAND_COUNT_ID, 0.0F},
        {MID_ID, 3.0F},
        {bandMidParameterId(0), plugin_shared::GAIN_OFF_DB},
        {bandSideParameterId(0), plugin_shared::GAIN_OFF_DB},
    });
    const auto whole = renderWith({{BAND_COUNT_ID, 0.0F}, {MID_ID, 3.0F}});
    float difference {0.0F};
    float change {0.0F};
    for (int channel = 0; channel < 2; ++channel) {
        for (int sample = 0; sample < PROCESSING_BLOCK; ++sample) {
            difference = std::max(
                difference, std::abs(soloed.getSample(channel, sample) - trimmed.getSample(channel, sample))
            );
            change = std::max(change, std::abs(soloed.getSample(channel, sample) - whole.getSample(channel, sample)));
        }
    }
    EXPECT_LT(difference, 1.0e-6F);
    EXPECT_GT(change, 1.0e-3F);
}

/// Automation renders the same samples in real time and offline.
TEST(Processing, RealtimeAndOfflineAutomationMatch)
{
    const std::vector<ParameterChange> changes {
        {.block = 2, .parameterId = MID_ID, .value = 4.5F},
        {.block = 3, .parameterId = PAN_ID, .value = -30.0F},
        {.block = 5, .parameterId = SWAP_ID, .value = 1.0F},
        {.block = 7, .parameterId = WIDTH_ID, .value = 1.7F},
        {.block = 9, .parameterId = LISTEN_ID, .value = 2.0F},
        {.block = 11, .parameterId = PAN_LAW_ID, .value = 1.0F},
        {.block = 13, .parameterId = INVERT_RIGHT_ID, .value = 1.0F},
    };
    EXPECT_TRUE(bitIdentical(render(changes, false), render(changes, true)));
}

/// Bypass glides to the unprocessed input, which it then passes bit for bit, and glides back.
/// Host bypass without the parameter does the same.
TEST(Processing, BypassGlidesToTheExactInput)
{
    MSControlProcessor processor;
    setPlain(processor, MID_ID, 6.0F);
    setPlain(processor, PAN_ID, 40.0F);
    processor.prepareToPlay(TEST_SAMPLE_RATE, PROCESSING_BLOCK);
    juce::MidiBuffer midi;
    const auto processBlocks = [&](const int count, const bool hostBypassed, const int firstBlock) {
        auto buffer = analyticalBuffer(2, count * PROCESSING_BLOCK, firstBlock * PROCESSING_BLOCK);
        for (int block = 0; block < count; ++block) {
            juce::AudioBuffer<float> view(
                buffer.getArrayOfWritePointers(), 2, block * PROCESSING_BLOCK, PROCESSING_BLOCK
            );
            if (hostBypassed) {
                processor.processBlockBypassed(view, midi);
            } else {
                processor.processBlock(view, midi);
            }
        }
        return buffer;
    };
    const int glideBlocks = GLIDE_SAMPLES / PROCESSING_BLOCK + 1;
    for (const bool hostBypassed : {false, true}) {
        SCOPED_TRACE(hostBypassed);
        setPlain(processor, BYPASS_ID, hostBypassed ? 0.0F : 1.0F);
        const auto gliding = processBlocks(glideBlocks, hostBypassed, 0);
        EXPECT_FALSE(bitIdentical(gliding, analyticalBuffer(2, glideBlocks * PROCESSING_BLOCK)));
        const auto settled = processBlocks(2, hostBypassed, glideBlocks);
        EXPECT_TRUE(bitIdentical(settled, analyticalBuffer(2, 2 * PROCESSING_BLOCK, glideBlocks * PROCESSING_BLOCK)));
        setPlain(processor, BYPASS_ID, 0.0F);
        const auto returning = processBlocks(glideBlocks + 1, false, 0);
        EXPECT_GT(returning.getMagnitude(1, glideBlocks * PROCESSING_BLOCK, PROCESSING_BLOCK), 0.0F);
        EXPECT_FALSE(bitIdentical(returning, analyticalBuffer(2, (glideBlocks + 1) * PROCESSING_BLOCK)));
    }
}
}  // namespace esgrove::ms_control::test
