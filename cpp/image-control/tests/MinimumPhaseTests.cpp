/// Tests ImageControl's minimum-phase mode through the real MultibandImager:
/// zero latency through causal impulse responses, the Linkwitz-Riley band magnitudes against their analytical laws,
/// the flat magnitude of the band sum, silent Delta and exact bypass, block-split and offline independence,
/// the overlay model of the realized bands, the faded switches between the phase modes and the slopes,
/// stability at every supported sample rate,
/// and through the processor the latency publication, bypass, and real-time and offline Phase changes.

#include "dsp/BandResponse.h"
#include "dsp/MultibandImager.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/tests/PresetWorkflowTestSupport.h"
#include "tests/ProcessorTestSupport.h"
#include "tests/TestSignals.h"

#include <gtest/gtest.h>

#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <complex>
#include <cstddef>
#include <limits>
#include <numbers>
#include <rapidcheck.h>
#include <span>
#include <thread>
#include <vector>

namespace esgrove::image_control::test
{
namespace
{
/// Host block sizes that split the minimum-phase chunks at irregular positions.
constexpr std::array<int, 6> BLOCK_SIZES {1, 37, 256, 511, 4097, 64};
/// Length of a measured impulse response, long enough for the 100 Hz crossover to decay below float precision.
constexpr int RESPONSE_LENGTH {32'768};
/// Frequencies where the band magnitudes are compared, around and between the default crossovers.
constexpr std::array<double, 10>
    CHECK_FREQUENCIES {30.0, 70.0, 100.0, 180.0, 500.0, 1200.0, 3000.0, 5000.0, 9000.0, 16'000.0};
/// Largest difference of a measured linear magnitude from its analytical value, well above float rounding.
constexpr double MAGNITUDE_TOLERANCE {2.0e-4};
/// Samples after which every control glide and the bypass crossfade have settled.
constexpr int SETTLE_SAMPLES {2048};

/// Processes a buffer in place through irregular host blocks.
void processInBlocks(MultibandImager& imager, juce::AudioBuffer<float>& buffer)
{
    int start = 0;
    std::size_t blockIndex = 0;
    while (start < buffer.getNumSamples()) {
        const int size = std::min(BLOCK_SIZES.at(blockIndex % BLOCK_SIZES.size()), buffer.getNumSamples() - start);
        juce::AudioBuffer<float> block(buffer.getArrayOfWritePointers(), buffer.getNumChannels(), start, size);
        imager.process(block);
        start += size;
        ++blockIndex;
    }
}

/// Prepares an imager in minimum-phase mode at the test sample rate with the default crossovers.
void prepareMinimum(
    MultibandImager& imager,
    const int channels,
    const plugin_shared::CrossoverSlope slope = plugin_shared::CrossoverSlope::decibels24
)
{
    imager.prepare(TEST_SAMPLE_RATE, channels, DEFAULT_CROSSOVERS, plugin_shared::PhaseMode::minimum, slope);
}

/// Returns a stereo buffer holding a unit impulse at a position, in phase or in anti-phase between the channels.
juce::AudioBuffer<float> makeImpulse(const int length, const int position, const bool antiPhase)
{
    juce::AudioBuffer<float> buffer(2, length);
    buffer.clear();
    buffer.setSample(0, position, 1.0F);
    buffer.setSample(1, position, antiPhase ? -1.0F : 1.0F);
    return buffer;
}

/// Evaluates the magnitude of the discrete-time Fourier transform of one channel at a frequency, in double precision.
double magnitudeAt(const juce::AudioBuffer<float>& response, const int channel, const double frequency)
{
    const double step = 2.0 * std::numbers::pi * frequency / TEST_SAMPLE_RATE;
    std::complex<double> sum {};
    for (int sample = 0; sample < response.getNumSamples(); ++sample) {
        sum += static_cast<double>(response.getSample(channel, sample)) * std::polar(1.0, -step * sample);
    }
    return std::abs(sum);
}

/// Returns the analytical magnitudes of the Linkwitz-Riley lowpass and highpass of a crossover at a frequency,
/// for the bilinear transform with the crossover prewarped: 1 / (1 + Ω^n) and Ω^n / (1 + Ω^n),
/// where n is 4 for 24 dB per octave and 8 for 48 dB per octave.
std::array<double, 2> linkwitzRiley(
    const double frequency,
    const double crossover,
    const plugin_shared::CrossoverSlope slope
)
{
    const double warped = std::tan(std::numbers::pi * frequency / TEST_SAMPLE_RATE)
        / std::tan(std::numbers::pi * crossover / TEST_SAMPLE_RATE);
    const double order = slope == plugin_shared::CrossoverSlope::decibels24 ? 4.0 : 8.0;
    const double power = std::pow(warped, order);
    return {1.0 / (1.0 + power), power / (1.0 + power)};
}

/// Returns the analytical magnitude of one band of the Linkwitz-Riley tree:
/// the highpasses of every crossover below the band and the lowpass of the crossover above it.
/// The allpasses that align the lower bands have a unit magnitude.
double bandMagnitude(const std::size_t band, const double frequency, const plugin_shared::CrossoverSlope slope)
{
    double magnitude = 1.0;
    for (std::size_t lower = 0; lower < band; ++lower) {
        magnitude *= linkwitzRiley(frequency, static_cast<double>(DEFAULT_CROSSOVERS.at(lower)), slope)[1];
    }
    if (band < CROSSOVER_COUNT) {
        magnitude *= linkwitzRiley(frequency, static_cast<double>(DEFAULT_CROSSOVERS.at(band)), slope)[0];
    }
    return magnitude;
}

/// Returns a solo array with only one band audible.
BandGains soloOnly(const std::size_t band)
{
    BandGains solos {};
    solos.at(band) = 1.0F;
    return solos;
}

/// Returns a buffer that is equal to another sample for sample.
bool sameSamples(const juce::AudioBuffer<float>& first, const juce::AudioBuffer<float>& second)
{
    for (int channel = 0; channel < first.getNumChannels(); ++channel) {
        for (int sample = 0; sample < first.getNumSamples(); ++sample) {
            if (!juce::exactlyEqual(first.getSample(channel, sample), second.getSample(channel, sample))) {
                return false;
            }
        }
    }
    return true;
}

/// Sets a fixed non-neutral sound on every band, with pans, widths, recovery, and full-band gains.
void setActiveSound(MultibandImager& imager)
{
    imager.setGains({0.5F, 1.2F, 0.8F, 1.4F}, {1.3F, 0.4F, 1.1F, 0.7F}, 0.9F);
    imager.setPans({-0.3F, 0.0F, 0.4F, 0.0F});
    imager.setWidths({0.5F, 1.5F, 1.0F, 0.75F});
    imager.setRecoveries({0.5F, 0.0F, 0.25F, 0.0F});
    imager.setFullBand(1.1F, 0.9F, 1.2F);
}

/// Returns whether an active minimum-phase imager gives finite output within a fixed bound for noise,
/// at a sample rate with crossovers and a slope, which an unstable crossover filter exceeds within the render.
bool isStableAt(const double sampleRate, const Crossovers& crossovers, const plugin_shared::CrossoverSlope slope)
{
    constexpr int samples {8192};
    constexpr float bound {16.0F};
    MultibandImager imager;
    setActiveSound(imager);
    imager.prepare(sampleRate, 2, crossovers, plugin_shared::PhaseMode::minimum, slope);
    auto buffer = makeBuffer({makeNoise(0.5F, samples, 91), makeNoise(0.5F, samples, 92)});
    processInBlocks(imager, buffer);
    for (int channel = 0; channel < 2; ++channel) {
        for (int sample = 0; sample < samples; ++sample) {
            const float value = buffer.getSample(channel, sample);
            if (!std::isfinite(value) || std::abs(value) > bound) {
                return false;
            }
        }
    }
    return true;
}

/// Returns whether two crossover sets are equal bit for bit.
bool sameCrossovers(const Crossovers& first, const Crossovers& second)
{
    return std::ranges::equal(first, second, [](const float left, const float right) {
        return juce::exactlyEqual(left, right);
    });
}
}  // namespace

/// Minimum-phase mode reports zero latency and no tail, and linear-phase mode its kernel latency, for the same imager.
TEST(MinimumPhase, ReportsZeroLatencyAndNoTail)
{
    MultibandImager imager;
    prepareMinimum(imager, 2);
    EXPECT_EQ(imager.getLatencySamples(), 0);
    EXPECT_DOUBLE_EQ(imager.getTailLengthSeconds(), 0.0);
    EXPECT_EQ(imager.getLatencySamples(plugin_shared::PhaseMode::linear), 4096 + PARTITION_SIZE);
    EXPECT_GT(imager.getTailLengthSeconds(plugin_shared::PhaseMode::linear), 0.0);
}

/// The impulse response starts at the impulse itself, so the processing has no latency and is causal,
/// for Mid and Side, for both slopes, with neutral and active settings.
TEST(MinimumPhase, ImpulseResponsesStartAtTheImpulse)
{
    constexpr int position = 300;
    for (const auto slope : {plugin_shared::CrossoverSlope::decibels24, plugin_shared::CrossoverSlope::decibels48}) {
        for (const bool active : {false, true}) {
            for (const bool antiPhase : {false, true}) {
                SCOPED_TRACE(testing::Message() << static_cast<int>(slope) << active << antiPhase);
                MultibandImager imager;
                if (active) {
                    setActiveSound(imager);
                }
                prepareMinimum(imager, 2, slope);
                auto buffer = makeImpulse(4096, position, antiPhase);
                processInBlocks(imager, buffer);
                for (int channel = 0; channel < 2; ++channel) {
                    for (int sample = 0; sample < position; ++sample) {
                        ASSERT_EQ(buffer.getSample(channel, sample), 0.0F) << "sample " << sample;
                    }
                    EXPECT_GT(std::abs(buffer.getSample(channel, position)), 1.0e-3F);
                }
            }
        }
    }
}

/// At neutral settings the bands sum to an allpass: the magnitude is flat for Mid and Side and both slopes,
/// while the output differs from the input, because minimum-phase crossovers always shift the phase.
TEST(MinimumPhase, NeutralBandSumHasAFlatMagnitude)
{
    for (const auto slope : {plugin_shared::CrossoverSlope::decibels24, plugin_shared::CrossoverSlope::decibels48}) {
        for (const bool antiPhase : {false, true}) {
            SCOPED_TRACE(testing::Message() << static_cast<int>(slope) << antiPhase);
            MultibandImager imager;
            prepareMinimum(imager, 2, slope);
            auto buffer = makeImpulse(RESPONSE_LENGTH, 0, antiPhase);
            processInBlocks(imager, buffer);
            for (const double frequency : CHECK_FREQUENCIES) {
                EXPECT_NEAR(magnitudeAt(buffer, 0, frequency), 1.0, MAGNITUDE_TOLERANCE) << frequency << " Hz";
                EXPECT_NEAR(magnitudeAt(buffer, 1, frequency), 1.0, MAGNITUDE_TOLERANCE) << frequency << " Hz";
            }
            EXPECT_FALSE(juce::exactlyEqual(buffer.getSample(0, 0), 1.0F));
        }
    }
}

/// Soloing one band gives its Linkwitz-Riley magnitude,
/// the highpass of the crossover below times the lowpass of the crossover above,
/// for Mid and Side and both slopes.
TEST(MinimumPhase, SoloedBandsHaveLinkwitzRileyMagnitudes)
{
    for (const auto slope : {plugin_shared::CrossoverSlope::decibels24, plugin_shared::CrossoverSlope::decibels48}) {
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            for (const bool antiPhase : {false, true}) {
                SCOPED_TRACE(testing::Message() << static_cast<int>(slope) << " band " << band << antiPhase);
                MultibandImager imager;
                imager.setSolos(soloOnly(band));
                prepareMinimum(imager, 2, slope);
                auto buffer = makeImpulse(RESPONSE_LENGTH, 0, antiPhase);
                processInBlocks(imager, buffer);
                for (const double frequency : CHECK_FREQUENCIES) {
                    const double expected = bandMagnitude(band, frequency, slope);
                    EXPECT_NEAR(magnitudeAt(buffer, 0, frequency), expected, MAGNITUDE_TOLERANCE) << frequency << " Hz";
                    EXPECT_NEAR(magnitudeAt(buffer, 1, frequency), expected, MAGNITUDE_TOLERANCE) << frequency << " Hz";
                }
            }
        }
    }
}

/// A mono imager splits its only channel as Mid with the same band magnitudes.
TEST(MinimumPhase, MonoBandsHaveLinkwitzRileyMagnitudes)
{
    constexpr std::size_t band = 2;
    MultibandImager imager;
    imager.setSolos(soloOnly(band));
    prepareMinimum(imager, 1);
    juce::AudioBuffer<float> buffer(1, RESPONSE_LENGTH);
    buffer.clear();
    buffer.setSample(0, 0, 1.0F);
    processInBlocks(imager, buffer);
    for (const double frequency : CHECK_FREQUENCIES) {
        EXPECT_NEAR(
            magnitudeAt(buffer, 0, frequency),
            bandMagnitude(band, frequency, plugin_shared::CrossoverSlope::decibels24),
            MAGNITUDE_TOLERANCE
        ) << frequency
          << " Hz";
    }
}

/// The overlay's response model draws the bands minimum-phase mode realizes:
/// its magnitudes match the measured magnitudes of each soloed band for both slopes.
TEST(MinimumPhase, OverlayModelMatchesTheRealizedBands)
{
    for (const auto slope : {plugin_shared::CrossoverSlope::decibels24, plugin_shared::CrossoverSlope::decibels48}) {
        BandResponseModel model;
        model.configure({.sampleRate = TEST_SAMPLE_RATE, .phase = plugin_shared::PhaseMode::minimum, .slope = slope});
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            SCOPED_TRACE(testing::Message() << static_cast<int>(slope) << " band " << band);
            MultibandImager imager;
            imager.setSolos(soloOnly(band));
            prepareMinimum(imager, 2, slope);
            auto buffer = makeImpulse(RESPONSE_LENGTH, 0, false);
            processInBlocks(imager, buffer);
            for (const double frequency : CHECK_FREQUENCIES) {
                EXPECT_NEAR(
                    model.magnitudes(frequency, DEFAULT_CROSSOVERS).at(band),
                    magnitudeAt(buffer, 0, frequency),
                    MAGNITUDE_TOLERANCE
                ) << frequency
                  << " Hz";
            }
        }
    }
}

/// Delta compares the output with the phase-matched band sum, so it is exactly silent at neutral settings,
/// and carries only what a gain change does once the gain is active.
TEST(MinimumPhase, DeltaIsSilentAtNeutralSettings)
{
    const auto left = makeNoise(0.7F, 8192, 41);
    const auto right = makeNoise(0.7F, 8192, 42);
    MultibandImager imager;
    imager.setDelta(true);
    prepareMinimum(imager, 2);
    auto buffer = makeBuffer({left, right});
    processInBlocks(imager, buffer);
    EXPECT_EQ(buffer.getMagnitude(0, buffer.getNumSamples()), 0.0F);

    MultibandImager active;
    active.setDelta(true);
    active.setGains({1.0F, 0.5F, 1.0F, 1.0F}, {1.0F, 1.0F, 1.0F, 1.0F}, 1.0F);
    prepareMinimum(active, 2);
    auto changed = makeBuffer({left, right});
    processInBlocks(active, changed);
    EXPECT_GT(changed.getMagnitude(0, changed.getNumSamples()), 0.01F);
}

/// Bypass crossfades to the dry input, which a settled bypass passes bit for bit with any settings,
/// and leaving bypass fades the processed output back in.
TEST(MinimumPhase, SettledBypassPassesTheInputExactly)
{
    const auto left = makeNoise(0.7F, 16'384, 51);
    const auto right = makeNoise(0.7F, 16'384, 52);
    MultibandImager imager;
    setActiveSound(imager);
    imager.setBypassed(true);
    prepareMinimum(imager, 2);
    auto bypassed = makeBuffer({left, right});
    processInBlocks(imager, bypassed);
    EXPECT_TRUE(sameSamples(bypassed, makeBuffer({left, right})));

    MultibandImager toggled;
    setActiveSound(toggled);
    prepareMinimum(toggled, 2);
    auto buffer = makeBuffer({left, right});
    juce::AudioBuffer<float> first(buffer.getArrayOfWritePointers(), 2, 0, 4096);
    processInBlocks(toggled, first);
    toggled.setBypassed(true);
    juce::AudioBuffer<float> second(buffer.getArrayOfWritePointers(), 2, 4096, 12'288);
    processInBlocks(toggled, second);
    const auto input = makeBuffer({left, right});
    for (int channel = 0; channel < 2; ++channel) {
        for (int sample = 4096 + SETTLE_SAMPLES; sample < buffer.getNumSamples(); ++sample) {
            ASSERT_EQ(buffer.getSample(channel, sample), input.getSample(channel, sample)) << "sample " << sample;
        }
    }
}

/// The output does not depend on how the host splits the blocks, while crossovers glide and controls are active.
TEST(MinimumPhase, OutputIsIndependentOfTheHostBlockSplit)
{
    const auto left = makeNoise(0.7F, 20'000, 61);
    const auto right = makeNoise(0.7F, 20'000, 62);
    std::vector<juce::AudioBuffer<float>> outputs;
    for (const bool split : {false, true}) {
        MultibandImager imager;
        setActiveSound(imager);
        prepareMinimum(imager, 2);
        imager.setCrossovers({150.0F, 900.0F, 7000.0F}, false);
        auto buffer = makeBuffer({left, right});
        if (split) {
            processInBlocks(imager, buffer);
        } else {
            imager.process(buffer);
        }
        outputs.push_back(buffer);
    }
    for (int channel = 0; channel < 2; ++channel) {
        for (int sample = 0; sample < outputs[0].getNumSamples(); ++sample) {
            ASSERT_NEAR(outputs[0].getSample(channel, sample), outputs[1].getSample(channel, sample), 1.0e-6F)
                << "sample " << sample;
        }
    }
}

/// Moving the crossovers glides the filters on the audio thread in both real-time and offline rendering,
/// so the output does not depend on the kernel design thread.
TEST(MinimumPhase, CrossoverMovesAreIndependentOfOfflineRendering)
{
    const auto left = makeNoise(0.7F, 12'000, 71);
    const auto right = makeNoise(0.7F, 12'000, 72);
    std::vector<juce::AudioBuffer<float>> outputs;
    for (const bool offline : {false, true}) {
        MultibandImager imager;
        setActiveSound(imager);
        prepareMinimum(imager, 2);
        auto buffer = makeBuffer({left, right});
        juce::AudioBuffer<float> first(buffer.getArrayOfWritePointers(), 2, 0, 3000);
        imager.setCrossovers(DEFAULT_CROSSOVERS, offline);
        processInBlocks(imager, first);
        imager.setCrossovers({60.0F, 2000.0F, 4000.0F}, offline);
        juce::AudioBuffer<float> second(buffer.getArrayOfWritePointers(), 2, 3000, 9000);
        processInBlocks(imager, second);
        outputs.push_back(buffer);
    }
    EXPECT_TRUE(sameSamples(outputs[0], outputs[1]));
}

/// Switching the phase mode fades the output out and the new path in without a jump,
/// and the new path then has its own latency: an impulse comes out at once in minimum-phase mode
/// and after the kernel latency in linear-phase mode.
TEST(MinimumPhase, SwitchingTheModeFadesAndChangesTheLatency)
{
    const int latency = 4096 + PARTITION_SIZE;
    MultibandImager imager;
    imager.prepare(TEST_SAMPLE_RATE, 2, DEFAULT_CROSSOVERS);
    auto sine = makeBuffer({makeSine(440.0, 0.5F, 20'000), makeSine(440.0, 0.5F, 20'000)});
    juce::AudioBuffer<float> before(sine.getArrayOfWritePointers(), 2, 0, 10'000);
    processInBlocks(imager, before);
    imager.setPhase(plugin_shared::PhaseMode::minimum, plugin_shared::CrossoverSlope::decibels24);
    EXPECT_EQ(imager.getLatencySamples(), 0);
    juce::AudioBuffer<float> after(sine.getArrayOfWritePointers(), 2, 10'000, 10'000);
    processInBlocks(imager, after);
    // The allpass of the minimum-phase crossovers overshoots briefly while the faded-in sine starts.
    constexpr float overshootBound {0.53F};
    float largestStep = 0.0F;
    for (int sample = latency + 1; sample < sine.getNumSamples(); ++sample) {
        largestStep = std::max(largestStep, std::abs(sine.getSample(0, sample) - sine.getSample(0, sample - 1)));
        ASSERT_LE(std::abs(sine.getSample(0, sample)), overshootBound) << "sample " << sample;
    }
    // A 440 Hz sine at 0.5 changes by at most 2π · 440 / 48 000 · 0.5 ≈ 0.029 per sample.
    EXPECT_LT(largestStep, 0.035F);
    EXPECT_EQ(imager.getPhaseMode(), plugin_shared::PhaseMode::minimum);

    auto impulse = makeImpulse(8192, 100, false);
    processInBlocks(imager, impulse);
    EXPECT_GT(std::abs(impulse.getSample(0, 100)), 1.0e-3F);

    imager.setPhase(plugin_shared::PhaseMode::linear, plugin_shared::CrossoverSlope::decibels24);
    EXPECT_EQ(imager.getLatencySamples(), latency);
    juce::AudioBuffer<float> silence(2, SETTLE_SAMPLES);
    silence.clear();
    processInBlocks(imager, silence);
    EXPECT_EQ(imager.getPhaseMode(), plugin_shared::PhaseMode::linear);
    auto delayed = makeImpulse(latency + 1024, 100, false);
    processInBlocks(imager, delayed);
    for (int sample = 0; sample < delayed.getNumSamples(); ++sample) {
        const float expected = sample == 100 + latency ? 1.0F : 0.0F;
        ASSERT_EQ(delayed.getSample(0, sample), expected) << "sample " << sample;
    }
}

/// Changing the slope in minimum-phase mode fades to the steeper crossovers,
/// whose soloed band then has the 48 dB Linkwitz-Riley magnitude.
TEST(MinimumPhase, SwitchingTheSlopeReachesTheSteeperBands)
{
    constexpr std::size_t band = 1;
    MultibandImager imager;
    imager.setSolos(soloOnly(band));
    prepareMinimum(imager, 2);
    imager.setPhase(plugin_shared::PhaseMode::minimum, plugin_shared::CrossoverSlope::decibels48);
    juce::AudioBuffer<float> silence(2, SETTLE_SAMPLES);
    silence.clear();
    processInBlocks(imager, silence);
    auto buffer = makeImpulse(RESPONSE_LENGTH, 0, false);
    processInBlocks(imager, buffer);
    for (const double frequency : CHECK_FREQUENCIES) {
        EXPECT_NEAR(
            magnitudeAt(buffer, 0, frequency),
            bandMagnitude(band, frequency, plugin_shared::CrossoverSlope::decibels48),
            MAGNITUDE_TOLERANCE
        ) << frequency
          << " Hz";
    }
}

/// In linear-phase mode the slope is unused, so changing it neither fades nor alters the bit-exact neutral output.
TEST(MinimumPhase, SlopeChangesInLinearPhaseModeLeaveTheOutputUnchanged)
{
    const auto left = makeNoise(0.7F, 12'000, 81);
    const auto right = makeNoise(0.7F, 12'000, 82);
    MultibandImager imager;
    imager.prepare(TEST_SAMPLE_RATE, 2, DEFAULT_CROSSOVERS);
    auto buffer = makeBuffer({left, right});
    juce::AudioBuffer<float> first(buffer.getArrayOfWritePointers(), 2, 0, 5000);
    processInBlocks(imager, first);
    imager.setPhase(plugin_shared::PhaseMode::linear, plugin_shared::CrossoverSlope::decibels48);
    juce::AudioBuffer<float> second(buffer.getArrayOfWritePointers(), 2, 5000, 7000);
    processInBlocks(imager, second);
    const int latency = imager.getLatencySamples();
    for (int sample = 0; sample < buffer.getNumSamples(); ++sample) {
        const float expected = sample < latency ? 0.0F : left[static_cast<std::size_t>(sample - latency)];
        ASSERT_EQ(buffer.getSample(0, sample), expected) << "sample " << sample;
    }
}

/// Crossovers at or above the Nyquist frequency of a low sample rate keep the minimum-phase filters stable,
/// including the default 5 kHz crossover at 8 kHz, for both slopes.
TEST(MinimumPhase, CrossoversAboveNyquistStayStableAtLowSampleRates)
{
    for (const double sampleRate : {8000.0, 22'050.0, 32'000.0}) {
        for (const Crossovers& crossovers : {DEFAULT_CROSSOVERS, Crossovers {100.0F, 5000.0F, MAX_FREQUENCY}}) {
            for (const auto slope :
                 {plugin_shared::CrossoverSlope::decibels24, plugin_shared::CrossoverSlope::decibels48})
            {
                SCOPED_TRACE(
                    testing::Message() << sampleRate << " Hz, " << crossovers[2] << " Hz, " << static_cast<int>(slope)
                );
                EXPECT_TRUE(isStableAt(sampleRate, crossovers, slope));
            }
        }
    }
}

/// The minimum-phase filters stay stable and bounded for any valid crossovers at any sample rate the plugin supports.
TEST(MinimumPhase, CrossoversStayStableAtEverySampleRate)
{
    EXPECT_TRUE(rc::check([] {
        const auto sampleRate = static_cast<double>(*rc::gen::inRange(8000, 192'001));
        const auto slope
            = *rc::gen::element(plugin_shared::CrossoverSlope::decibels24, plugin_shared::CrossoverSlope::decibels48);
        Crossovers crossovers {};
        for (auto& crossover : crossovers) {
            crossover = static_cast<float>(*rc::gen::inRange(20, 20'001));
        }
        RC_ASSERT(isStableAt(sampleRate, crossovers, slope));
    }));
}

/// Moving the crossovers twice while minimum phase plays leaves the idle linear-phase bank on the newest ones,
/// so a switch to linear phase starts with the kernels of a fresh imager prepared with the final crossovers,
/// rather than crossfading from the first request.
TEST(MinimumPhase, IdleLinearBankFollowsTheNewestCrossovers)
{
    constexpr Crossovers first {150.0F, 900.0F, 7000.0F};
    constexpr Crossovers last {250.0F, 2000.0F, 9000.0F};
    MultibandImager imager;
    prepareMinimum(imager, 2);
    constexpr auto samples = static_cast<std::size_t>(PARTITION_SIZE);
    auto buffer = makeBuffer({makeNoise(0.5F, samples, 95), makeNoise(0.5F, samples, 96)});
    const auto playFor = [&](const Crossovers& crossovers, const double milliseconds) {
        imager.setCrossovers(crossovers, false);
        const auto deadline = juce::Time::getMillisecondCounterHiRes() + milliseconds;
        while (!sameCrossovers(imager.getActiveCrossovers(), crossovers)
               && juce::Time::getMillisecondCounterHiRes() < deadline)
        {
            imager.process(buffer);
            std::this_thread::sleep_for(std::chrono::milliseconds(5));
        }
    };
    playFor(first, 3000.0);
    playFor(last, 3000.0);
    imager.setPhase(plugin_shared::PhaseMode::linear, plugin_shared::CrossoverSlope::decibels24);
    for (int block = 0; block < 4; ++block) {
        imager.process(buffer);
    }
    MultibandImager fresh;
    fresh.prepare(TEST_SAMPLE_RATE, 2, last);
    EXPECT_TRUE(sameCrossovers(imager.getActiveCrossovers(), fresh.getActiveCrossovers()));
}

/// One non-finite input sample makes that block non-finite,
/// and the split clears its filter state at the end of the block, so the next blocks are finite again,
/// for mono and stereo with recovery engaged.
TEST(MinimumPhase, NonFiniteInputRecoversWithinOneBlock)
{
    constexpr int blockSize {512};
    for (const int channels : {1, 2}) {
        for (const float poison : {std::numeric_limits<float>::quiet_NaN(), std::numeric_limits<float>::infinity()}) {
            MultibandImager imager;
            setActiveSound(imager);
            prepareMinimum(imager, channels);
            auto poisoned = makeBuffer({makeNoise(0.5F, blockSize, 97), makeNoise(0.5F, blockSize, 98)});
            poisoned.setSize(channels, blockSize, true);
            poisoned.setSample(0, 100, poison);
            imager.process(poisoned);
            for (int block = 0; block < 4; ++block) {
                auto buffer = makeBuffer({makeNoise(0.5F, blockSize, 99), makeNoise(0.5F, blockSize, 100)});
                buffer.setSize(channels, blockSize, true);
                imager.process(buffer);
                for (int channel = 0; channel < channels; ++channel) {
                    const auto samples = std::span {buffer.getReadPointer(channel), std::size_t {blockSize}};
                    EXPECT_TRUE(std::ranges::all_of(samples, [](const float value) { return std::isfinite(value); }))
                        << "channels " << channels << ", block " << block;
                }
            }
        }
    }
}

/// Changing Phase on the message thread publishes the latency of the new mode at once,
/// and the tail follows, so hosts compensate the zero-latency minimum-phase output.
TEST(MinimumPhaseProcessor, PhaseChangesOnTheMessageThreadPublishTheLatencyAtOnce)
{
    ImageControlProcessor processor;
    processor.prepareToPlay(TEST_SAMPLE_RATE, 512);
    const int linearLatency = processor.getLatencySamples();
    EXPECT_EQ(linearLatency, 4096 + PARTITION_SIZE);
    setParameter(processor, PHASE_ID, 1.0F);
    EXPECT_EQ(processor.getLatencySamples(), 0);
    EXPECT_DOUBLE_EQ(processor.getTailLengthSeconds(), 0.0);
    // The slope does not change the latency.
    setParameter(processor, SLOPE_ID, 1.0F);
    EXPECT_EQ(processor.getLatencySamples(), 0);
    setParameter(processor, PHASE_ID, 0.0F);
    EXPECT_EQ(processor.getLatencySamples(), linearLatency);
    EXPECT_GT(processor.getTailLengthSeconds(), 0.0);
    processor.releaseResources();
}

/// A host that changes Phase off the message thread, as during automation or a restore on a worker,
/// gets the new latency from the message-thread timer within a bounded wait, never from the thread that changed it.
TEST(MinimumPhaseProcessor, PhaseChangesOffTheMessageThreadPublishTheLatencyOnTheMessageThread)
{
    ImageControlProcessor processor;
    processor.prepareToPlay(TEST_SAMPLE_RATE, 512);
    std::thread worker([&processor] {
        auto* phase = processor.getParameters().getParameter(PHASE_ID);
        phase->setValueNotifyingHost(1.0F);
    });
    worker.join();
    const auto deadline = juce::Time::getMillisecondCounterHiRes() + 3000.0;
    while (processor.getLatencySamples() != 0 && juce::Time::getMillisecondCounterHiRes() < deadline) {
        plugin_shared::test::pumpPresetEvents();
    }
    EXPECT_EQ(processor.getLatencySamples(), 0);
    processor.releaseResources();
}

/// A host may prepare off the message thread while the message thread publishes a latency.
/// That publication, computed from the previous preparation, can report the old rate's latency after the new one.
/// The timer republishes the latency of the prepared state, so the host hears the right latency within a bounded wait.
TEST(MinimumPhaseProcessor, PreparationOffTheMessageThreadRepublishesItsLatency)
{
    constexpr double newSampleRate {96'000.0};
    ImageControlProcessor reference;
    reference.prepareToPlay(newSampleRate, 512);
    const int expected = reference.getLatencySamples();
    reference.releaseResources();

    ImageControlProcessor processor;
    processor.prepareToPlay(TEST_SAMPLE_RATE, 512);
    const int stale = processor.getLatencySamples();
    ASSERT_NE(stale, expected);
    std::thread worker([&processor] { processor.prepareToPlay(newSampleRate, 512); });
    worker.join();
    // The message-thread publication computed before the preparation lands after it.
    processor.setLatencySamples(stale);
    const auto deadline = juce::Time::getMillisecondCounterHiRes() + 3000.0;
    while (processor.getLatencySamples() != expected && juce::Time::getMillisecondCounterHiRes() < deadline) {
        plugin_shared::test::pumpPresetEvents();
    }
    EXPECT_EQ(processor.getLatencySamples(), expected);
    processor.releaseResources();
}

/// In minimum-phase mode bypass crossfades to the dry input with zero latency,
/// for the bypass parameter and the host's own bypass, in real-time and offline rendering.
/// A bypass parameter that is on from the start passes the input bit for bit from the first sample,
/// and the host's own bypass does once its crossfade has settled.
TEST(MinimumPhaseProcessor, BypassPassesTheInputWithoutLatency)
{
    for (const bool hostBypass : {false, true}) {
        for (const bool offline : {false, true}) {
            SCOPED_TRACE(testing::Message() << hostBypass << offline);
            ImageControlProcessor processor;
            processor.setNonRealtime(offline);
            setParameter(processor, PHASE_ID, 1.0F);
            for (std::size_t band = 0; band < BAND_COUNT; ++band) {
                setParameter(processor, midGainParameterId(band), -6.0F);
                setParameter(processor, widthParameterId(band), 0.25F);
                setParameter(processor, recoverParameterId(band), 100.0F);
            }
            setParameter(processor, DELTA_ID, 1.0F);
            setParameter(processor, BYPASS_ID, hostBypass ? 0.0F : 1.0F);
            processor.prepareToPlay(TEST_SAMPLE_RATE, 512);
            EXPECT_EQ(processor.getLatencySamples(), 0);
            const auto left = makeNoise(0.5F, 8192, 91);
            const auto right = makeNoise(0.5F, 8192, 92);
            auto buffer = makeBuffer({left, right});
            juce::MidiBuffer midi;
            for (int start = 0; start < buffer.getNumSamples(); start += 512) {
                juce::AudioBuffer<float> block(buffer.getArrayOfWritePointers(), 2, start, 512);
                if (hostBypass) {
                    processor.processBlockBypassed(block, midi);
                } else {
                    processor.processBlock(block, midi);
                }
            }
            // The host's own bypass starts during playback, so the output crossfades to the input first.
            const int settled = hostBypass ? SETTLE_SAMPLES : 0;
            for (int sample = settled; sample < buffer.getNumSamples(); ++sample) {
                ASSERT_EQ(buffer.getSample(0, sample), left[static_cast<std::size_t>(sample)]) << "sample " << sample;
                ASSERT_EQ(buffer.getSample(1, sample), right[static_cast<std::size_t>(sample)]) << "sample " << sample;
            }
            processor.releaseResources();
        }
    }
}

/// A Phase change during playback renders the same in real-time and offline processing,
/// because the switch fades on the audio thread without the kernel design thread.
TEST(MinimumPhaseProcessor, PhaseChangesRenderTheSameInRealtimeAndOffline)
{
    const auto left = makeNoise(0.5F, 16'384, 93);
    const auto right = makeNoise(0.5F, 16'384, 94);
    std::vector<juce::AudioBuffer<float>> outputs;
    for (const bool offline : {false, true}) {
        ImageControlProcessor processor;
        processor.setNonRealtime(offline);
        setParameter(processor, midGainParameterId(1), -4.0F);
        setParameter(processor, widthParameterId(2), 1.5F);
        processor.prepareToPlay(TEST_SAMPLE_RATE, 256);
        auto buffer = makeBuffer({left, right});
        juce::MidiBuffer midi;
        for (int start = 0; start < buffer.getNumSamples(); start += 256) {
            if (start == 6144) {
                setParameter(processor, PHASE_ID, 1.0F);
            }
            juce::AudioBuffer<float> block(buffer.getArrayOfWritePointers(), 2, start, 256);
            processor.processBlock(block, midi);
        }
        processor.releaseResources();
        outputs.push_back(buffer);
    }
    EXPECT_TRUE(sameSamples(outputs[0], outputs[1]));
}
}  // namespace esgrove::image_control::test
