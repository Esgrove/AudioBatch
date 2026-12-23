/// Declares the analytical test signals of the MS Control tests:
/// stereo sums of sines whose Mid and Side are known, and helpers that copy and compare buffers.

#pragma once

#include <juce_audio_basics/juce_audio_basics.h>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <numbers>

namespace esgrove::ms_control::test
{
/// Sample rate of the processing tests.
constexpr double TEST_SAMPLE_RATE {48'000.0};

/// Returns the left channel of the analytical test signal at a sample index.
/// The left and right channels share one tone and differ in another, so both Mid and Side are non-zero.
inline float analyticalLeft(const int sample)
{
    const auto phase = static_cast<double>(sample) / TEST_SAMPLE_RATE * 2.0 * std::numbers::pi;
    return static_cast<float>(0.4 * std::sin(220.0 * phase) + 0.25 * std::sin(1370.0 * phase));
}

/// Returns the right channel of the analytical test signal at a sample index.
inline float analyticalRight(const int sample)
{
    const auto phase = static_cast<double>(sample) / TEST_SAMPLE_RATE * 2.0 * std::numbers::pi;
    return static_cast<float>(0.4 * std::sin(220.0 * phase) - 0.3 * std::cos(530.0 * phase));
}

/// Fills a buffer of one or two channels with the analytical test signal, starting at a sample index.
/// A one-channel buffer gets the left channel.
inline juce::AudioBuffer<float> analyticalBuffer(const int channels, const int samples, const int firstSample = 0)
{
    juce::AudioBuffer<float> buffer(channels, samples);
    for (int sample = 0; sample < samples; ++sample) {
        buffer.setSample(0, sample, analyticalLeft(firstSample + sample));
        if (channels > 1) {
            buffer.setSample(1, sample, analyticalRight(firstSample + sample));
        }
    }
    return buffer;
}

/// Returns whether two buffers have the same shape and the same bits in every sample.
inline bool bitIdentical(const juce::AudioBuffer<float>& first, const juce::AudioBuffer<float>& second)
{
    if (first.getNumChannels() != second.getNumChannels() || first.getNumSamples() != second.getNumSamples()) {
        return false;
    }
    for (int channel = 0; channel < first.getNumChannels(); ++channel) {
        for (int sample = 0; sample < first.getNumSamples(); ++sample) {
            if (std::bit_cast<std::uint32_t>(first.getSample(channel, sample))
                != std::bit_cast<std::uint32_t>(second.getSample(channel, sample)))
            {
                return false;
            }
        }
    }
    return true;
}

/// Returns the largest change between neighbouring samples of any channel.
inline float largestStep(const juce::AudioBuffer<float>& buffer)
{
    float largest {0.0F};
    for (int channel = 0; channel < buffer.getNumChannels(); ++channel) {
        for (int sample = 1; sample < buffer.getNumSamples(); ++sample) {
            largest = std::max(
                largest, std::abs(buffer.getSample(channel, sample) - buffer.getSample(channel, sample - 1))
            );
        }
    }
    return largest;
}
}  // namespace esgrove::ms_control::test
