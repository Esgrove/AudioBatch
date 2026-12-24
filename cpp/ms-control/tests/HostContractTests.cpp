/// Tests MS Control's host contracts: the accepted and rejected bus layouts,
/// zero latency and tail in every layout in minimum-phase mode,
/// the plugin name, a mono input feeding both outputs of the mono to stereo layout,
/// and the fallback for invalid host sample rates.

#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/tests/BandRoutingTestSupport.h"

#include <gtest/gtest.h>

#include <cmath>
#include <limits>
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

/// Processes one block of a sine in every channel and returns whether every output sample is finite.
bool processesFinitely(MSControlProcessor& processor, const int channels)
{
    juce::AudioBuffer<float> buffer(channels, BLOCK_SIZE);
    for (int channel = 0; channel < channels; ++channel) {
        for (int sample = 0; sample < BLOCK_SIZE; ++sample) {
            buffer.setSample(channel, sample, 0.5F * std::sin(0.05F * static_cast<float>(sample)));
        }
    }
    juce::MidiBuffer midi;
    processor.processBlock(buffer, midi);
    for (int channel = 0; channel < channels; ++channel) {
        for (int sample = 0; sample < BLOCK_SIZE; ++sample) {
            if (!std::isfinite(buffer.getSample(channel, sample))) {
                return false;
            }
        }
    }
    return true;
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

/// A zero, negative, or non-finite host sample rate falls back to the reference rate, as in ImageControl,
/// so preparation returns and active processing in both phase modes gives finite output.
/// CTest's per-test timeout bounds the run, since an unchecked rate made the quadrature design loop forever.
TEST(HostContracts, InvalidSampleRatesFallBackToTheReferenceRate)
{
    for (const double sampleRate : {0.0, -SAMPLE_RATE, std::numeric_limits<double>::quiet_NaN()}) {
        for (const float phase : {0.0F, 1.0F}) {
            SCOPED_TRACE(testing::Message() << sampleRate << " Hz, phase " << phase);
            MSControlProcessor processor;
            const auto& parameters = processor.getParameters();
            for (const auto& [parameterId, value] :
                 {
                     std::pair {PHASE_ID, phase},
                     std::pair {WIDTH_ID, 1.4F},
                     std::pair {RECOVER_ID, 100.0F},
                     std::pair {BAND_COUNT_ID, 2.0F},
                 })
            {
                auto* parameter = parameters.getParameter(parameterId);
                ASSERT_NE(parameter, nullptr) << parameterId;
                parameter->setValueNotifyingHost(parameter->convertTo0to1(value));
            }
            processor.prepareToPlay(sampleRate, BLOCK_SIZE);
            juce::MidiBuffer midi;
            for (int block = 0; block < 40; ++block) {
                juce::AudioBuffer<float> buffer(2, BLOCK_SIZE);
                for (int sample = 0; sample < BLOCK_SIZE; ++sample) {
                    const auto time = static_cast<float>(block * BLOCK_SIZE + sample);
                    buffer.setSample(0, sample, 0.5F * std::sin(0.05F * time));
                    buffer.setSample(1, sample, 0.4F * std::sin(0.031F * time));
                }
                processor.processBlock(buffer, midi);
                for (int channel = 0; channel < 2; ++channel) {
                    for (int sample = 0; sample < BLOCK_SIZE; ++sample) {
                        ASSERT_TRUE(std::isfinite(buffer.getSample(channel, sample))) << block << ", " << sample;
                    }
                }
            }
            processor.releaseResources();
        }
    }
}

/// A host that processes before it prepares the processor gets finite output in both phase modes and every layout,
/// and a later preparation processes normally.
TEST(HostContracts, ProcessingBeforePreparationStaysFinite)
{
    for (const float phase : {0.0F, 1.0F}) {
        for (const int channels : {1, 2}) {
            SCOPED_TRACE(testing::Message() << "phase " << phase << ", " << channels << " channels");
            MSControlProcessor processor;
            const auto channelSet = juce::AudioChannelSet::canonicalChannelSet(channels);
            ASSERT_TRUE(processor.setBusesLayout(layout(channelSet, channelSet)));
            auto* parameter = processor.getParameters().getParameter(PHASE_ID);
            ASSERT_NE(parameter, nullptr);
            parameter->setValueNotifyingHost(parameter->convertTo0to1(phase));
            for (const bool prepared : {false, true}) {
                if (prepared) {
                    processor.prepareToPlay(SAMPLE_RATE, BLOCK_SIZE);
                }
                EXPECT_TRUE(processesFinitely(processor, channels)) << "prepared " << prepared;
            }
            processor.releaseResources();
        }
    }
}
/// Routing precedes band trims and recovery, even when automated after preparation.
TEST(HostContracts, BandRoutingPrecedesRecoveryAndIgnoresMonoInput)
{
    plugin_shared::test::expectBandRouting<MSControlProcessor>(RECOVER_ID, true);
}

/// Delta subtracts the unrouted solo and returns to exact silence after releasing all switches.
TEST(HostContracts, BandRoutingGlidesAgainstDryDelta)
{
    plugin_shared::test::expectRoutingDelta<MSControlProcessor>(0);
}
}  // namespace esgrove::ms_control::test
