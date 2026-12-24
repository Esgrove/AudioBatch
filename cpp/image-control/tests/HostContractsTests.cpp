/// Tests host reset and finite FIR tails, neutral crossover transitions, automatable Mono output,
/// and stable append-only Width and Recover host metadata and older-state defaults.
/// These processor-level contracts complement the isolated convolver and steady-state imaging tests.

#include "dsp/MultibandImager.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/dsp/CrossoverDesign.h"
#include "plugin-shared/tests/BandRoutingTestSupport.h"
#include "tests/TestSignals.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <limits>
#include <vector>

namespace esgrove::image_control::test
{
using plugin_shared::ANALYZER_FIFO_FRAMES;

namespace
{
/// Observes the actual notification payload rather than APVTS's reread of the current value.
class ParameterValueListener final : public juce::AudioProcessorParameter::Listener
{
public:
    /// Records whether even one non-finite notification escaped the public parameter boundary.
    void parameterValueChanged(int /*index*/, const float value) override
    {
        ++notifications;
        allFinite = allFinite && std::isfinite(value);
    }

    /// Gesture boundaries are unrelated to invalid-value rejection.
    void parameterGestureChanged(int /*index*/, bool /*starting*/) override {}

    /// Number of value notifications received.
    int notifications {0};
    /// Whether all received payloads were finite.
    bool allFinite {true};
};

/// Writes a plain parameter value using the same conversion the host uses.
void setPlain(ImageControlProcessor& processor, const juce::String& parameterId, const float value)
{
    auto& parameter = *processor.getParameters().getParameter(parameterId);
    parameter.setValueNotifyingHost(parameter.convertTo0to1(value));
}

/// Processes arbitrary blocks, including a short final block, without allocating in the processor callback.
void processBuffer(
    ImageControlProcessor& processor,
    juce::AudioBuffer<float>& buffer,
    const int blockSize,
    const bool hostBypassed = false
)
{
    juce::MidiBuffer midi;
    for (int start = 0; start < buffer.getNumSamples(); start += blockSize) {
        const int count = std::min(blockSize, buffer.getNumSamples() - start);
        juce::AudioBuffer<float> block(buffer.getArrayOfWritePointers(), buffer.getNumChannels(), start, count);
        if (hostBypassed) {
            processor.processBlockBypassed(block, midi);
        } else {
            processor.processBlock(block, midi);
        }
    }
}

/// Compares complete channel buffers, including startup pre-ring and the tail.
void expectSameAudio(const juce::AudioBuffer<float>& actual, const juce::AudioBuffer<float>& expected)
{
    ASSERT_EQ(actual.getNumChannels(), expected.getNumChannels());
    ASSERT_EQ(actual.getNumSamples(), expected.getNumSamples());
    for (int channel = 0; channel < actual.getNumChannels(); ++channel) {
        for (int sample = 0; sample < actual.getNumSamples(); ++sample) {
            ASSERT_EQ(actual.getSample(channel, sample), expected.getSample(channel, sample)) << sample;
        }
    }
}
}  // namespace

TEST(HostContracts, ResetDropsEveryPendingSampleWithoutChangingParameters)
{
    for (const bool processed : {false, true}) {
        ImageControlProcessor processor;
        processor.setNonRealtime(true);
        processor.prepareToPlay(TEST_SAMPLE_RATE, 37);
        if (processed) {
            setPlain(processor, sideGainParameterId(1), -9.0F);
            setPlain(processor, widthParameterId(1), 0.0F);
            setPlain(processor, recoverParameterId(1), 100.0F);
            setPlain(processor, soloParameterId(1), 1.0F);
        }
        auto input = makeBuffer({makeNoise(0.7F, 9001, 81), makeNoise(0.7F, 9001, 82)});
        processBuffer(processor, input, 37);
        processor.reset();
        juce::AudioBuffer<float> silence(2, 16'384);
        silence.clear();
        processBuffer(processor, silence, 511);
        for (int channel = 0; channel < 2; ++channel) {
            for (const float value : channelOf(silence, channel)) {
                ASSERT_EQ(value, 0.0F);
            }
        }
        EXPECT_FLOAT_EQ(
            processor.getParameters().getParameter(soloParameterId(1))->getValue(), processed ? 1.0F : 0.0F
        );
        EXPECT_FLOAT_EQ(
            plainValue(*processor.getParameters().getParameter(widthParameterId(1))), processed ? 0.0F : 1.0F
        );
        EXPECT_FLOAT_EQ(
            plainValue(*processor.getParameters().getParameter(recoverParameterId(1))), processed ? 100.0F : 0.0F
        );
        processor.releaseResources();
    }
}

TEST(HostContracts, TailCoversAnEndpointImpulseAtEverySupportedRate)
{
    for (const double rate : {44'100.0, 48'000.0, 96'000.0, 192'000.0}) {
        SCOPED_TRACE(rate);
        ImageControlProcessor processor;
        processor.setNonRealtime(true);
        setPlain(processor, soloParameterId(0), 1.0F);
        processor.prepareToPlay(rate, 257);
        const int halfLength = plugin_shared::kernelHalfLength(rate);
        const int latency = processor.getLatencySamples();
        const int tail = static_cast<int>(std::ceil(processor.getTailLengthSeconds() * rate));
        EXPECT_GE(tail, halfLength);
        const int endpoint = halfLength * 2;
        juce::AudioBuffer<float> buffer(2, endpoint + latency + tail + 1024);
        buffer.clear();
        buffer.setSample(0, endpoint - 1, 1.0F);
        buffer.setSample(1, endpoint - 1, 1.0F);
        processBuffer(processor, buffer, 257);
        const auto kernel
            = plugin_shared::designLowpassKernel(static_cast<double>(DEFAULT_CROSSOVERS[0]), rate, halfLength);
        for (std::size_t tap = 0; tap < kernel.size(); ++tap) {
            const int sample = endpoint - 1 + PARTITION_SIZE + static_cast<int>(tap);
            ASSERT_NEAR(buffer.getSample(0, sample), kernel[tap], 2.0e-6F) << tap;
        }
        EXPECT_GT(rms(channelOf(buffer, 0).subspan(static_cast<std::size_t>(endpoint + latency), 256)), 1.0e-5);
        for (int sample = endpoint + latency + tail; sample < buffer.getNumSamples(); ++sample) {
            ASSERT_NEAR(buffer.getSample(0, sample), 0.0F, 1.0e-7F);
        }
        processor.releaseResources();
    }
}

TEST(HostContracts, MovingCrossoversPreservesExactNeutralBypassAndDelta)
{
    for (const int mode : {0, 1, 2}) {
        ImageControlProcessor processor;
        processor.setNonRealtime(true);
        if (mode == 1) {
            setPlain(processor, BYPASS_ID, 1.0F);
            setPlain(processor, midGainParameterId(0), -6.0F);
        } else if (mode == 2) {
            setPlain(processor, DELTA_ID, 1.0F);
        }
        processor.prepareToPlay(TEST_SAMPLE_RATE, 37);
        const auto left = makeNoise(0.7F, 20'000, 83);
        const auto right = makeNoise(0.7F, 20'000, 84);
        auto buffer = makeBuffer({left, right});
        juce::MidiBuffer midi;
        for (int start = 0; start < buffer.getNumSamples(); start += 37) {
            if (start == 9990) {
                setPlain(processor, crossoverParameterId(1), 1800.0F);
            }
            juce::AudioBuffer<float> block(
                buffer.getArrayOfWritePointers(), 2, start, std::min(37, buffer.getNumSamples() - start)
            );
            processor.processBlock(block, midi);
        }
        for (int sample = 6000; sample < buffer.getNumSamples(); ++sample) {
            const auto source = static_cast<std::size_t>(sample - processor.getLatencySamples());
            ASSERT_EQ(buffer.getSample(0, sample), mode == 2 ? 0.0F : left[source]) << sample;
            ASSERT_EQ(buffer.getSample(1, sample), mode == 2 ? 0.0F : right[source]) << sample;
        }
        processor.releaseResources();
    }
}

TEST(HostContracts, WidthRecoveryPreparationAndResetMatchSettledImagerFromTheFirstFirSample)
{
    for (const bool offline : {false, true}) {
        ImageControlProcessor processor;
        processor.setNonRealtime(offline);
        for (const bool resetting : {false, true}) {
            const float width = resetting ? 0.25F : 0.0F;
            const float recovery = resetting ? 1.5F : 2.0F;
            BandWidths widths {};
            widths.fill(width);
            BandRecoveries recoveries {};
            recoveries.fill(recovery);
            for (std::size_t band = 0; band < BAND_COUNT; ++band) {
                setPlain(processor, widthParameterId(band), width);
                setPlain(processor, recoverParameterId(band), recovery * PERCENT_PER_UNIT);
                widths[band] = processor.getParameters().getRawParameterValue(widthParameterId(band))->load();
                recoveries[band] = processor.getParameters().getRawParameterValue(recoverParameterId(band))->load()
                    / PERCENT_PER_UNIT;
            }
            if (resetting) {
                processor.reset();
            } else {
                processor.prepareToPlay(TEST_SAMPLE_RATE, 37);
            }
            MultibandImager reference;
            reference.setWidths(widths);
            reference.setRecoveries(recoveries);
            reference.prepare(TEST_SAMPLE_RATE, 2, processor.getCrossovers());
            juce::AudioBuffer<float> actual(2, 9001);
            actual.clear();
            actual.setSample(0, 0, 1.0F);
            actual.setSample(1, 0, -1.0F);
            juce::AudioBuffer<float> expected;
            expected.makeCopyOf(actual);
            processBuffer(processor, actual, 37);
            for (int offset = 0; offset < expected.getNumSamples(); offset += 37) {
                juce::AudioBuffer<float> block(
                    expected.getArrayOfWritePointers(), 2, offset, std::min(37, expected.getNumSamples() - offset)
                );
                reference.process(block);
            }
            expectSameAudio(actual, expected);
        }
        processor.releaseResources();
    }
}

TEST(HostContracts, ResetStartsWithTheCrossoversOfAStoppedEdit)
{
    for (const bool offline : {false, true}) {
        for (const float slope : {0.0F, 1.0F}) {
            const auto configure = [offline, slope](ImageControlProcessor& processor) {
                processor.setNonRealtime(offline);
                setPlain(processor, PHASE_ID, 1.0F);
                setPlain(processor, SLOPE_ID, slope);
                setPlain(processor, widthParameterId(0), 0.0F);
            };
            const auto edit
                = [](ImageControlProcessor& processor) { setPlain(processor, crossoverParameterId(0), 400.0F); };
            const std::vector input {makeNoise(0.5F, 4096, 91), makeNoise(0.5F, 4096, 92)};
            ImageControlProcessor processor;
            configure(processor);
            processor.prepareToPlay(TEST_SAMPLE_RATE, 64);
            auto played = makeBuffer(input);
            processBuffer(processor, played, 64);
            // The host stops the callbacks, the user moves a crossover, and the host resets before it plays again.
            edit(processor);
            processor.reset();
            auto actual = makeBuffer(input);
            processBuffer(processor, actual, 64);

            ImageControlProcessor fresh;
            configure(fresh);
            edit(fresh);
            fresh.prepareToPlay(TEST_SAMPLE_RATE, 64);
            auto expected = makeBuffer(input);
            processBuffer(fresh, expected, 64);
            expectSameAudio(actual, expected);
            processor.releaseResources();
            fresh.releaseResources();
        }
    }
}

TEST(Mono, FoldsTheFinalOutputIncludingBypassOfflineAndSavedState)
{
    for (const bool offline : {false, true}) {
        for (const int bypassMode : {0, 1, 2}) {
            ImageControlProcessor processor;
            EXPECT_FLOAT_EQ(processor.getParameters().getParameter(MONO_ID)->getValue(), 0.0F);
            processor.setNonRealtime(offline);
            setPlain(processor, MONO_ID, 1.0F);
            setPlain(processor, BYPASS_ID, bypassMode == 1 ? 1.0F : 0.0F);
            if (bypassMode != 0) {
                setPlain(processor, OUTPUT_GAIN_ID, 6.0F);
                setPlain(processor, DELTA_ID, 1.0F);
            }
            processor.prepareToPlay(TEST_SAMPLE_RATE, 64);
            const auto left = makeNoise(0.5F, 16'384, 85);
            const auto right = makeNoise(0.5F, 16'384, 86);
            auto buffer = makeBuffer({left, right});
            processBuffer(processor, buffer, 64, bypassMode == 2);
            for (int sample = 6000; sample < buffer.getNumSamples(); ++sample) {
                const auto source = static_cast<std::size_t>(sample - processor.getLatencySamples());
                const float mono = (left[source] + right[source]) * 0.5F;
                ASSERT_EQ(buffer.getSample(0, sample), mono);
                ASSERT_EQ(buffer.getSample(1, sample), mono);
            }
            juce::MemoryBlock state;
            processor.getStateInformation(state);
            ImageControlProcessor restored;
            restored.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
            EXPECT_FLOAT_EQ(restored.getParameters().getParameter(MONO_ID)->getValue(), 1.0F);
            restored.setNonRealtime(offline);
            restored.prepareToPlay(TEST_SAMPLE_RATE, 37);
            auto restoredBuffer = makeBuffer({left, right});
            processBuffer(restored, restoredBuffer, 37, bypassMode == 2);
            for (int sample = 6000; sample < buffer.getNumSamples(); ++sample) {
                ASSERT_EQ(restoredBuffer.getSample(0, sample), buffer.getSample(0, sample));
                ASSERT_EQ(restoredBuffer.getSample(1, sample), buffer.getSample(1, sample));
            }
            restored.releaseResources();
            processor.releaseResources();
        }
    }
}

TEST(Mono, ResetInitializesTheFoldFromTheParameter)
{
    ImageControlProcessor processor;
    processor.prepareToPlay(TEST_SAMPLE_RATE, 64);
    for (const bool enabled : {true, false}) {
        setPlain(processor, MONO_ID, enabled ? 1.0F : 0.0F);
        processor.reset();
        const auto input = makeNoise(0.3F, 8192, 103);
        const std::vector<float> silence(input.size(), 0.0F);
        auto buffer = makeBuffer({input, silence});
        processBuffer(processor, buffer, 64);
        for (int sample = 0; sample < buffer.getNumSamples(); ++sample) {
            const float source = sample < processor.getLatencySamples()
                ? 0.0F
                : input[static_cast<std::size_t>(sample - processor.getLatencySamples())];
            ASSERT_EQ(buffer.getSample(0, sample), enabled ? source * 0.5F : source);
            ASSERT_EQ(buffer.getSample(1, sample), enabled ? source * 0.5F : 0.0F);
        }
    }
    processor.releaseResources();
}

TEST(Mono, HostParameterMetadataAndOlderStateDefaultsAreStable)
{
    ImageControlProcessor processor;
    auto* parameter = processor.getParameters().getParameter(MONO_ID);
    ASSERT_NE(parameter, nullptr);
    EXPECT_EQ(parameter->getName(100), "Mono");
    EXPECT_EQ(parameter->getVersionHint(), 5);
    EXPECT_EQ(static_cast<juce::AudioProcessor&>(processor).getParameters()[22], parameter);
    EXPECT_TRUE(parameter->isAutomatable());
    EXPECT_TRUE(parameter->isBoolean());
    EXPECT_TRUE(parameter->isDiscrete());
    EXPECT_EQ(parameter->getNumSteps(), 2);
    EXPECT_FLOAT_EQ(parameter->getDefaultValue(), 0.0F);
    EXPECT_EQ(parameter->getText(0.0F, 100), "Off");
    EXPECT_EQ(parameter->getText(1.0F, 100), "On");

    juce::MemoryBlock state;
    processor.getStateInformation(state);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(state.getData(), static_cast<int>(state.getSize()));
    ASSERT_NE(xml, nullptr);
    auto* monoState = xml->getChildByAttribute("id", MONO_ID);
    ASSERT_NE(monoState, nullptr);
    xml->removeChildElement(monoState, true);
    juce::AudioProcessor::copyXmlToBinary(*xml, state);
    setPlain(processor, MONO_ID, 1.0F);
    processor.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
    EXPECT_FLOAT_EQ(parameter->getValue(), 0.0F);
}

TEST(HostContracts, WidthAndRecoverAppendAfterEveryExistingParameterWithStableMetadata)
{
    ImageControlProcessor processor;
    const auto& hostParameters = static_cast<juce::AudioProcessor&>(processor).getParameters();
    ASSERT_EQ(hostParameters.size(), 48);
    EXPECT_EQ(hostParameters[19], processor.getParameters().getParameter(OUTPUT_GAIN_ID));
    EXPECT_EQ(hostParameters[20], processor.getParameters().getParameter(BYPASS_ID));
    EXPECT_EQ(hostParameters[21], processor.getParameters().getParameter(DELTA_ID));
    EXPECT_EQ(hostParameters[22], processor.getParameters().getParameter(MONO_ID));
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        EXPECT_EQ(
            hostParameters[static_cast<int>(crossover)],
            processor.getParameters().getParameter(crossoverParameterId(crossover))
        );
    }
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        const int first = 3 + static_cast<int>(band) * 4;
        EXPECT_EQ(hostParameters[first], processor.getParameters().getParameter(midGainParameterId(band)));
        EXPECT_EQ(hostParameters[first + 1], processor.getParameters().getParameter(sideGainParameterId(band)));
        EXPECT_EQ(hostParameters[first + 2], processor.getParameters().getParameter(panParameterId(band)));
        EXPECT_EQ(hostParameters[first + 3], processor.getParameters().getParameter(soloParameterId(band)));
        auto* width = processor.getParameters().getParameter(widthParameterId(band));
        auto* recover = processor.getParameters().getParameter(recoverParameterId(band));
        ASSERT_NE(width, nullptr);
        ASSERT_NE(recover, nullptr);
        EXPECT_EQ(hostParameters[23 + static_cast<int>(band)], width);
        EXPECT_EQ(hostParameters[27 + static_cast<int>(band)], recover);
        EXPECT_EQ(width->paramID, "band" + juce::String(band + 1) + "_width");
        EXPECT_EQ(recover->paramID, "band" + juce::String(band + 1) + "_recover");
        EXPECT_EQ(width->getVersionHint(), 6);
        EXPECT_EQ(recover->getVersionHint(), 7);
        EXPECT_EQ(width->getName(100), bandName(band) + ": Width");
        EXPECT_EQ(recover->getName(100), bandName(band) + ": Recover");
        EXPECT_FLOAT_EQ(width->getNormalisableRange().start, 0.0F);
        EXPECT_FLOAT_EQ(width->getNormalisableRange().end, WIDTH_MAX);
        EXPECT_FLOAT_EQ(width->getNormalisableRange().interval, 0.01F);
        EXPECT_FLOAT_EQ(recover->getNormalisableRange().start, 0.0F);
        EXPECT_FLOAT_EQ(recover->getNormalisableRange().end, 200.0F);
        EXPECT_FLOAT_EQ(recover->getNormalisableRange().interval, 1.0F);
        EXPECT_FLOAT_EQ(width->convertFrom0to1(width->getDefaultValue()), 1.0F);
        EXPECT_FLOAT_EQ(recover->convertFrom0to1(recover->getDefaultValue()), 0.0F);
        EXPECT_EQ(width->getCurrentValueAsText(), "1.00");
        EXPECT_EQ(recover->getCurrentValueAsText(), "0%");
        EXPECT_EQ(recover->getLabel(), "%");
        for (const auto* parameter : {width, recover}) {
            EXPECT_TRUE(parameter->isAutomatable());
            EXPECT_FALSE(parameter->isBoolean());
            EXPECT_FALSE(parameter->isDiscrete());
            EXPECT_EQ(parameter->getNumSteps(), juce::AudioProcessorParameter::getDefaultNumParameterSteps());
        }
    }
}

TEST(HostContracts, StatesWithoutWidthAndRecoverRestoreNeutralDefaultsRatherThanCurrentEdits)
{
    ImageControlProcessor processor;
    setPlain(processor, midGainParameterId(0), -12.0F);
    setPlain(processor, sideGainParameterId(0), 6.0F);
    juce::MemoryBlock state;
    processor.getStateInformation(state);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(state.getData(), static_cast<int>(state.getSize()));
    ASSERT_NE(xml, nullptr);
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        for (const auto& parameterId : {widthParameterId(band), recoverParameterId(band)}) {
            auto* child = xml->getChildByAttribute("id", parameterId);
            ASSERT_NE(child, nullptr);
            xml->removeChildElement(child, true);
        }
        setPlain(processor, widthParameterId(band), 0.0F);
        setPlain(processor, recoverParameterId(band), 100.0F);
    }
    juce::AudioProcessor::copyXmlToBinary(*xml, state);
    processor.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        EXPECT_FLOAT_EQ(plainValue(*processor.getParameters().getParameter(widthParameterId(band))), 1.0F);
        EXPECT_FLOAT_EQ(plainValue(*processor.getParameters().getParameter(recoverParameterId(band))), 0.0F);
    }
    EXPECT_NEAR(plainValue(*processor.getParameters().getParameter(midGainParameterId(0))), -12.0F, 0.01F);
    EXPECT_NEAR(plainValue(*processor.getParameters().getParameter(sideGainParameterId(0))), 6.0F, 0.01F);
}

TEST(HostContracts, FullBandParametersAppendAfterRecoverWithStableMetadata)
{
    ImageControlProcessor processor;
    const auto& hostParameters = static_cast<juce::AudioProcessor&>(processor).getParameters();
    ASSERT_EQ(hostParameters.size(), 48);
    const std::array<const char*, 3> ids {FULL_MID_ID, FULL_SIDE_ID, FULL_WIDTH_ID};
    const std::array<const char*, 3> names {"Full Band: Mid", "Full Band: Side", "Full Band: Width"};
    for (std::size_t index = 0; index < ids.size(); ++index) {
        auto* parameter = processor.getParameters().getParameter(ids.at(index));
        ASSERT_NE(parameter, nullptr);
        EXPECT_EQ(hostParameters[31 + static_cast<int>(index)], parameter);
        EXPECT_EQ(parameter->getVersionHint(), 8);
        EXPECT_EQ(parameter->getName(100), names.at(index));
        EXPECT_TRUE(parameter->isAutomatable());
        EXPECT_FALSE(parameter->isBoolean());
    }
    for (const auto* gainId : {FULL_MID_ID, FULL_SIDE_ID}) {
        const auto* gain = processor.getParameters().getParameter(gainId);
        EXPECT_FLOAT_EQ(gain->getNormalisableRange().start, BAND_GAIN_MIN_DB);
        EXPECT_FLOAT_EQ(gain->getNormalisableRange().end, BAND_GAIN_MAX_DB);
        // Optimized builds round the normalized default a few ulps away from 0 dB,
        // which the processor still applies as exactly unity gain.
        const float defaultDecibels = gain->convertFrom0to1(gain->getDefaultValue());
        EXPECT_NEAR(defaultDecibels, 0.0F, 1.0e-5F);
        EXPECT_TRUE(juce::exactlyEqual(bandGainFromDecibels(defaultDecibels), 1.0F));
        EXPECT_EQ(gain->getLabel(), "dB");
    }
    const auto* width = processor.getParameters().getParameter(FULL_WIDTH_ID);
    EXPECT_FLOAT_EQ(width->getNormalisableRange().start, 0.0F);
    EXPECT_FLOAT_EQ(width->getNormalisableRange().end, WIDTH_MAX);
    EXPECT_FLOAT_EQ(width->getNormalisableRange().interval, 0.01F);
    EXPECT_FLOAT_EQ(width->convertFrom0to1(width->getDefaultValue()), 1.0F);
    EXPECT_EQ(width->getCurrentValueAsText(), "1.00");
}

TEST(HostContracts, StatesWithoutFullBandRestoreNeutralDefaultsRatherThanCurrentEdits)
{
    ImageControlProcessor processor;
    setPlain(processor, midGainParameterId(2), -9.0F);
    juce::MemoryBlock state;
    processor.getStateInformation(state);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(state.getData(), static_cast<int>(state.getSize()));
    ASSERT_NE(xml, nullptr);
    for (const auto* parameterId : {FULL_MID_ID, FULL_SIDE_ID, FULL_WIDTH_ID}) {
        auto* child = xml->getChildByAttribute("id", parameterId);
        ASSERT_NE(child, nullptr);
        xml->removeChildElement(child, true);
    }
    juce::AudioProcessor::copyXmlToBinary(*xml, state);
    setPlain(processor, FULL_MID_ID, -12.0F);
    setPlain(processor, FULL_SIDE_ID, 6.0F);
    setPlain(processor, FULL_WIDTH_ID, 0.0F);
    processor.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
    // The restored gains may sit a few ulps from 0 dB in optimized builds, and still apply exactly unity gain.
    for (const auto* gainId : {FULL_MID_ID, FULL_SIDE_ID}) {
        const float restored = plainValue(*processor.getParameters().getParameter(gainId));
        EXPECT_NEAR(restored, 0.0F, 1.0e-5F);
        EXPECT_TRUE(juce::exactlyEqual(bandGainFromDecibels(restored), 1.0F));
    }
    EXPECT_FLOAT_EQ(plainValue(*processor.getParameters().getParameter(FULL_WIDTH_ID)), 1.0F);
    EXPECT_NEAR(plainValue(*processor.getParameters().getParameter(midGainParameterId(2))), -9.0F, 0.01F);
}

/// Phase and Slope append after the full-band parameters with hint 9, as choices that hosts never automate,
/// because Phase changes the latency and Slope the filter topology.
/// They default to linear-phase mode and the 24 dB slope, so older projects sound the same.
TEST(HostContracts, PhaseAndSlopeAppendAfterFullBandAsNonAutomatableChoices)
{
    ImageControlProcessor processor;
    const auto& hostParameters = static_cast<juce::AudioProcessor&>(processor).getParameters();
    ASSERT_EQ(hostParameters.size(), 48);
    const std::array<const char*, 2> ids {PHASE_ID, SLOPE_ID};
    const std::array<const char*, 2> names {"Phase", "Slope"};
    const std::array<std::array<const char*, 2>, 2> choices {{{"Linear", "Minimum"}, {"24 dB/oct", "48 dB/oct"}}};
    for (std::size_t index = 0; index < ids.size(); ++index) {
        auto* parameter = processor.getParameters().getParameter(ids.at(index));
        ASSERT_NE(parameter, nullptr);
        EXPECT_EQ(hostParameters[34 + static_cast<int>(index)], parameter);
        EXPECT_EQ(parameter->getVersionHint(), 9);
        EXPECT_EQ(parameter->getName(100), names.at(index));
        EXPECT_FALSE(parameter->isAutomatable());
        EXPECT_TRUE(parameter->isDiscrete());
        EXPECT_EQ(parameter->getNumSteps(), 2);
        EXPECT_FLOAT_EQ(parameter->getDefaultValue(), 0.0F);
        EXPECT_EQ(parameter->getText(0.0F, 100), choices.at(index).at(0));
        EXPECT_EQ(parameter->getText(1.0F, 100), choices.at(index).at(1));
    }
}

/// A host state saved before Phase and Slope existed restores linear-phase mode and the 24 dB slope,
/// rather than keeping the current edits, and reports the linear-phase latency again.
TEST(HostContracts, StatesWithoutPhaseRestoreLinearPhaseAndItsLatency)
{
    ImageControlProcessor processor;
    processor.prepareToPlay(48'000.0, 512);
    const int linearLatency = processor.getLatencySamples();
    EXPECT_EQ(linearLatency, 4096 + PARTITION_SIZE);
    juce::MemoryBlock state;
    processor.getStateInformation(state);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(state.getData(), static_cast<int>(state.getSize()));
    ASSERT_NE(xml, nullptr);
    for (const auto* parameterId : {PHASE_ID, SLOPE_ID}) {
        auto* child = xml->getChildByAttribute("id", parameterId);
        ASSERT_NE(child, nullptr);
        xml->removeChildElement(child, true);
    }
    juce::AudioProcessor::copyXmlToBinary(*xml, state);
    setPlain(processor, PHASE_ID, 1.0F);
    setPlain(processor, SLOPE_ID, 1.0F);
    EXPECT_EQ(processor.getLatencySamples(), 0);
    EXPECT_DOUBLE_EQ(processor.getTailLengthSeconds(), 0.0);
    processor.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
    EXPECT_FLOAT_EQ(plainValue(*processor.getParameters().getParameter(PHASE_ID)), 0.0F);
    EXPECT_FLOAT_EQ(plainValue(*processor.getParameters().getParameter(SLOPE_ID)), 0.0F);
    EXPECT_EQ(processor.getLatencySamples(), linearLatency);
    EXPECT_GT(processor.getTailLengthSeconds(), 0.0);
    processor.releaseResources();
}

TEST(Mono, FoldsAfterAllBandProcessingSolosOutputGainAndDelta)
{
    for (const bool offline : {false, true}) {
        for (const bool delta : {false, true}) {
            ImageControlProcessor stereoProcessor;
            ImageControlProcessor monoProcessor;
            setPlain(monoProcessor, MONO_ID, 1.0F);
            for (auto* processor : {&stereoProcessor, &monoProcessor}) {
                processor->setNonRealtime(offline);
                setPlain(*processor, midGainParameterId(1), -6.0F);
                setPlain(*processor, sideGainParameterId(1), 3.0F);
                setPlain(*processor, widthParameterId(1), 0.3F);
                setPlain(*processor, recoverParameterId(1), 65.0F);
                setPlain(*processor, panParameterId(1), -70.0F);
                setPlain(*processor, soloParameterId(1), 1.0F);
                setPlain(*processor, midGainParameterId(3), 4.0F);
                setPlain(*processor, panParameterId(3), 40.0F);
                setPlain(*processor, soloParameterId(3), 1.0F);
                setPlain(*processor, OUTPUT_GAIN_ID, 3.0F);
                setPlain(*processor, DELTA_ID, delta ? 1.0F : 0.0F);
                processor->prepareToPlay(TEST_SAMPLE_RATE, 37);
            }
            const auto left = makeNoise(0.3F, 16'384, 101);
            const auto right = makeNoise(0.3F, 16'384, 102);
            auto stereo = makeBuffer({left, right});
            auto mono = makeBuffer({left, right});
            processBuffer(stereoProcessor, stereo, 37);
            processBuffer(monoProcessor, mono, 37);
            EXPECT_GT(rms(channelOf(stereo, 0).subspan(6000)), 0.01);
            for (int sample = 0; sample < mono.getNumSamples(); ++sample) {
                const float expected = (stereo.getSample(0, sample) + stereo.getSample(1, sample)) * 0.5F;
                ASSERT_EQ(mono.getSample(0, sample), expected);
                ASSERT_EQ(mono.getSample(1, sample), expected);
            }
            stereoProcessor.releaseResources();
            monoProcessor.releaseResources();
        }
    }
}

TEST(Mono, MonoInputIsUnaffectedAndStereoMetersStayIndependent)
{
    ImageControlProcessor monoProcessor;
    const auto monoLayout = juce::AudioChannelSet::mono();
    ASSERT_TRUE(monoProcessor.setBusesLayout({{monoLayout}, {monoLayout}}));
    setPlain(monoProcessor, MONO_ID, 1.0F);
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        setPlain(monoProcessor, widthParameterId(band), 0.0F);
        setPlain(monoProcessor, recoverParameterId(band), 100.0F);
    }
    monoProcessor.prepareToPlay(TEST_SAMPLE_RATE, 37);
    const auto input = makeNoise(0.5F, 16'384, 97);
    auto monoBuffer = makeBuffer({input});
    processBuffer(monoProcessor, monoBuffer, 37);
    for (int sample = monoProcessor.getLatencySamples(); sample < monoBuffer.getNumSamples(); ++sample) {
        ASSERT_EQ(
            monoBuffer.getSample(0, sample), input[static_cast<std::size_t>(sample - monoProcessor.getLatencySamples())]
        );
    }
    monoProcessor.releaseResources();

    ImageControlProcessor stereoProcessor;
    setPlain(stereoProcessor, MONO_ID, 1.0F);
    stereoProcessor.setCorrelationEnabled(true);
    stereoProcessor.prepareToPlay(TEST_SAMPLE_RATE, 256);
    std::vector<float> inverted(input.size());
    std::ranges::transform(input, inverted.begin(), [](const float value) { return -value; });
    auto stereo = makeBuffer({input, inverted});
    processBuffer(stereoProcessor, stereo, 256);
    for (const float value : stereoProcessor.getBandCorrelations()) {
        EXPECT_NEAR(value, -1.0F, 1.0e-6F);
    }
    EXPECT_EQ(stereo.getSample(0, 12'000), 0.0F);
    EXPECT_EQ(stereo.getSample(1, 12'000), 0.0F);
    stereoProcessor.releaseResources();
}

TEST(Mono, DeltaFoldsAfterDifferenceAndDisablingRestoresStereo)
{
    ImageControlProcessor processor;
    processor.prepareToPlay(TEST_SAMPLE_RATE, 64);
    setPlain(processor, OUTPUT_GAIN_ID, 6.0F);
    setPlain(processor, DELTA_ID, 1.0F);
    setPlain(processor, MONO_ID, 1.0F);
    const auto left = makeNoise(0.3F, 16'384, 89);
    const auto right = makeNoise(0.3F, 16'384, 90);
    auto buffer = makeBuffer({left, right});
    processBuffer(processor, buffer, 64);
    const float differenceGain = outputGainFromDecibels(6.0F) - 1.0F;
    for (int sample = 6000; sample < buffer.getNumSamples(); ++sample) {
        const auto source = static_cast<std::size_t>(sample - processor.getLatencySamples());
        const float expected = (left[source] + right[source]) * 0.5F * differenceGain;
        ASSERT_NEAR(buffer.getSample(0, sample), expected, 2.0e-6F);
        ASSERT_EQ(buffer.getSample(0, sample), buffer.getSample(1, sample));
    }
    setPlain(processor, MONO_ID, 0.0F);
    setPlain(processor, BYPASS_ID, 1.0F);
    buffer = makeBuffer({left, right});
    processBuffer(processor, buffer, 64);
    for (int sample = 6000; sample < buffer.getNumSamples(); ++sample) {
        const auto source = static_cast<std::size_t>(sample - processor.getLatencySamples());
        ASSERT_EQ(buffer.getSample(0, sample), left[source]);
        ASSERT_EQ(buffer.getSample(1, sample), right[source]);
    }
    processor.releaseResources();
}

TEST(Mono, TogglingUsesASampleRateAwareRampAndPostAnalysisReceivesTheFinalOutput)
{
    for (const double rate : {48'000.0, 96'000.0}) {
        for (const bool tapOutput : {false, true}) {
            ImageControlProcessor processor;
            processor.getAnalyzerFifo().setTap(tapOutput);
            processor.prepareToPlay(rate, 64);
            const int rampSamples = static_cast<int>(rate * GAIN_SMOOTHING_SECONDS);
            juce::AudioBuffer<float> warm(2, processor.getLatencySamples() + rampSamples);
            for (int sample = 0; sample < warm.getNumSamples(); ++sample) {
                warm.setSample(0, sample, 0.5F);
                warm.setSample(1, sample, -0.5F);
            }
            processBuffer(processor, warm, 64);
            std::vector<float> left(ANALYZER_FIFO_FRAMES);
            std::vector<float> right(ANALYZER_FIFO_FRAMES);
            processor.getAnalyzerFifo().pop(left, right);
            for (const bool enabled : {true, false}) {
                setPlain(processor, MONO_ID, enabled ? 1.0F : 0.0F);
                juce::AudioBuffer<float> block(2, rampSamples + 64);
                for (int sample = 0; sample < block.getNumSamples(); ++sample) {
                    block.setSample(0, sample, 0.5F);
                    block.setSample(1, sample, -0.5F);
                }
                processBuffer(processor, block, 64);
                EXPECT_NEAR(block.getSample(0, 0), enabled ? 0.5F : 0.0F, 0.001F);
                EXPECT_EQ(block.getSample(0, rampSamples), enabled ? 0.0F : 0.5F);
                for (int sample = 1; sample < block.getNumSamples(); ++sample) {
                    EXPECT_LE(std::abs(block.getSample(0, sample) - block.getSample(0, sample - 1)), 0.001F);
                }
                const int frames = processor.getAnalyzerFifo().pop(left, right);
                ASSERT_EQ(frames, block.getNumSamples());
                for (int sample = 0; sample < frames; ++sample) {
                    const auto index = static_cast<std::size_t>(sample);
                    ASSERT_EQ(left[index], tapOutput ? block.getSample(0, sample) : 0.5F);
                    ASSERT_EQ(right[index], tapOutput ? block.getSample(1, sample) : -0.5F);
                }
            }
            processor.releaseResources();
        }
    }
}

TEST(HostContracts, NeutralAudioRemainsExactAcrossRatesAndIrregularBlocks)
{
    for (const double rate : {44'100.0, 48'000.0, 88'200.0, 96'000.0, 192'000.0}) {
        for (const int blockSize : {1, 37, 511, 4097}) {
            ImageControlProcessor processor;
            processor.setNonRealtime(true);
            processor.prepareToPlay(rate, blockSize);
            const int latency = processor.getLatencySamples();
            const auto count = static_cast<std::size_t>(latency) + 1025;
            const auto left = makeNoise(0.5F, count, 87);
            const auto right = makeNoise(0.5F, count, 88);
            auto buffer = makeBuffer({left, right});
            processBuffer(processor, buffer, blockSize);
            for (int sample = 0; sample < buffer.getNumSamples(); ++sample) {
                const auto source = static_cast<std::size_t>(std::max(0, sample - latency));
                ASSERT_EQ(buffer.getSample(0, sample), sample < latency ? 0.0F : left[source]);
                ASSERT_EQ(buffer.getSample(1, sample), sample < latency ? 0.0F : right[source]);
            }
            processor.releaseResources();
        }
    }
}

TEST(HostContracts, EmptyBlocksAndRepeatedLayoutPreparationAreSafe)
{
    ImageControlProcessor processor;
    processor.reset();
    for (const int channels : {1, 2, 1, 2}) {
        const auto layout = channels == 1 ? juce::AudioChannelSet::mono() : juce::AudioChannelSet::stereo();
        ASSERT_TRUE(processor.setBusesLayout({{layout}, {layout}}));
        processor.prepareToPlay(TEST_SAMPLE_RATE, 1);
        juce::AudioBuffer<float> empty(channels, 0);
        juce::MidiBuffer midi;
        processor.processBlock(empty, midi);
        processor.reset();
        processor.releaseResources();
    }
}

TEST(ParameterNotifications, RejectedValuesNeverReachListenersOrAttachments)
{
    ImageControlProcessor processor;
    auto& pan = *processor.getParameters().getParameter(panParameterId(0));
    auto& solo = *processor.getParameters().getParameter(soloParameterId(0));
    juce::Slider slider;
    juce::ToggleButton button;
    const juce::SliderParameterAttachment sliderAttachment(pan, slider);
    const juce::ButtonParameterAttachment buttonAttachment(solo, button);
    ParameterValueListener panListener;
    ParameterValueListener soloListener;
    pan.addListener(&panListener);
    solo.addListener(&soloListener);
    pan.setValueNotifyingHost(pan.convertTo0to1(40.0F));
    solo.setValueNotifyingHost(1.0F);
    ASSERT_EQ(panListener.notifications, 1);
    ASSERT_EQ(soloListener.notifications, 1);
    for (const float invalid :
         {
             std::numeric_limits<float>::quiet_NaN(),
             std::numeric_limits<float>::infinity(),
             -std::numeric_limits<float>::infinity(),
         })
    {
        pan.setValueNotifyingHost(invalid);
        solo.setValueNotifyingHost(invalid);
        pan.sendValueChangedMessageToListeners(invalid);
        solo.sendValueChangedMessageToListeners(invalid);
        EXPECT_NEAR(slider.getValue(), 40.0, 0.001);
        EXPECT_TRUE(button.getToggleState());
        EXPECT_TRUE(std::isfinite(pan.getValue()));
        EXPECT_FLOAT_EQ(solo.getValue(), 1.0F);
    }
    EXPECT_EQ(panListener.notifications, 1);
    EXPECT_EQ(soloListener.notifications, 1);
    EXPECT_TRUE(panListener.allFinite);
    EXPECT_TRUE(soloListener.allFinite);
    pan.removeListener(&panListener);
    solo.removeListener(&soloListener);
}
/// All original parameters precede the neutral routing switches in band order.
TEST(HostContracts, BandRoutingAppendsAutomatableSwitches)
{
    ImageControlProcessor processor;
    const auto& parameters = processor.getParameters();
    int index = 36;
    for (int band = 1; band <= 4; ++band) {
        for (const auto* suffix : {"_swap", "_invert_left", "_invert_right"}) {
            const auto* parameter = parameters.getParameter("band" + juce::String(band) + suffix);
            ASSERT_NE(parameter, nullptr);
            EXPECT_EQ(parameter->getParameterIndex(), index++);
            EXPECT_EQ(parameter->getVersionHint(), 10);
            EXPECT_FLOAT_EQ(parameter->getDefaultValue(), 0.0F);
            EXPECT_TRUE(parameter->isAutomatable());
        }
    }
}

/// Routing precedes band trims and recovery, even when automated after preparation.
TEST(HostContracts, BandRoutingPrecedesRecoveryAndIgnoresMonoInput)
{
    plugin_shared::test::expectBandRouting<ImageControlProcessor>(recoverParameterId(1), false);
}

/// Delta subtracts the unrouted solo and returns to exact silence after releasing all switches.
TEST(HostContracts, BandRoutingGlidesAgainstDryDelta)
{
    plugin_shared::test::expectRoutingDelta<ImageControlProcessor>(PARTITION_SIZE);
}
}  // namespace esgrove::image_control::test
