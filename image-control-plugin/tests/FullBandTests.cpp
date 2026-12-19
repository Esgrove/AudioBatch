/// Tests the full-band Mid, Side, and Width stage that acts on the band sum before output gain and Delta.
/// Expectations come from the Mid/Side equations of the delayed input, and neutral settings stay bit-exact.

#include "dsp/MultibandImager.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "tests/ProcessorTestSupport.h"
#include "tests/TestSignals.h"

#include <gtest/gtest.h>

#include <juce_audio_basics/juce_audio_basics.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <functional>
#include <span>
#include <vector>

namespace esgrove::image_control::test
{
namespace
{
/// Samples in each test signal, long enough for the latency, a control glide, and settled output.
constexpr int SIGNAL_SAMPLES {20'000};
/// First sample compared against settled expectations, past the latency and every control glide.
constexpr int SETTLED_START {12'000};
/// Irregular host block size, so control changes and partitions do not line up.
constexpr int BLOCK_SIZE {37};
/// Tolerance for comparing the summed band filters with the delayed input, well above their rounding.
constexpr float BAND_SUM_TOLERANCE {1.0e-4F};

/// Processes a buffer through the imager in fixed irregular blocks.
void processImager(MultibandImager& imager, juce::AudioBuffer<float>& buffer)
{
    for (int start = 0; start < buffer.getNumSamples(); start += BLOCK_SIZE) {
        juce::AudioBuffer<float> block(
            buffer.getArrayOfWritePointers(),
            buffer.getNumChannels(),
            start,
            std::min(BLOCK_SIZE, buffer.getNumSamples() - start)
        );
        imager.process(block);
    }
}

/// Returns pans of the same value for every band.
BandPans uniformPans(const float pan)
{
    BandPans pans {};
    pans.fill(pan);
    return pans;
}

/// Checks settled stereo output against the delayed input with its Mid and Side scaled.
void expectScaledMidSide(
    const juce::AudioBuffer<float>& output,
    const std::vector<float>& left,
    const std::vector<float>& right,
    const int latency,
    const float midScale,
    const float sideScale
)
{
    for (int sample = SETTLED_START; sample < output.getNumSamples(); ++sample) {
        const auto source = static_cast<std::size_t>(sample - latency);
        const float mid = (left[source] + right[source]) * 0.5F * midScale;
        const float side = (left[source] - right[source]) * 0.5F * sideScale;
        ASSERT_NEAR(output.getSample(0, sample), mid + side, BAND_SUM_TOLERANCE) << "sample " << sample;
        ASSERT_NEAR(output.getSample(1, sample), mid - side, BAND_SUM_TOLERANCE) << "sample " << sample;
    }
}

/// Checks that output from a start sample is the delayed input bit for bit.
void expectExactDelay(
    const juce::AudioBuffer<float>& output,
    const std::vector<std::vector<float>>& input,
    const int latency,
    const int start
)
{
    for (int channel = 0; channel < output.getNumChannels(); ++channel) {
        for (int sample = std::max(start, latency); sample < output.getNumSamples(); ++sample) {
            const auto source = static_cast<std::size_t>(sample - latency);
            ASSERT_EQ(output.getSample(channel, sample), input.at(static_cast<std::size_t>(channel))[source])
                << "channel " << channel << " sample " << sample;
        }
    }
}
}  // namespace

/// Side and Width multiply as one Side scale, and Mid scales independently, with centred and panned bands.
TEST(FullBand, MidSideAndWidthScaleTheBandSum)
{
    const auto left = makeNoise(0.4F, SIGNAL_SAMPLES, 201);
    const auto right = makeNoise(0.4F, SIGNAL_SAMPLES, 202);
    // Hard right pans move every band into the right channel before the full-band stage sees the sum.
    const std::vector<float> pannedLeft(left.size(), 0.0F);
    std::vector<float> pannedRight(left.size());
    std::ranges::transform(left, right, pannedRight.begin(), std::plus {});
    for (const bool panned : {false, true}) {
        SCOPED_TRACE(panned);
        auto buffer = makeBuffer({left, right});
        MultibandImager imager;
        imager.setPans(uniformPans(panned ? 1.0F : 0.0F));
        imager.setFullBand(0.5F, 2.0F, 0.75F);
        imager.prepare(TEST_SAMPLE_RATE, 2, DEFAULT_CROSSOVERS);
        processImager(imager, buffer);
        expectScaledMidSide(
            buffer, panned ? pannedLeft : left, panned ? pannedRight : right, imager.getLatencySamples(), 0.5F, 1.5F
        );
    }
}

/// The panned path converts the summed channels back to Mid and Side, so zero full-band Side gives equal channels.
TEST(FullBand, ZeroSideFoldsPannedBandsToEqualChannels)
{
    auto buffer = makeBuffer({makeNoise(0.4F, SIGNAL_SAMPLES, 203), makeNoise(0.4F, SIGNAL_SAMPLES, 204)});
    MultibandImager imager;
    imager.setPans(uniformPans(0.6F));
    imager.setFullBand(1.0F, 0.0F, 1.0F);
    imager.prepare(TEST_SAMPLE_RATE, 2, DEFAULT_CROSSOVERS);
    processImager(imager, buffer);
    for (int sample = 0; sample < buffer.getNumSamples(); ++sample) {
        ASSERT_EQ(buffer.getSample(0, sample), buffer.getSample(1, sample)) << "sample " << sample;
    }
    EXPECT_GT(rms(channelOf(buffer, 0).subspan(SETTLED_START)), 0.1);

    auto widthOff = makeBuffer({makeNoise(0.4F, SIGNAL_SAMPLES, 205), makeNoise(0.4F, SIGNAL_SAMPLES, 206)});
    MultibandImager narrowed;
    narrowed.setPans(uniformPans(-0.3F));
    narrowed.setFullBand(1.0F, 1.0F, 0.0F);
    narrowed.prepare(TEST_SAMPLE_RATE, 2, DEFAULT_CROSSOVERS);
    processImager(narrowed, widthOff);
    for (int sample = 0; sample < widthOff.getNumSamples(); ++sample) {
        ASSERT_EQ(widthOff.getSample(0, sample), widthOff.getSample(1, sample)) << "sample " << sample;
    }
}

/// Returning every full-band control to unity restores the exact neutral copy after the glide.
TEST(FullBand, ReturningToUnityRestoresTheBitExactPassThrough)
{
    constexpr int changed = 8000;
    const std::vector<std::vector<float>> input {
        makeNoise(0.8F, SIGNAL_SAMPLES, 207),
        makeNoise(0.8F, SIGNAL_SAMPLES, 208),
    };
    auto buffer = makeBuffer(input);
    MultibandImager imager;
    imager.setFullBand(0.5F, 0.25F, 1.5F);
    imager.prepare(TEST_SAMPLE_RATE, 2, DEFAULT_CROSSOVERS);
    juce::AudioBuffer<float> first(buffer.getArrayOfWritePointers(), 2, 0, changed);
    juce::AudioBuffer<float> second(buffer.getArrayOfWritePointers(), 2, changed, SIGNAL_SAMPLES - changed);
    processImager(imager, first);
    imager.setFullBand(1.0F, 1.0F, 1.0F);
    processImager(imager, second);
    const int settled = changed + static_cast<int>(GAIN_SMOOTHING_SECONDS * TEST_SAMPLE_RATE) + 2 * PARTITION_SIZE;
    expectExactDelay(buffer, input, imager.getLatencySamples(), settled);
}

/// Mono input has no Side, so full-band Side and Width keep it exact while full-band Mid scales it.
TEST(FullBand, MonoInputUsesOnlyTheFullBandMid)
{
    const std::vector<std::vector<float>> input {makeNoise(0.8F, SIGNAL_SAMPLES, 209)};
    auto sideOnly = makeBuffer(input);
    MultibandImager imager;
    imager.setFullBand(1.0F, 0.0F, 2.0F);
    imager.prepare(TEST_SAMPLE_RATE, 1, DEFAULT_CROSSOVERS);
    processImager(imager, sideOnly);
    expectExactDelay(sideOnly, input, imager.getLatencySamples(), 0);

    auto halved = makeBuffer(input);
    MultibandImager midImager;
    midImager.setFullBand(0.5F, 1.0F, 1.0F);
    midImager.prepare(TEST_SAMPLE_RATE, 1, DEFAULT_CROSSOVERS);
    processImager(midImager, halved);
    const int latency = midImager.getLatencySamples();
    for (int sample = SETTLED_START; sample < halved.getNumSamples(); ++sample) {
        const float expected = input[0][static_cast<std::size_t>(sample - latency)] * 0.5F;
        ASSERT_NEAR(halved.getSample(0, sample), expected, BAND_SUM_TOLERANCE) << "sample " << sample;
    }
}

/// Delta subtracts the delayed input from the output after the full-band stage, so removed Side is what remains.
TEST(FullBand, DeltaCarriesWhatTheFullBandStageChanged)
{
    const auto left = makeNoise(0.4F, SIGNAL_SAMPLES, 210);
    const auto right = makeNoise(0.4F, SIGNAL_SAMPLES, 211);
    auto buffer = makeBuffer({left, right});
    MultibandImager imager;
    imager.setFullBand(1.0F, 0.0F, 1.0F);
    imager.setDelta(true);
    imager.prepare(TEST_SAMPLE_RATE, 2, DEFAULT_CROSSOVERS);
    processImager(imager, buffer);
    // The processed output keeps only Mid, so the difference is the negated input Side.
    expectScaledMidSide(buffer, left, right, imager.getLatencySamples(), 0.0F, -1.0F);
}

/// The processor applies automation of all three controls in real time and offline, and bypass is neutral.
TEST(FullBand, ProcessorAppliesAutomationAndBypassIsNeutral)
{
    const std::vector<std::vector<float>> input {
        makeNoise(0.4F, SIGNAL_SAMPLES, 212),
        makeNoise(0.4F, SIGNAL_SAMPLES, 213),
    };
    for (const bool offline : {false, true}) {
        SCOPED_TRACE(offline);
        ImageControlProcessor processor;
        processor.setNonRealtime(offline);
        processor.prepareToPlay(TEST_SAMPLE_RATE, BLOCK_SIZE);
        setParameter(processor, FULL_MID_ID, -6.0F);
        setParameter(processor, FULL_SIDE_ID, 6.0F);
        setParameter(processor, FULL_WIDTH_ID, 0.5F);
        auto buffer = makeBuffer(input);
        renderBuffer(processor, buffer, BLOCK_SIZE);
        const auto midScale = static_cast<float>(juce::Decibels::decibelsToGain(-6.0));
        const auto sideScale = static_cast<float>(juce::Decibels::decibelsToGain(6.0)) * 0.5F;
        expectScaledMidSide(buffer, input[0], input[1], processor.getLatencySamples(), midScale, sideScale);

        setParameter(processor, BYPASS_ID, 1.0F);
        processor.reset();
        auto bypassed = makeBuffer(input);
        renderBuffer(processor, bypassed, BLOCK_SIZE);
        expectExactDelay(bypassed, input, processor.getLatencySamples(), 0);
        processor.releaseResources();
    }
}
}  // namespace esgrove::image_control::test
