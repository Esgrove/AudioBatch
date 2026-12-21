/// Tests MS Control's bands against analytical Linkwitz-Riley responses,
/// derived independently from the analog Butterworth prototypes through the prewarped bilinear transform:
/// the band sums of both slopes, the band trims of Mid, Side, and Width, faded slope changes, the crossover ordering,
/// recovery per band, trims that the band count leaves out, continuous topology changes,
/// and stable filters at every supported sample rate.

#include "dsp/MidSideStrip.h"
#include "dsp/StripControls.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "shared/dsp/LinkwitzRileySplitter.h"
#include "shared/dsp/PhaseSwitch.h"
#include "shared/ParameterSupport.h"
#include "tests/TestSignals.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <complex>
#include <cstddef>
#include <functional>
#include <limits>
#include <numbers>
#include <rapidcheck.h>
#include <utility>
#include <vector>

namespace esgrove::ms_control::test
{
namespace
{
/// Samples of a measured impulse response, long enough for the crossover filters to decay.
constexpr int IMPULSE_SAMPLES {16'384};
/// Number of logarithmically spaced frequencies a response is compared at.
constexpr int RESPONSE_POINTS {64};
/// Largest difference between a measured and an analytical complex response.
/// It covers the single-precision output and is far below an audible or visible difference.
constexpr double RESPONSE_TOLERANCE {1.0e-4};
/// Samples one glide takes at the test sample rate.
constexpr int GLIDE_SAMPLES {static_cast<int>(SMOOTHING_SECONDS * TEST_SAMPLE_RATE)};
/// Crossovers of the band tests, in Hz.
constexpr CrossoverValues TEST_CROSSOVERS {300.0F, 4000.0F};

/// A complex response at one normalized angular frequency.
using Response = std::complex<double>;

/// The Linkwitz-Riley responses of one crossover at a digital frequency,
/// from the analog Butterworth prototypes through the bilinear transform with the crossover frequency prewarped.
struct CrossoverResponse final {
    /// Linkwitz-Riley lowpass, the squared Butterworth lowpass.
    Response lowpass;
    /// Linkwitz-Riley highpass, the squared Butterworth highpass.
    Response highpass;
    /// Allpass that the lowpass and highpass sum to, the Butterworth denominator mirrored over its own.
    Response allpass;
};

/// Evaluates one crossover's analytical responses at a normalized angular frequency.
/// The 24 dB/oct slope squares the second-order Butterworth filter, with poles at damping sqrt(2),
/// and the 48 dB/oct slope squares the fourth-order one, with section dampings 2 sin(pi / 8) and 2 sin(3 pi / 8).
CrossoverResponse crossoverResponse(
    const double crossover,
    const double angularFrequency,
    const plugin_shared::CrossoverSlope slope = plugin_shared::CrossoverSlope::decibels24
)
{
    const auto inverse = std::polar(1.0, -angularFrequency);
    const auto normalized
        = (1.0 - inverse) / ((1.0 + inverse) * std::tan(std::numbers::pi * crossover / TEST_SAMPLE_RATE));
    const auto section
        = [&normalized](const double damping) { return normalized * normalized + damping * normalized + 1.0; };
    Response denominator = section(std::numbers::sqrt2);
    Response mirrored = section(-std::numbers::sqrt2);
    Response highpassNumerator = normalized * normalized;
    if (slope == plugin_shared::CrossoverSlope::decibels48) {
        const double inner = 2.0 * std::sin(std::numbers::pi / 8.0);
        const double outer = 2.0 * std::sin(3.0 * std::numbers::pi / 8.0);
        denominator = section(inner) * section(outer);
        mirrored = section(-inner) * section(-outer);
        highpassNumerator *= highpassNumerator;
    }
    const auto lowpass = 1.0 / denominator;
    const auto highpass = highpassNumerator / denominator;
    return {
        .lowpass = lowpass * lowpass,
        .highpass = highpass * highpass,
        .allpass = mirrored / denominator,
    };
}

/// Returns the normalized angular frequency of one comparison point, from 20 Hz to 20 kHz.
double comparisonFrequency(const int point)
{
    const double position = static_cast<double>(point) / (RESPONSE_POINTS - 1);
    const double frequency = 20.0 * std::pow(1000.0, position);
    return 2.0 * std::numbers::pi * frequency / TEST_SAMPLE_RATE;
}

/// Returns the discrete-time Fourier transform of an impulse response at a normalized angular frequency.
Response transform(const std::vector<double>& impulseResponse, const double angularFrequency)
{
    Response sum {0.0, 0.0};
    for (std::size_t sample = 0; sample < impulseResponse.size(); ++sample) {
        sum += impulseResponse[sample] * std::polar(1.0, -angularFrequency * static_cast<double>(sample));
    }
    return sum;
}

/// The Mid and Side impulse responses of a strip.
struct MidSideResponses final {
    /// Output Mid for a unit Mid impulse.
    std::vector<double> mid;
    /// Output Side for a unit Side impulse.
    std::vector<double> side;
    /// Output Mid for a unit Side impulse.
    std::vector<double> sideToMid;
};

/// Measures the Mid and Side impulse responses of a settled strip with the given targets and crossover slope.
MidSideResponses measureResponses(
    const StripTargets& targets,
    const plugin_shared::CrossoverSlope slope = plugin_shared::CrossoverSlope::decibels24
)
{
    MidSideResponses responses;
    for (const bool sideImpulse : {false, true}) {
        MidSideStrip strip;
        strip.setTargets(targets);
        strip.setSlope(slope);
        strip.prepare(TEST_SAMPLE_RATE);
        juce::AudioBuffer<float> buffer(2, IMPULSE_SAMPLES);
        buffer.clear();
        buffer.setSample(0, 0, 1.0F);
        buffer.setSample(1, 0, sideImpulse ? -1.0F : 1.0F);
        strip.process(buffer, 2);
        for (int sample = 0; sample < IMPULSE_SAMPLES; ++sample) {
            const double left = buffer.getSample(0, sample);
            const double right = buffer.getSample(1, sample);
            if (sideImpulse) {
                responses.side.push_back(0.5 * (left - right));
                responses.sideToMid.push_back(0.5 * (left + right));
            } else {
                responses.mid.push_back(0.5 * (left + right));
            }
        }
    }
    return responses;
}

/// Expects an impulse response to match an analytical response at every comparison point.
void expectResponse(const std::vector<double>& impulseResponse, const std::function<Response(double)>& expected)
{
    for (int point = 0; point < RESPONSE_POINTS; ++point) {
        const double angularFrequency = comparisonFrequency(point);
        const auto measured = transform(impulseResponse, angularFrequency);
        const auto analytical = expected(angularFrequency);
        EXPECT_LT(std::abs(measured - analytical), RESPONSE_TOLERANCE)
            << "at " << angularFrequency * TEST_SAMPLE_RATE / (2.0 * std::numbers::pi) << " Hz";
    }
}

/// Returns the analytical responses of both test crossovers at a normalized angular frequency.
std::pair<CrossoverResponse, CrossoverResponse> testCrossovers(
    const double angularFrequency,
    const plugin_shared::CrossoverSlope slope = plugin_shared::CrossoverSlope::decibels24
)
{
    return {
        crossoverResponse(TEST_CROSSOVERS[0], angularFrequency, slope),
        crossoverResponse(TEST_CROSSOVERS[1], angularFrequency, slope),
    };
}

/// Returns the root mean square of the Mid and Side of a strip's output for a stereo sine,
/// measured after the filters settle.
std::pair<double, double> sineMidSideRms(const StripTargets& targets, const double frequency, const bool sideOnly)
{
    constexpr int settle {static_cast<int>(TEST_SAMPLE_RATE)};
    constexpr int measured {static_cast<int>(TEST_SAMPLE_RATE * 0.5)};
    juce::AudioBuffer<float> buffer(2, settle + measured);
    for (int sample = 0; sample < buffer.getNumSamples(); ++sample) {
        const auto value
            = static_cast<float>(0.5 * std::sin(2.0 * std::numbers::pi * frequency * sample / TEST_SAMPLE_RATE));
        buffer.setSample(0, sample, value);
        buffer.setSample(1, sample, sideOnly ? -value : value);
    }
    MidSideStrip strip;
    strip.setTargets(targets);
    strip.prepare(TEST_SAMPLE_RATE);
    strip.process(buffer, 2);
    double midEnergy {0.0};
    double sideEnergy {0.0};
    for (int sample = settle; sample < buffer.getNumSamples(); ++sample) {
        const double mid = 0.5 * (buffer.getSample(0, sample) + buffer.getSample(1, sample));
        const double side = 0.5 * (buffer.getSample(0, sample) - buffer.getSample(1, sample));
        midEnergy += mid * mid;
        sideEnergy += side * side;
    }
    return {std::sqrt(midEnergy / measured), std::sqrt(sideEnergy / measured)};
}

/// Processes the analytical signal of one or two channels through a strip settled at its targets.
juce::AudioBuffer<float> renderSettled(const StripTargets& targets, const int channels = 2)
{
    constexpr int samples {2048};
    auto buffer = analyticalBuffer(channels, samples);
    MidSideStrip strip;
    strip.setTargets(targets);
    strip.prepare(TEST_SAMPLE_RATE);
    strip.process(buffer, channels);
    return buffer;
}

/// Returns the largest difference between two buffers of the same shape.
float largestDifference(const juce::AudioBuffer<float>& first, const juce::AudioBuffer<float>& second)
{
    float largest {0.0F};
    for (int channel = 0; channel < first.getNumChannels(); ++channel) {
        for (int sample = 0; sample < first.getNumSamples(); ++sample) {
            largest = std::max(largest, std::abs(first.getSample(channel, sample) - second.getSample(channel, sample)));
        }
    }
    return largest;
}

/// Returns targets with the bands of a bit mask soloed.
StripTargets withSolos(StripTargets targets, const unsigned mask)
{
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        targets.bandSolos[band] = (mask >> band & 1U) != 0;
    }
    return targets;
}

/// Returns targets with the Mid and Side trims of every band outside a bit mask turned off.
StripTargets withOnlyBands(StripTargets targets, const unsigned mask)
{
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        if ((mask >> band & 1U) == 0) {
            targets.bandMidGains[band] = 0.0F;
            targets.bandSideGains[band] = 0.0F;
        }
    }
    return targets;
}

/// Returns whether a three-band strip with active trims gives finite output within a fixed bound,
/// at a sample rate with ordered crossovers and a slope, which an unstable crossover filter exceeds within the render.
bool isStableAt(const double sampleRate, const CrossoverValues& crossovers, const plugin_shared::CrossoverSlope slope)
{
    constexpr int samples {8192};
    constexpr float bound {16.0F};
    MidSideStrip strip;
    strip.setTargets({
        .width = 1.3F,
        .crossovers = crossovers,
        .bandMidGains = {0.5F, 1.5F, 0.8F},
        .bandSideGains = {1.2F, 0.6F, 1.4F},
        .bandCount = 3,
    });
    strip.setSlope(slope);
    strip.prepare(sampleRate);
    auto buffer = analyticalBuffer(2, samples);
    strip.process(buffer, 2);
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
}  // namespace

/// Neutral band trims sum to one common allpass with flat magnitude:
/// the first crossover's allpass for two bands, and both crossovers' allpasses for three.
TEST(Bands, NeutralBandsSumToTheAnalyticalAllpass)
{
    const auto twoBands = measureResponses({.crossovers = TEST_CROSSOVERS, .bandCount = 2});
    expectResponse(twoBands.mid, [](const double angularFrequency) {
        return testCrossovers(angularFrequency).first.allpass;
    });
    expectResponse(twoBands.side, [](const double angularFrequency) {
        return testCrossovers(angularFrequency).first.allpass;
    });
    const auto threeBands = measureResponses({.crossovers = TEST_CROSSOVERS, .bandCount = 3});
    expectResponse(threeBands.mid, [](const double angularFrequency) {
        const auto [low, high] = testCrossovers(angularFrequency);
        return low.allpass * high.allpass;
    });
    for (int point = 0; point < RESPONSE_POINTS; ++point) {
        EXPECT_NEAR(std::abs(transform(threeBands.mid, comparisonFrequency(point))), 1.0, RESPONSE_TOLERANCE);
    }
}

/// Band Mid and Side trims weight the analytical Linkwitz-Riley bands.
TEST(Bands, TrimsWeightTheAnalyticalBands)
{
    constexpr BandValues midTrims {0.5F, 2.0F, 0.25F};
    constexpr BandValues sideTrims {2.0F, 0.0F, 1.5F};
    const auto responses = measureResponses(
        {.crossovers = TEST_CROSSOVERS, .bandMidGains = midTrims, .bandSideGains = sideTrims, .bandCount = 3}
    );
    const auto bandSum = [](const BandValues& trims) {
        return [trims](const double angularFrequency) {
            const auto [low, high] = testCrossovers(angularFrequency);
            return static_cast<double>(trims[0]) * high.allpass * low.lowpass
                + static_cast<double>(trims[1]) * high.lowpass * low.highpass
                + static_cast<double>(trims[2]) * high.highpass * low.highpass;
        };
    };
    expectResponse(responses.mid, bandSum(midTrims));
    expectResponse(responses.side, bandSum(sideTrims));
}

/// A band's Width multiplies the global Width.
TEST(Bands, BandWidthMultipliesGlobalWidth)
{
    const auto responses = measureResponses(
        {.width = 0.5F, .crossovers = TEST_CROSSOVERS, .bandWidths = {2.0F, 1.0F, 1.0F}, .bandCount = 2}
    );
    expectResponse(responses.side, [](const double angularFrequency) {
        const auto low = testCrossovers(angularFrequency).first;
        return 1.0 * low.lowpass + 0.5 * low.highpass;
    });
}

/// Recovery follows each band's own Width: a band narrowed below 1 recovers its Side, and a band at 1 does not.
TEST(Bands, RecoveryFollowsEachBandsWidth)
{
    const StripTargets targets {
        .recovery = 1.0F,
        .crossovers = TEST_CROSSOVERS,
        .bandWidths = {1.0F, 0.5F, 1.0F},
        .bandCount = 2,
    };
    const auto [highMid, highSide] = sineMidSideRms(targets, 8000.0, true);
    EXPECT_NEAR(highMid, highSide, 0.02 * highSide);
    const auto [lowMid, lowSide] = sineMidSideRms(targets, 40.0, true);
    EXPECT_LT(lowMid, 0.01 * lowSide);
}

/// Crossovers keep their order and at least a third of an octave between them, within the frequency range.
TEST(Bands, CrossoversKeepTheirOrderAndMinimumRatio)
{
    const auto expectOrdered = [](const CrossoverValues& requested, const CrossoverValues& expected) {
        const auto ordered = orderCrossovers(requested);
        EXPECT_FLOAT_EQ(ordered[0], expected[0]);
        EXPECT_FLOAT_EQ(ordered[1], expected[1]);
    };
    expectOrdered({200.0F, 3000.0F}, {200.0F, 3000.0F});
    expectOrdered({1000.0F, 900.0F}, {1000.0F, 1000.0F * MIN_CROSSOVER_RATIO});
    expectOrdered({20'000.0F, 20'000.0F}, {20'000.0F / MIN_CROSSOVER_RATIO, 20'000.0F});
    expectOrdered({5.0F, 1.0F}, {20.0F, 20.0F * MIN_CROSSOVER_RATIO});
    expectOrdered({std::numeric_limits<float>::quiet_NaN(), 3000.0F}, {DEFAULT_LOW_CROSSOVER, 3000.0F});
}

/// One band ignores every band trim, and two bands ignore the third band's trims, bit for bit.
TEST(Bands, TrimsOutsideTheBandCountHaveNoEffect)
{
    const StripTargets extremeTrims {
        .bandMidGains = {0.0F, 4.0F, 0.0F},
        .bandSideGains = {4.0F, 0.0F, 0.0F},
        .bandWidths = {0.0F, 2.0F, 0.0F},
    };
    auto single = analyticalBuffer(2, 1024);
    MidSideStrip strip;
    strip.setTargets(extremeTrims);
    strip.prepare(TEST_SAMPLE_RATE);
    strip.process(single, 2);
    EXPECT_TRUE(bitIdentical(single, analyticalBuffer(2, 1024)));

    auto withThirdTrims = extremeTrims;
    withThirdTrims.bandCount = 2;
    auto neutralThird = withThirdTrims;
    neutralThird.bandMidGains[2] = 1.0F;
    neutralThird.bandSideGains[2] = 1.0F;
    neutralThird.bandWidths[2] = 1.0F;
    const auto render = [](const StripTargets& targets) {
        auto buffer = analyticalBuffer(2, 1024);
        MidSideStrip bandStrip;
        bandStrip.setTargets(targets);
        bandStrip.prepare(TEST_SAMPLE_RATE);
        bandStrip.process(buffer, 2);
        return buffer;
    };
    EXPECT_TRUE(bitIdentical(render(withThirdTrims), render(neutralThird)));
}

/// Soloed bands play what turning the Mid and Side trims of the other bands off plays,
/// with trims, Width, and recovery active, in stereo and mono to mono.
/// Soloing every band is soloing none, and solos of bands outside the band count do nothing, bit for bit.
TEST(Bands, SolosPlayOnlyTheSoloedBands)
{
    for (const int bandCount : {2, 3}) {
        const StripTargets base {
            .midGain = 1.2F,
            .sideGain = 0.7F,
            .width = 0.6F,
            .recovery = 1.0F,
            .crossovers = TEST_CROSSOVERS,
            .bandMidGains = {0.5F, 1.5F, 0.8F},
            .bandSideGains = {1.2F, 0.6F, 1.4F},
            .bandWidths = {1.0F, 0.5F, 1.5F},
            .bandCount = bandCount,
        };
        const unsigned every = (1U << static_cast<unsigned>(bandCount)) - 1U;
        for (unsigned mask = 1; mask < every; ++mask) {
            SCOPED_TRACE(juce::String(bandCount) + " bands, solo mask " + juce::String(static_cast<int>(mask)));
            EXPECT_LT(
                largestDifference(renderSettled(withSolos(base, mask)), renderSettled(withOnlyBands(base, mask))),
                1.0e-6F
            );
            EXPECT_LT(
                largestDifference(renderSettled(withSolos(base, mask), 1), renderSettled(withOnlyBands(base, mask), 1)),
                1.0e-6F
            );
            EXPECT_GT(largestDifference(renderSettled(withSolos(base, mask)), renderSettled(base)), 1.0e-3F);
        }
        EXPECT_TRUE(bitIdentical(renderSettled(withSolos(base, every)), renderSettled(base)));
        EXPECT_TRUE(bitIdentical(renderSettled(withSolos(base, every | 4U)), renderSettled(base)));
    }
    const StripTargets twoBands {.crossovers = TEST_CROSSOVERS, .bandMidGains = {0.5F, 1.5F, 1.0F}, .bandCount = 2};
    EXPECT_TRUE(bitIdentical(renderSettled(withSolos(twoBands, 4U)), renderSettled(twoBands)));
    const StripTargets single {.bandSolos = {false, true, false}};
    EXPECT_TRUE(bitIdentical(renderSettled(single), analyticalBuffer(2, 2048)));
}

/// With solos, Delta subtracts only the soloed bands of the input.
/// Neutral trims stay silent, and the deltas of each band soloed alone sum to the delta of every band,
/// so each plays what the processing changes in its band, in stereo and mono to mono.
TEST(Bands, DeltaSubtractsOnlyTheSoloedBands)
{
    for (const int bandCount : {2, 3}) {
        SCOPED_TRACE(bandCount);
        const StripTargets neutral {.crossovers = TEST_CROSSOVERS, .bandCount = bandCount, .delta = true};
        const StripTargets active {
            .midGain = 1.2F,
            .width = 0.7F,
            .crossovers = TEST_CROSSOVERS,
            .bandMidGains = {0.5F, 1.5F, 0.8F},
            .bandSideGains = {1.2F, 0.6F, 1.4F},
            .bandCount = bandCount,
            .swap = true,
            .invertLeft = true,
            .delta = true,
        };
        for (const int channels : {1, 2}) {
            const auto whole = renderSettled(active, channels);
            juce::AudioBuffer<float> sum(channels, whole.getNumSamples());
            sum.clear();
            for (int band = 0; band < bandCount; ++band) {
                const unsigned mask = 1U << static_cast<unsigned>(band);
                EXPECT_LT(renderSettled(withSolos(neutral, mask), channels).getMagnitude(0, 2048), 1.0e-5F);
                const auto soloed = renderSettled(withSolos(active, mask), channels);
                EXPECT_GT(largestDifference(soloed, whole), 1.0e-3F);
                for (int channel = 0; channel < channels; ++channel) {
                    sum.addFrom(channel, 0, soloed, channel, 0, soloed.getNumSamples());
                }
            }
            EXPECT_LT(largestDifference(sum, whole), 1.0e-5F);
        }
    }
}

/// A soloed band passes its own frequencies and rejects those of the other bands.
TEST(Bands, SoloedBandPassesOnlyItsFrequencies)
{
    constexpr double lowFrequency {40.0};
    constexpr double highFrequency {12'000.0};
    const double inputRms = 0.5 / std::numbers::sqrt2;
    const StripTargets bands {.bandCount = 3};
    const auto low = withSolos(bands, 1U);
    const auto high = withSolos(bands, 4U);
    for (const bool sideOnly : {false, true}) {
        const auto measured = [sideOnly](const StripTargets& targets, const double frequency) {
            const auto [mid, side] = sineMidSideRms(targets, frequency, sideOnly);
            return sideOnly ? side : mid;
        };
        EXPECT_NEAR(measured(low, lowFrequency), inputRms, 0.01 * inputRms);
        EXPECT_LT(measured(high, lowFrequency), 1.0e-3 * inputRms);
        EXPECT_NEAR(measured(high, highFrequency), inputRms, 0.01 * inputRms);
        EXPECT_LT(measured(low, highFrequency), 1.0e-3 * inputRms);
    }
}

/// Mono to mono splits through the bands and applies the band Mid trims.
TEST(Bands, MonoToMonoAppliesBandMidTrims)
{
    MidSideStrip strip;
    strip.setTargets({.crossovers = TEST_CROSSOVERS, .bandMidGains = {0.0F, 1.0F, 1.0F}, .bandCount = 2});
    strip.prepare(TEST_SAMPLE_RATE);
    juce::AudioBuffer<float> buffer(1, IMPULSE_SAMPLES);
    buffer.clear();
    buffer.setSample(0, 0, 1.0F);
    strip.process(buffer, 1);
    std::vector<double> impulseResponse(IMPULSE_SAMPLES);
    for (int sample = 0; sample < IMPULSE_SAMPLES; ++sample) {
        impulseResponse[static_cast<std::size_t>(sample)] = buffer.getSample(0, sample);
    }
    expectResponse(impulseResponse, [](const double angularFrequency) {
        return testCrossovers(angularFrequency).first.highpass;
    });
}

/// Changing the band count crossfades between topologies, so the output never jumps.
TEST(Bands, TopologyChangesAreContinuous)
{
    constexpr int stageSamples {3 * GLIDE_SAMPLES};
    const std::array<int, 4> bandCounts {1, 3, 2, 1};
    constexpr int samples {stageSamples * 4};
    juce::AudioBuffer<float> signal(2, samples);
    for (int sample = 0; sample < samples; ++sample) {
        const auto phase = static_cast<double>(sample) * 2.0 * std::numbers::pi * 50.0 / TEST_SAMPLE_RATE;
        signal.setSample(0, sample, static_cast<float>(0.5 * std::sin(phase)));
        signal.setSample(1, sample, static_cast<float>(0.5 * std::cos(phase)));
    }
    const float signalStep = largestStep(signal);
    StripTargets targets {
        .crossovers = TEST_CROSSOVERS,
        .bandMidGains = {2.0F, 0.5F, 1.0F},
        .bandSideGains = {0.5F, 2.0F, 1.0F},
    };
    MidSideStrip strip;
    strip.setTargets(targets);
    strip.prepare(TEST_SAMPLE_RATE);
    auto output = signal;
    for (std::size_t stage = 0; stage < bandCounts.size(); ++stage) {
        targets.bandCount = bandCounts.at(stage);
        strip.setTargets(targets);
        juce::AudioBuffer<float> block(
            output.getArrayOfWritePointers(), 2, static_cast<int>(stage) * stageSamples, stageSamples
        );
        strip.process(block, 2);
    }
    EXPECT_LT(largestStep(output), 4.0F * signalStep);
}

/// A crossover gliding across a low-frequency sine keeps the neutral band sum near its static unity magnitude.
/// The bands sum to an allpass for every fixed crossover, so a well-behaved time-varying filter barely overshoots.
/// Direct-form biquads whose coefficients glide build up large internal state at low frequencies,
/// which swells the output far above the input while the crossover moves.
TEST(Bands, CrossoverGlidesKeepTheNeutralSumBounded)
{
    constexpr double amplitude {0.5};
    constexpr double frequency {50.0};
    constexpr int stages {8};
    constexpr int stageSamples {2 * GLIDE_SAMPLES};
    for (const int bandCount : {2, 3}) {
        SCOPED_TRACE(bandCount);
        StripTargets targets {.crossovers = {20.0F, 8000.0F}, .bandCount = bandCount};
        MidSideStrip strip;
        strip.setTargets(targets);
        strip.prepare(TEST_SAMPLE_RATE);
        juce::AudioBuffer<float> output(2, stageSamples * (stages + 1));
        for (int sample = 0; sample < output.getNumSamples(); ++sample) {
            const auto phase = static_cast<double>(sample) * 2.0 * std::numbers::pi * frequency / TEST_SAMPLE_RATE;
            output.setSample(0, sample, static_cast<float>(amplitude * std::sin(phase)));
            output.setSample(1, sample, static_cast<float>(amplitude * std::cos(phase)));
        }
        for (int stage = 0; stage <= stages; ++stage) {
            targets.crossovers[0] = stage % 2 == 1 ? 2000.0F : 20.0F;
            strip.setTargets(targets);
            juce::AudioBuffer<float> block(output.getArrayOfWritePointers(), 2, stage * stageSamples, stageSamples);
            strip.process(block, 2);
        }
        EXPECT_LT(output.getMagnitude(0, stageSamples, stageSamples * stages), static_cast<float>(1.5 * amplitude));
    }
}

/// The processor reads the band count, the ordered crossovers, and the band trims from its parameters.
TEST(Bands, ProcessorAppliesBandParameters)
{
    const auto render = [](const double frequency) {
        MSControlProcessor processor;
        for (const auto& [parameterId, value] :
             std::vector<std::pair<juce::String, float>> {
                 {BAND_COUNT_ID, 1.0F},
                 {crossoverParameterId(0), 500.0F},
                 {bandMidParameterId(0), plugin_shared::GAIN_OFF_DB},
             })
        {
            auto* parameter = processor.getParameters().getParameter(parameterId);
            parameter->setValueNotifyingHost(parameter->convertTo0to1(value));
        }
        processor.prepareToPlay(TEST_SAMPLE_RATE, IMPULSE_SAMPLES);
        juce::AudioBuffer<float> buffer(2, IMPULSE_SAMPLES);
        for (int sample = 0; sample < IMPULSE_SAMPLES; ++sample) {
            const auto value
                = static_cast<float>(0.5 * std::sin(2.0 * std::numbers::pi * frequency * sample / TEST_SAMPLE_RATE));
            buffer.setSample(0, sample, value);
            buffer.setSample(1, sample, value);
        }
        juce::MidiBuffer midi;
        processor.processBlock(buffer, midi);
        return buffer.getRMSLevel(0, IMPULSE_SAMPLES / 2, IMPULSE_SAMPLES / 2);
    };
    EXPECT_LT(render(50.0), 0.01F);
    EXPECT_NEAR(render(8000.0), 0.5F / std::numbers::sqrt2_v<float>, 0.01F);
}
/// The 48 dB/oct slope squares fourth-order Butterworth filters:
/// band trims weight the analytical eighth-order bands, and neutral bands sum to the fourth-order allpasses.
TEST(Bands, SteeperSlopeWeightsTheAnalyticalEighthOrderBands)
{
    constexpr auto slope = plugin_shared::CrossoverSlope::decibels48;
    constexpr BandValues midTrims {0.5F, 2.0F, 0.25F};
    const auto responses
        = measureResponses({.crossovers = TEST_CROSSOVERS, .bandMidGains = midTrims, .bandCount = 3}, slope);
    expectResponse(responses.mid, [&midTrims](const double angularFrequency) {
        const auto [low, high] = testCrossovers(angularFrequency, slope);
        return static_cast<double>(midTrims[0]) * high.allpass * low.lowpass
            + static_cast<double>(midTrims[1]) * high.lowpass * low.highpass
            + static_cast<double>(midTrims[2]) * high.highpass * low.highpass;
    });
    expectResponse(responses.side, [](const double angularFrequency) {
        const auto [low, high] = testCrossovers(angularFrequency, slope);
        return low.allpass * high.allpass;
    });
}

/// Changing Slope fades the output out, switches the crossovers while it is silent, and fades the input back in,
/// so the output never steps, the latency stays zero, and the output settles to that of the new slope.
TEST(Bands, ProcessorSlopeChangesFadeThroughSilence)
{
    constexpr int blockSize {256};
    constexpr int switchBlock {16};
    constexpr int blocks {48};
    constexpr int fadeSamples {static_cast<int>(plugin_shared::PHASE_SWITCH_FADE_SECONDS * TEST_SAMPLE_RATE)};
    constexpr int switchSample {switchBlock * blockSize};
    const auto signal = [] {
        juce::AudioBuffer<float> buffer(2, blockSize * blocks);
        for (int sample = 0; sample < buffer.getNumSamples(); ++sample) {
            const auto phase = static_cast<double>(sample) * 2.0 * std::numbers::pi * 1000.0 / TEST_SAMPLE_RATE;
            buffer.setSample(0, sample, static_cast<float>(0.5 * std::sin(phase)));
            buffer.setSample(1, sample, static_cast<float>(0.25 * std::cos(phase)));
        }
        return buffer;
    }();
    const auto render = [&signal](const bool switchSlope, const float initialSlope) {
        MSControlProcessor processor;
        auto* bands = processor.getParameters().getParameter(BAND_COUNT_ID);
        bands->setValueNotifyingHost(bands->convertTo0to1(2.0F));
        auto* slope = processor.getParameters().getParameter(SLOPE_ID);
        slope->setValueNotifyingHost(initialSlope);
        processor.prepareToPlay(TEST_SAMPLE_RATE, blockSize);
        auto output = signal;
        juce::MidiBuffer midi;
        for (int block = 0; block < blocks; ++block) {
            if (switchSlope && block == switchBlock) {
                slope->setValueNotifyingHost(1.0F);
            }
            juce::AudioBuffer<float> view(output.getArrayOfWritePointers(), 2, block * blockSize, blockSize);
            processor.processBlock(view, midi);
            EXPECT_EQ(processor.getLatencySamples(), 0);
        }
        return output;
    };
    auto switched = render(true, 0.0F);
    const auto steeper = render(false, 1.0F);
    // The steps are compared around the switch, away from the start of the crossovers from silence.
    const juce::AudioBuffer<float> aroundSwitch(
        switched.getArrayOfWritePointers(), 2, switchSample - blockSize, 4 * fadeSamples
    );
    EXPECT_LT(largestStep(aroundSwitch), largestStep(signal) + 0.01F);
    EXPECT_LT(switched.getMagnitude(switchSample + fadeSamples - 2, 4), 0.01F);
    constexpr int settled {switchSample + 2 * fadeSamples + 2048};
    for (int channel = 0; channel < 2; ++channel) {
        for (int sample = settled; sample < switched.getNumSamples(); ++sample) {
            EXPECT_NEAR(switched.getSample(channel, sample), steeper.getSample(channel, sample), 1.0e-5F);
        }
    }
}

/// Crossovers at or above the Nyquist frequency of a low sample rate keep the band filters stable, for both slopes.
TEST(Bands, CrossoversAboveNyquistStayStableAtLowSampleRates)
{
    for (const double sampleRate : {8000.0, 22'050.0, 32'000.0}) {
        for (const CrossoverValues& crossovers :
             {CrossoverValues {DEFAULT_LOW_CROSSOVER, DEFAULT_HIGH_CROSSOVER}, CrossoverValues {5000.0F, 20'000.0F}})
        {
            for (const auto slope :
                 {plugin_shared::CrossoverSlope::decibels24, plugin_shared::CrossoverSlope::decibels48})
            {
                SCOPED_TRACE(
                    testing::Message() << sampleRate << " Hz, " << crossovers[1] << " Hz, " << static_cast<int>(slope)
                );
                EXPECT_TRUE(isStableAt(sampleRate, crossovers, slope));
            }
        }
    }
}

/// The band filters stay stable and bounded for any valid crossovers at any sample rate the plugin supports.
TEST(Bands, CrossoversStayStableAtEverySampleRate)
{
    EXPECT_TRUE(rc::check([] {
        const auto sampleRate = static_cast<double>(*rc::gen::inRange(8000, 192'001));
        const auto slope
            = *rc::gen::element(plugin_shared::CrossoverSlope::decibels24, plugin_shared::CrossoverSlope::decibels48);
        CrossoverValues crossovers {};
        for (auto& crossover : crossovers) {
            crossover = static_cast<float>(*rc::gen::inRange(20, 20'001));
        }
        std::ranges::sort(crossovers);
        RC_ASSERT(isStableAt(sampleRate, crossovers, slope));
    }));
}

}  // namespace esgrove::ms_control::test
