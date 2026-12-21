/// Tests MS Control's host contracts: the accepted and rejected bus layouts,
/// zero latency and tail in every layout in minimum-phase mode,
/// the plugin name, and a mono input feeding both outputs of the mono to stereo layout.

#include "MSControlProcessor.h"

#include <gtest/gtest.h>

#include <cmath>
#include <utility>

namespace esgrove::ms_control::test
{
namespace
{
/// Sample rate of the host contract tests.
constexpr double SAMPLE_RATE {48'000.0};
/// Block size of the host contract tests.
constexpr int BLOCK_SIZE {256};

/// Builds a layout with one main input and one main output bus.
juce::AudioProcessor::BusesLayout layout(const juce::AudioChannelSet& input, const juce::AudioChannelSet& output)
{
    juce::AudioProcessor::BusesLayout buses;
    buses.inputBuses.add(input);
    buses.outputBuses.add(output);
    return buses;
}
}  // namespace

/// Mono to mono, stereo to stereo, and mono to stereo are accepted, and every other main bus pairing is rejected.
TEST(HostContracts, AcceptsOnlyMonoStereoAndMonoToStereoLayouts)
{
    const MSControlProcessor processor;
    const auto mono = juce::AudioChannelSet::mono();
    const auto stereo = juce::AudioChannelSet::stereo();
    const auto surround = juce::AudioChannelSet::create5point1();
    EXPECT_TRUE(processor.checkBusesLayoutSupported(layout(mono, mono)));
    EXPECT_TRUE(processor.checkBusesLayoutSupported(layout(stereo, stereo)));
    EXPECT_TRUE(processor.checkBusesLayoutSupported(layout(mono, stereo)));
    EXPECT_FALSE(processor.checkBusesLayoutSupported(layout(stereo, mono)));
    EXPECT_FALSE(processor.checkBusesLayoutSupported(layout(surround, surround)));
    EXPECT_FALSE(processor.checkBusesLayoutSupported(layout(stereo, surround)));
    EXPECT_FALSE(processor.checkBusesLayoutSupported(layout(juce::AudioChannelSet::disabled(), stereo)));
}

/// Every supported layout reports zero latency and no tail after preparation in the default minimum-phase mode.
TEST(HostContracts, ReportsZeroLatencyAndTailInEveryLayout)
{
    const auto mono = juce::AudioChannelSet::mono();
    const auto stereo = juce::AudioChannelSet::stereo();
    for (const auto& [input, output] : {std::pair {mono, mono}, std::pair {stereo, stereo}, std::pair {mono, stereo}}) {
        SCOPED_TRACE(input.getDescription() + " to " + output.getDescription());
        MSControlProcessor processor;
        ASSERT_TRUE(processor.setBusesLayout(layout(input, output)));
        processor.prepareToPlay(SAMPLE_RATE, BLOCK_SIZE);
        EXPECT_EQ(processor.getLatencySamples(), 0);
        EXPECT_DOUBLE_EQ(processor.getTailLengthSeconds(), 0.0);
        processor.releaseResources();
    }
}

/// The host sees the product name.
TEST(HostContracts, ReportsItsProductName)
{
    const MSControlProcessor processor;
    EXPECT_EQ(processor.getName(), "MS Control");
}

/// A mono input to a stereo output reaches both output channels unchanged, processed or bypassed.
TEST(HostContracts, MonoInputFeedsBothStereoOutputs)
{
    MSControlProcessor processor;
    ASSERT_TRUE(processor.setBusesLayout(layout(juce::AudioChannelSet::mono(), juce::AudioChannelSet::stereo())));
    processor.prepareToPlay(SAMPLE_RATE, BLOCK_SIZE);
    for (const bool bypassed : {false, true}) {
        SCOPED_TRACE(bypassed);
        juce::AudioBuffer<float> buffer(2, BLOCK_SIZE);
        for (int sample = 0; sample < BLOCK_SIZE; ++sample) {
            buffer.setSample(0, sample, std::sin(0.05F * static_cast<float>(sample)));
            buffer.setSample(1, sample, 0.25F);
        }
        juce::AudioBuffer<float> input(1, BLOCK_SIZE);
        input.copyFrom(0, 0, buffer, 0, 0, BLOCK_SIZE);
        juce::MidiBuffer midi;
        if (bypassed) {
            processor.processBlockBypassed(buffer, midi);
        } else {
            processor.processBlock(buffer, midi);
        }
        for (int sample = 0; sample < BLOCK_SIZE; ++sample) {
            EXPECT_EQ(buffer.getSample(0, sample), input.getSample(0, sample));
            EXPECT_EQ(buffer.getSample(1, sample), input.getSample(0, sample));
        }
    }
    processor.releaseResources();
}
}  // namespace esgrove::ms_control::test
