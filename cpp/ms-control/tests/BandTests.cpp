/// Tests MS Control's bands against analytical Linkwitz-Riley responses,
/// derived independently from the analog Butterworth prototypes through the prewarped bilinear transform:
/// the band sums of both slopes, the band trims of Mid, Side, and Width, faded slope changes, the crossover ordering,
/// recovery per band, trims that the band count leaves out, continuous topology changes,
/// and stable filters at every supported sample rate.

#include "dsp/MidSideStrip.h"
#include "dsp/StripControls.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/dsp/PhaseSwitch.h"
#include "plugin-shared/ParameterSupport.h"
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
constexpr CrossoverValues TEST_CROSSOVERS {300.0F, 4000.0F, 12'000.0F};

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

/// The Mid and Side impulse responses of a strip.
struct MidSideResponses final {
    /// Output Mid for a unit Mid impulse.
    std::vector<double> mid;
    /// Output Side for a unit Side impulse.
    std::vector<double> side;
    /// Output Mid for a unit Side impulse.
    std::vector<double> sideToMid;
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
            const auto left = static_cast<double>(buffer.getSample(0, sample));
            const auto right = static_cast<double>(buffer.getSample(1, sample));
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

/// Returns the analytical responses of the two lowest test crossovers at a normalized angular frequency.
std::pair<CrossoverResponse, CrossoverResponse> testCrossovers(
    const double angularFrequency,
    const plugin_shared::CrossoverSlope slope = plugin_shared::CrossoverSlope::decibels24
)
{
    return {
        crossoverResponse(static_cast<double>(TEST_CROSSOVERS[0]), angularFrequency, slope),
        crossoverResponse(static_cast<double>(TEST_CROSSOVERS[1]), angularFrequency, slope),
    };
}

/// Returns the analytical response of the highest test crossover, which only four bands use.
CrossoverResponse topTestCrossover(const double angularFrequency)
{
    return crossoverResponse(static_cast<double>(TEST_CROSSOVERS[2]), angularFrequency);
}

/// Returns targets whose bands above the band count hold extreme trims, which must not act.
StripTargets withUnusedTrims(StripTargets targets)
{
    for (auto band = static_cast<std::size_t>(targets.bandCount); band < MAX_BANDS; ++band) {
        targets.bandMidGains[band] = 0.0F;
        targets.bandSideGains[band] = 4.0F;
        targets.bandWidths[band] = 0.0F;
    }
    return targets;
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
        const double mid = 0.5 * static_cast<double>(buffer.getSample(0, sample) + buffer.getSample(1, sample));
        const double side = 0.5 * static_cast<double>(buffer.getSample(0, sample) - buffer.getSample(1, sample));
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

/// Returns whether a four-band strip with active trims gives finite output within a fixed bound,
/// at a sample rate with ordered crossovers and a slope, which an unstable crossover filter exceeds within the render.
bool isStableAt(const double sampleRate, const CrossoverValues& crossovers, const plugin_shared::CrossoverSlope slope)
{
    constexpr int samples {8192};
    constexpr float bound {16.0F};
    MidSideStrip strip;
    strip.setTargets({
        .width = 1.3F,
        .crossovers = crossovers,
        .bandMidGains = {0.5F, 1.5F, 0.8F, 1.2F},
        .bandSideGains = {1.2F, 0.6F, 1.4F, 0.9F},
        .bandCount = 4,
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

/// While every trim of the bands in use is neutral, every band count skips the crossovers
/// and passes the input bit for bit, whatever the trims of the bands above the count hold.
TEST(Bands, NeutralBandsSkipTheCrossovers)
{
    for (const int bandCount : {2, 3, 4}) {
        SCOPED_TRACE(bandCount);
        auto buffer = analyticalBuffer(2, 1024);
        MidSideStrip strip;
        strip.setTargets(withUnusedTrims({.crossovers = TEST_CROSSOVERS, .bandCount = bandCount}));
        strip.prepare(TEST_SAMPLE_RATE);
        EXPECT_TRUE(strip.isSettledNeutral());
        strip.process(buffer, 2);
        EXPECT_TRUE(bitIdentical(buffer, analyticalBuffer(2, 1024)));
    }
}

/// Once a trim engages the crossovers,
/// a signal whose own trims are neutral sums to one common allpass with flat magnitude:
/// the first crossover's allpass for two bands, the allpasses of the first two for three,
/// and those of all three for four.
TEST(Bands, UntrimmedSignalSumsToTheAnalyticalAllpass)
{
    constexpr BandValues trimmed {0.5F, 1.0F, 1.0F, 1.0F};
    const auto twoBandMid
        = measureResponses({.crossovers = TEST_CROSSOVERS, .bandSideGains = trimmed, .bandCount = 2}).mid;
    expectResponse(twoBandMid, [](const double angularFrequency) {
        return testCrossovers(angularFrequency).first.allpass;
    });
    const auto twoBandSide
        = measureResponses({.crossovers = TEST_CROSSOVERS, .bandMidGains = trimmed, .bandCount = 2}).side;
    expectResponse(twoBandSide, [](const double angularFrequency) {
        return testCrossovers(angularFrequency).first.allpass;
    });
    const auto threeBandMid
        = measureResponses({.crossovers = TEST_CROSSOVERS, .bandSideGains = trimmed, .bandCount = 3}).mid;
    expectResponse(threeBandMid, [](const double angularFrequency) {
        const auto [low, high] = testCrossovers(angularFrequency);
        return low.allpass * high.allpass;
    });
    const auto fourBandMid
        = measureResponses({.crossovers = TEST_CROSSOVERS, .bandSideGains = trimmed, .bandCount = 4}).mid;
    expectResponse(fourBandMid, [](const double angularFrequency) {
        const auto [low, high] = testCrossovers(angularFrequency);
        return low.allpass * high.allpass * topTestCrossover(angularFrequency).allpass;
    });
    for (int point = 0; point < RESPONSE_POINTS; ++point) {
        EXPECT_NEAR(std::abs(transform(fourBandMid, comparisonFrequency(point))), 1.0, RESPONSE_TOLERANCE);
    }
}

/// Four bands weight the analytical Linkwitz-Riley bands of all three crossovers:
/// each band is the lowpass of its crossover behind the highpasses of the lower ones,
/// and passes the allpasses of the higher ones, so the bands stay in phase.
TEST(Bands, FourBandTrimsWeightTheAnalyticalBands)
{
    constexpr BandValues midTrims {0.5F, 2.0F, 0.25F, 1.5F};
    constexpr BandValues sideTrims {2.0F, 0.0F, 1.5F, 0.5F};
    const auto responses = measureResponses(
        {.crossovers = TEST_CROSSOVERS, .bandMidGains = midTrims, .bandSideGains = sideTrims, .bandCount = 4}
    );
    const auto bandSum = [](const BandValues& trims) {
        return [trims](const double angularFrequency) {
            const auto [low, high] = testCrossovers(angularFrequency);
            const auto top = topTestCrossover(angularFrequency);
            return static_cast<double>(trims[0]) * top.allpass * high.allpass * low.lowpass
                + static_cast<double>(trims[1]) * top.allpass * high.lowpass * low.highpass
                + static_cast<double>(trims[2]) * top.lowpass * high.highpass * low.highpass
                + static_cast<double>(trims[3]) * top.highpass * high.highpass * low.highpass;
        };
    };
    expectResponse(responses.mid, bandSum(midTrims));
    expectResponse(responses.side, bandSum(sideTrims));
}

/// Band Mid and Side trims weight the analytical Linkwitz-Riley bands.
TEST(Bands, TrimsWeightTheAnalyticalBands)
{
    constexpr BandValues midTrims {0.5F, 2.0F, 0.25F, 1.0F};
    constexpr BandValues sideTrims {2.0F, 0.0F, 1.5F, 1.0F};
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
        {.width = 0.5F, .crossovers = TEST_CROSSOVERS, .bandWidths = {2.0F, 1.0F, 1.0F, 1.0F}, .bandCount = 2}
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
        .bandWidths = {1.0F, 0.5F, 1.0F, 1.0F},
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
    constexpr float ratio {MIN_CROSSOVER_RATIO};
    const auto expectOrdered = [](const CrossoverValues& requested, const CrossoverValues& expected) {
        const auto ordered = orderCrossovers(requested);
        for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
            EXPECT_FLOAT_EQ(ordered.at(crossover), expected.at(crossover)) << crossover;
        }
    };
    expectOrdered({200.0F, 3000.0F, 9000.0F}, {200.0F, 3000.0F, 9000.0F});
    expectOrdered({1000.0F, 900.0F, 800.0F}, {1000.0F, 1000.0F * ratio, 1000.0F * ratio * ratio});
    expectOrdered({20'000.0F, 20'000.0F, 20'000.0F}, {20'000.0F / ratio / ratio, 20'000.0F / ratio, 20'000.0F});
    expectOrdered({5.0F, 1.0F, 1.0F}, {20.0F, 20.0F * ratio, 20.0F * ratio * ratio});
    const float missing = std::numeric_limits<float>::quiet_NaN();
    expectOrdered({missing, 3000.0F, missing}, {DEFAULT_CROSSOVERS[0], 3000.0F, DEFAULT_CROSSOVERS[2]});
}

/// Two bands ignore the trims of the third and fourth bands, and three those of the fourth, bit for bit.
TEST(Bands, TrimsOutsideTheBandCountHaveNoEffect)
{
    const auto render = [](const StripTargets& targets) {
        auto buffer = analyticalBuffer(2, 1024);
        MidSideStrip bandStrip;
        bandStrip.setTargets(targets);
        bandStrip.prepare(TEST_SAMPLE_RATE);
        bandStrip.process(buffer, 2);
        return buffer;
    };
    for (const int bandCount : {2, 3}) {
        SCOPED_TRACE(bandCount);
        const StripTargets trimmed {
            .crossovers = TEST_CROSSOVERS,
            .bandMidGains = {0.5F, 2.0F, 1.0F, 1.0F},
            .bandSideGains = {2.0F, 0.5F, 1.0F, 1.0F},
            .bandCount = bandCount,
        };
        EXPECT_TRUE(bitIdentical(render(withUnusedTrims(trimmed)), render(trimmed)));
        EXPECT_FALSE(bitIdentical(render(trimmed), analyticalBuffer(2, 1024)));
    }
}

/// The first band trim to leave neutral fades the crossovers in and the last to return fades them out,
/// so the output never jumps, and the strip passes the input bit for bit again once the glides settle.
TEST(Bands, CrossoversFadeInAndOutWithTheTrims)
{
    constexpr int stageSamples {3 * GLIDE_SAMPLES};
    constexpr int samples {stageSamples * 3};
    juce::AudioBuffer<float> signal(2, samples);
    for (int sample = 0; sample < samples; ++sample) {
        const auto phase = static_cast<double>(sample) * 2.0 * std::numbers::pi * 300.0 / TEST_SAMPLE_RATE;
        signal.setSample(0, sample, static_cast<float>(0.5 * std::sin(phase)));
        signal.setSample(1, sample, static_cast<float>(0.5 * std::sin(1.5 * phase)));
    }
    for (const int bandCount : {2, 4}) {
        SCOPED_TRACE(bandCount);
        const StripTargets neutral {.crossovers = TEST_CROSSOVERS, .bandCount = bandCount};
        auto trimmed = neutral;
        trimmed.bandMidGains[0] = 1.5F;
        trimmed.bandSideGains[1] = 0.5F;
        MidSideStrip strip;
        strip.setTargets(neutral);
        strip.prepare(TEST_SAMPLE_RATE);
        auto output = signal;
        const auto stage = [&](const int index) {
            return juce::AudioBuffer<float>(output.getArrayOfWritePointers(), 2, index * stageSamples, stageSamples);
        };
        const std::array<StripTargets, 3> stages {trimmed, neutral, neutral};
        for (std::size_t index = 0; index < stages.size(); ++index) {
            strip.setTargets(stages.at(index));
            auto block = stage(static_cast<int>(index));
            strip.process(block, 2);
        }
        EXPECT_LT(largestStep(output), 1.5F * largestStep(signal));
        EXPECT_FALSE(
            bitIdentical(stage(0), juce::AudioBuffer<float>(signal.getArrayOfWritePointers(), 2, 0, stageSamples))
        );
        EXPECT_TRUE(strip.isSettledNeutral());
        EXPECT_TRUE(bitIdentical(
            stage(2), juce::AudioBuffer<float>(signal.getArrayOfWritePointers(), 2, 2 * stageSamples, stageSamples)
        ));
    }
}

/// Soloed bands play what turning the Mid and Side trims of the other bands off plays,
/// with trims, Width, and recovery active, in stereo and mono to mono.
/// Soloing every band is soloing none, and solos of bands outside the band count do nothing, bit for bit.
TEST(Bands, SolosPlayOnlyTheSoloedBands)
{
    for (const int bandCount : {2, 3, 4}) {
        const StripTargets base {
            .midGain = 1.2F,
            .sideGain = 0.7F,
            .width = 0.6F,
            .recovery = 1.0F,
            .crossovers = TEST_CROSSOVERS,
            .bandMidGains = {0.5F, 1.5F, 0.8F, 1.3F},
            .bandSideGains = {1.2F, 0.6F, 1.4F, 0.7F},
            .bandWidths = {1.0F, 0.5F, 1.5F, 0.8F},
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
        EXPECT_TRUE(bitIdentical(renderSettled(withSolos(base, every | 8U)), renderSettled(base)));
    }
    const StripTargets twoBands {
        .crossovers = TEST_CROSSOVERS,
        .bandMidGains = {0.5F, 1.5F, 1.0F, 1.0F},
        .bandCount = 2,
    };
    EXPECT_TRUE(bitIdentical(renderSettled(withSolos(twoBands, 4U)), renderSettled(twoBands)));
    const StripTargets neutral {.bandSolos = {false, false, true, true}};
    EXPECT_TRUE(bitIdentical(renderSettled(neutral), analyticalBuffer(2, 2048)));
}

/// With solos, Delta subtracts only the soloed bands of the input.
/// Neutral trims stay silent, and the deltas of each band soloed alone sum to the delta of every band,
/// so each plays what the processing changes in its band, in stereo and mono to mono.
TEST(Bands, DeltaSubtractsOnlyTheSoloedBands)
{
    for (const int bandCount : {2, 3, 4}) {
        SCOPED_TRACE(bandCount);
        const StripTargets neutral {.crossovers = TEST_CROSSOVERS, .bandCount = bandCount, .delta = true};
        const StripTargets active {
            .midGain = 1.2F,
            .width = 0.7F,
            .crossovers = TEST_CROSSOVERS,
            .bandMidGains = {0.5F, 1.5F, 0.8F, 1.3F},
            .bandSideGains = {1.2F, 0.6F, 1.4F, 0.7F},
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
    const StripTargets bands {.crossovers = TEST_CROSSOVERS, .bandCount = 3};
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
    strip.setTargets({.crossovers = TEST_CROSSOVERS, .bandMidGains = {0.0F, 1.0F, 1.0F, 1.0F}, .bandCount = 2});
    strip.prepare(TEST_SAMPLE_RATE);
    juce::AudioBuffer<float> buffer(1, IMPULSE_SAMPLES);
    buffer.clear();
    buffer.setSample(0, 0, 1.0F);
    strip.process(buffer, 1);
    std::vector<double> impulseResponse(IMPULSE_SAMPLES);
    for (int sample = 0; sample < IMPULSE_SAMPLES; ++sample) {
        impulseResponse[static_cast<std::size_t>(sample)] = static_cast<double>(buffer.getSample(0, sample));
    }
    expectResponse(impulseResponse, [](const double angularFrequency) {
        return testCrossovers(angularFrequency).first.highpass;
    });
}

/// Changing the band count crossfades between topologies, so the output never jumps.
TEST(Bands, TopologyChangesAreContinuous)
{
    constexpr int stageSamples {3 * GLIDE_SAMPLES};
    const std::array<int, 4> bandCounts {2, 4, 3, 2};
    constexpr int samples {stageSamples * 4};
    juce::AudioBuffer<float> signal(2, samples);
    for (int sample = 0; sample < samples; ++sample) {
        const auto phase = static_cast<double>(sample) * 2.0 * std::numbers::pi * 50.0 / TEST_SAMPLE_RATE;
        // Both channels start at zero, so the crossovers of the first band count start without a step.
        signal.setSample(0, sample, static_cast<float>(0.5 * std::sin(phase)));
        signal.setSample(1, sample, static_cast<float>(0.5 * std::sin(1.5 * phase)));
    }
    const float signalStep = largestStep(signal);
    StripTargets targets {
        .crossovers = TEST_CROSSOVERS,
        .bandMidGains = {2.0F, 0.5F, 1.0F, 1.5F},
        .bandSideGains = {0.5F, 2.0F, 1.0F, 0.5F},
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

/// A crossover gliding across a low-frequency sine keeps the band sum near its static unity magnitude.
/// One trim a hair off neutral keeps the crossovers engaged, because neutral bands skip them.
/// The bands sum to an allpass for every fixed crossover, so a well-behaved time-varying filter barely overshoots.
/// Direct-form biquads whose coefficients glide build up large internal state at low frequencies,
/// which swells the output far above the input while the crossover moves.
TEST(Bands, CrossoverGlidesKeepTheNeutralSumBounded)
{
    constexpr double amplitude {0.5};
    constexpr double frequency {50.0};
    constexpr int stages {8};
    constexpr int stageSamples {2 * GLIDE_SAMPLES};
    for (const int bandCount : {2, 3, 4}) {
        SCOPED_TRACE(bandCount);
        StripTargets targets {
            .crossovers = {20.0F, 8000.0F, 16'000.0F},
            .bandSideGains = {1.0001F, 1.0F, 1.0F, 1.0F},
            .bandCount = bandCount,
        };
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
                 {BAND_COUNT_ID, 0.0F},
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
    constexpr BandValues midTrims {0.5F, 2.0F, 0.25F, 1.0F};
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
        // A band trim engages the crossovers, whose slope neutral bands would not pass.
        auto* trim = processor.getParameters().getParameter(bandMidParameterId(3));
        trim->setValueNotifyingHost(trim->convertTo0to1(-6.0F));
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
             {CrossoverValues {DEFAULT_CROSSOVERS}, CrossoverValues {5000.0F, 16'000.0F, 20'000.0F}})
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
