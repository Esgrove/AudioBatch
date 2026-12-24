/// Shared processor contracts for band routing and the transition from version three sounds.
#pragma once

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>

#include <algorithm>
#include <cmath>

namespace esgrove::plugin_shared::test
{
/// Inserts the neutral switches in the alphabetical order of a saved sound.
inline juce::String withNeutralRouting(juce::String document)
{
    document = document.replace("version=\"3\"", "version=\"4\"");
    for (int band = 1; band <= 4; ++band) {
        const auto prefix = "<Param id=\"band" + juce::String(band) + "_";
        const auto neutral = juce::String(R"(" value="0.0"/>)");
        document = document
                       .replace(
                           prefix + "mid",
                           prefix + "invert_left" + neutral + prefix + "invert_right" + neutral + prefix + "mid"
                       )
                       .replace(prefix + "width", prefix + "swap" + neutral + prefix + "width");
    }
    return document;
}

/// Writes plain values through the host automation interface.
template<typename Processor>
void setRoutingParameter(Processor& processor, const juce::String& parameterId, const float value)
{
    auto* parameter = processor.getParameters().getParameter(parameterId);
    ASSERT_NE(parameter, nullptr) << parameterId;
    parameter->setValueNotifyingHost(parameter->convertTo0to1(value));
}

/// Tests routing on a soloed band against routing the input before the same linear filters.
/// A partly narrowed band exercises ordinary Side and recovery from both quadrature signals.
template<typename Processor>
void expectRoutedLayout(
    const juce::String& recoverId,
    const bool monoToStereo,
    const bool offline,
    const bool minimum,
    const bool mono
)
{
    Processor routed;
    Processor reference;
    const int outputs = mono && !monoToStereo ? 1 : 2;
    for (auto* processor : {&routed, &reference}) {
        processor->setNonRealtime(offline);
        processor->setPlayConfigDetails(mono ? 1 : 2, outputs, 48'000.0, 256);
        setRoutingParameter(*processor, "phase", minimum ? 1.0F : 0.0F);
        setRoutingParameter(*processor, "band2_solo", 1.0F);
        setRoutingParameter(*processor, "band2_width", 0.4F);
        setRoutingParameter(*processor, "band2_mid", -6.0F);
        setRoutingParameter(*processor, recoverId, 100.0F);
        processor->prepareToPlay(48'000.0, 256);
    }
    setRoutingParameter(routed, "band2_swap", 1.0F);
    setRoutingParameter(routed, "band2_invert_left", 1.0F);
    setRoutingParameter(routed, "band1_invert_right", 1.0F);
    juce::MidiBuffer midi;
    float error = 0.0F;
    float peak = 0.0F;
    for (int block = 0; block < 64; ++block) {
        juce::AudioBuffer<float> actual(outputs, 256);
        juce::AudioBuffer<float> expected(outputs, 256);
        for (int sample = 0; sample < 256; ++sample) {
            const float angle = static_cast<float>(block * 256 + sample) * 0.04F;
            const float left = std::sin(angle);
            const float right = 0.3F * std::cos(angle);
            actual.setSample(0, sample, left);
            expected.setSample(0, sample, mono ? left : -right);
            if (outputs == 2) {
                actual.setSample(1, sample, right);
                expected.setSample(1, sample, left);
            }
        }
        routed.processBlock(actual, midi);
        reference.processBlock(expected, midi);
        if (block >= 48) {
            peak = std::max(peak, expected.getMagnitude(0, 256));
            for (int channel = 0; channel < outputs; ++channel) {
                actual.addFrom(channel, 0, expected, channel, 0, 256, -1.0F);
            }
            error = std::max(error, actual.getMagnitude(0, 256));
        }
    }
    EXPECT_GT(peak, 0.01F);
    EXPECT_LE(error, mono ? 0.0F : 2.0e-5F);
}

/// Exercises each supported input layout in both phase modes, online and offline.
template<typename Processor>
void expectBandRouting(const juce::String& recoverId, const bool monoToStereo)
{
    for (const bool offline : {false, true}) {
        for (const bool minimum : {false, true}) {
            expectRoutedLayout<Processor>(recoverId, false, offline, minimum, false);
            expectRoutedLayout<Processor>(recoverId, false, offline, minimum, true);
            if (monoToStereo) {
                expectRoutedLayout<Processor>(recoverId, true, offline, minimum, true);
            }
        }
    }
}

/// Checks the signed change against the original right channel, including the halfway point of a 20 ms glide.
/// Solo holds the split open so the minimum-phase topology itself does not crossfade during the measurement.
template<typename Processor>
void expectRoutingDelta(const int bufferedSamples)
{
    for (const bool minimum : {false, true}) {
        Processor processor;
        setRoutingParameter(processor, "phase", minimum ? 1.0F : 0.0F);
        setRoutingParameter(processor, "band1_solo", 1.0F);
        setRoutingParameter(processor, "delta", 1.0F);
        processor.prepareToPlay(48'000.0, 256);
        juce::MidiBuffer midi;
        juce::AudioBuffer<float> buffer(2, 256);
        const auto render = [&] {
            juce::FloatVectorOperations::fill(buffer.getWritePointer(0), 0.25F, 256);
            juce::FloatVectorOperations::fill(buffer.getWritePointer(1), 0.5F, 256);
            processor.processBlock(buffer, midi);
        };
        for (int block = 0; block < 64; ++block) {
            render();
        }
        setRoutingParameter(processor, "band1_invert_right", 1.0F);
        const int halfway = 480 + (minimum ? 0 : bufferedSamples);
        for (int block = 0; block < 6; ++block) {
            render();
            if (block == halfway / 256) {
                EXPECT_NEAR(buffer.getSample(1, halfway % 256 - 1), -0.5F, 0.002F);
            }
        }
        EXPECT_NEAR(buffer.getSample(0, 255), 0.0F, 0.0001F);
        EXPECT_NEAR(buffer.getSample(1, 255), -1.0F, 0.0001F);
        // The switch alone must keep the split active once Solo releases.
        setRoutingParameter(processor, "band1_solo", 0.0F);
        for (int block = 0; block < 8; ++block) {
            render();
        }
        EXPECT_NEAR(buffer.getSample(1, 255), -1.0F, 0.0001F);
        setRoutingParameter(processor, "band1_invert_right", 0.0F);
        for (int block = 0; block < 8; ++block) {
            render();
        }
        EXPECT_FLOAT_EQ(buffer.getMagnitude(0, 256), 0.0F);
    }
}
}  // namespace esgrove::plugin_shared::test
