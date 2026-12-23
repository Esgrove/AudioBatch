/// Tests MS Control's zero-latency recovery: the quadrature allpass design, evaluated independently in long double,
/// the allpass difference equation against its transfer function,
/// and the recovery law, its limits, and its engagement in the processed signal.

#include "dsp/MidSideStrip.h"
#include "dsp/StripControls.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/dsp/QuadratureAllpass.h"
#include "tests/TestSignals.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <complex>
#include <cstddef>
#include <numbers>
#include <rapidcheck.h>
#include <string>
#include <utility>
#include <vector>

namespace esgrove::ms_control::test
{
namespace
{
/// Sample rates the design must cover.
constexpr std::array<double, 6> SAMPLE_RATES {44'100.0, 48'000.0, 88'200.0, 96'000.0, 176'400.0, 192'000.0};
/// Number of logarithmically spaced frequencies the independent phase check evaluates,
/// more than the design search uses, so the check does not only revisit the design's own points.
constexpr int PHASE_POINTS {4000};
/// Samples one glide takes at the test sample rate.
constexpr int GLIDE_SAMPLES {static_cast<int>(SMOOTHING_SECONDS * TEST_SAMPLE_RATE)};
/// Samples processed before measuring, which lets the allpass paths settle.
constexpr int SETTLE_SAMPLES {static_cast<int>(TEST_SAMPLE_RATE)};
/// Samples measured, a whole number of periods of every test tone.
constexpr int MEASURE_SAMPLES {static_cast<int>(TEST_SAMPLE_RATE * 0.5)};
/// Frequency of the pure Side test tone, in Hz.
constexpr double SIDE_TONE_FREQUENCY {1000.0};
/// Amplitude of the pure Side test tone.
constexpr float SIDE_TONE_AMPLITUDE {0.5F};

/// The root mean square of a signal and its correlation with another one.
struct SignalMeasurements final {
    /// Root mean square of the Mid of the output.
    double midRms {0.0};
    /// Root mean square of the Side of the output.
    double sideRms {0.0};
    /// Normalized correlation between the output Mid and Side.
    double correlation {0.0};
};

/// Evaluates one allpass path in long double at a normalized angular frequency,
/// independently of the design code: each section is (c - z^-2) / (1 - c z^-2),
/// and the quadrature path also delays by one sample.
std::complex<long double> pathResponse(
    const std::array<double, plugin_shared::MAX_QUADRATURE_SECTIONS>& coefficients,
    const std::size_t sections,
    const bool delayed,
    const long double angularFrequency
)
{
    const auto inverseSquared = std::polar(1.0L, -2.0L * angularFrequency);
    std::complex<long double> response {1.0L, 0.0L};
    for (std::size_t section = 0; section < sections; ++section) {
        const auto coefficient = static_cast<long double>(coefficients.at(section));
        response *= (coefficient - inverseSquared) / (1.0L - coefficient * inverseSquared);
    }
    if (delayed) {
        response *= std::polar(1.0L, -angularFrequency);
    }
    return response;
}

/// Returns the highest frequency the phase bound covers at a sample rate.
double highestCoveredFrequency(const double sampleRate)
{
    return std::min(plugin_shared::QUADRATURE_HIGHEST_FREQUENCY, sampleRate * plugin_shared::QUADRATURE_HIGHEST_SHARE);
}

/// Returns a prepared strip that has jumped to its targets.
MidSideStrip settledStrip(const StripTargets& targets)
{
    MidSideStrip strip;
    strip.setTargets(targets);
    strip.prepare(TEST_SAMPLE_RATE);
    return strip;
}

/// Fills a stereo buffer with a pure Side sine, the left channel the negated right, starting at a sample index.
juce::AudioBuffer<float> sideTone(const int samples, const int firstSample = 0)
{
    juce::AudioBuffer<float> buffer(2, samples);
    for (int sample = 0; sample < samples; ++sample) {
        const auto phase = 2.0 * std::numbers::pi * SIDE_TONE_FREQUENCY * (firstSample + sample) / TEST_SAMPLE_RATE;
        const auto value = static_cast<float>(static_cast<double>(SIDE_TONE_AMPLITUDE) * std::sin(phase));
        buffer.setSample(0, sample, value);
        buffer.setSample(1, sample, -value);
    }
    return buffer;
}

/// Measures the Mid and Side of a stereo buffer from a start sample to its end.
SignalMeasurements measureMidSide(const juce::AudioBuffer<float>& buffer, const int start)
{
    double midEnergy {0.0};
    double sideEnergy {0.0};
    double product {0.0};
    const int count = buffer.getNumSamples() - start;
    for (int sample = start; sample < buffer.getNumSamples(); ++sample) {
        const auto left = static_cast<double>(buffer.getSample(0, sample));
        const auto right = static_cast<double>(buffer.getSample(1, sample));
        const double mid = 0.5 * (left + right);
        const double side = 0.5 * (left - right);
        midEnergy += mid * mid;
        sideEnergy += side * side;
        product += mid * side;
    }
    const double normalizer = std::sqrt(midEnergy * sideEnergy);
    return {
        .midRms = std::sqrt(midEnergy / count),
        .sideRms = std::sqrt(sideEnergy / count),
        .correlation = normalizer > 0.0 ? product / normalizer : 0.0,
    };
}

/// Processes a buffer through a settled strip in one block and returns it.
juce::AudioBuffer<float> processSettled(const StripTargets& targets, juce::AudioBuffer<float> buffer)
{
    auto strip = settledStrip(targets);
    strip.process(buffer, 2);
    return buffer;
}
}  // namespace

/// Every designed path is stable and allpass at every supported sample rate.
/// Across the covered band, the reference path leads the quadrature path by 90 degrees within the phase bound.
TEST(QuadratureDesign, PathsAreAllpassAndInQuadratureAcrossTheBand)
{
    for (const double sampleRate : SAMPLE_RATES) {
        SCOPED_TRACE(sampleRate);
        const auto design = plugin_shared::designQuadraturePair(sampleRate);
        ASSERT_GT(design.referenceSections, 0U);
        ASSERT_GT(design.quadratureSections, 0U);
        ASSERT_LE(design.referenceSections, plugin_shared::MAX_QUADRATURE_SECTIONS);
        ASSERT_LE(design.quadratureSections, plugin_shared::MAX_QUADRATURE_SECTIONS);
        for (std::size_t section = 0; section < design.referenceSections; ++section) {
            EXPECT_LT(std::abs(design.reference.at(section)), 1.0);
        }
        for (std::size_t section = 0; section < design.quadratureSections; ++section) {
            EXPECT_LT(std::abs(design.quadrature.at(section)), 1.0);
        }
        const long double lowest = plugin_shared::QUADRATURE_LOWEST_FREQUENCY;
        const long double highest = highestCoveredFrequency(sampleRate);
        long double worstPhase {0.0L};
        long double worstMagnitude {0.0L};
        for (int point = 0; point < PHASE_POINTS; ++point) {
            const long double position = static_cast<long double>(point) / (PHASE_POINTS - 1);
            const long double frequency = lowest * std::pow(highest / lowest, position);
            const long double angularFrequency = 2.0L * std::numbers::pi_v<long double> * frequency / sampleRate;
            const auto reference = pathResponse(design.reference, design.referenceSections, false, angularFrequency);
            const auto quadrature = pathResponse(design.quadrature, design.quadratureSections, true, angularFrequency);
            worstMagnitude = std::max(
                {worstMagnitude, std::abs(std::abs(reference) - 1.0L), std::abs(std::abs(quadrature) - 1.0L)}
            );
            const long double degrees = std::arg(reference / quadrature) * 180.0L / std::numbers::pi_v<long double>;
            worstPhase = std::max(worstPhase, std::abs(degrees - 90.0L));
        }
        EXPECT_LT(worstMagnitude, 1.0e-12L);
        EXPECT_LE(worstPhase, static_cast<long double>(plugin_shared::QUADRATURE_PHASE_TOLERANCE_DEGREES));
    }
}

/// The processed paths follow their transfer functions: a steady sine comes out with the evaluated gain and phase.
TEST(QuadratureDesign, PathsProcessTheirTransferFunctions)
{
    const auto design = plugin_shared::designQuadraturePair(TEST_SAMPLE_RATE);
    for (const bool quadrature : {false, true}) {
        const auto& coefficients = quadrature ? design.quadrature : design.reference;
        const auto sections = quadrature ? design.quadratureSections : design.referenceSections;
        for (const double frequency : {60.0, 1000.0, 15'000.0}) {
            SCOPED_TRACE(std::to_string(frequency) + (quadrature ? " quadrature" : " reference"));
            plugin_shared::AllpassPath path;
            path.configure(coefficients, sections, quadrature);
            const double angularFrequency = 2.0 * std::numbers::pi * frequency / TEST_SAMPLE_RATE;
            const auto response = pathResponse(coefficients, sections, quadrature, angularFrequency);
            double worst {0.0};
            for (int sample = 0; sample < 2 * SETTLE_SAMPLES; ++sample) {
                const double output = path.process(std::sin(angularFrequency * sample));
                if (sample >= SETTLE_SAMPLES) {
                    const double expected = static_cast<double>(std::abs(response))
                        * std::sin(angularFrequency * sample + static_cast<double>(std::arg(response)));
                    worst = std::max(worst, std::abs(output - expected));
                }
            }
            EXPECT_LT(worst, 1.0e-6);
        }
    }
}

/// Below Width 1, recovery adds the quadrature Side to Mid in proportion to Recover and the removed Side,
/// while the remaining Side keeps its level.
TEST(Recovery, AddsQuadratureSideToMidByTheRecoveryLaw)
{
    for (const float recovery : {1.0F, 2.0F}) {
        SCOPED_TRACE(recovery);
        const auto output
            = processSettled({.width = 0.5F, .recovery = recovery}, sideTone(SETTLE_SAMPLES + MEASURE_SAMPLES));
        const auto measured = measureMidSide(output, SETTLE_SAMPLES);
        const double inputRms = static_cast<double>(SIDE_TONE_AMPLITUDE) / std::numbers::sqrt2;
        EXPECT_NEAR(measured.sideRms, 0.5 * inputRms, 0.005 * inputRms);
        EXPECT_NEAR(measured.midRms, static_cast<double>(recovery) * 0.5 * inputRms, 0.005 * inputRms);
        EXPECT_LT(
            std::abs(measured.correlation),
            std::sin(plugin_shared::QUADRATURE_PHASE_TOLERANCE_DEGREES * std::numbers::pi / 180.0)
        );
    }
}

/// At or above Width 1, and with Side off, recovery adds nothing to Mid.
TEST(Recovery, AddsNothingAtWidthOneOrAboveOrWithSideOff)
{
    for (const float width : {1.0F, 1.5F}) {
        SCOPED_TRACE(width);
        const auto output = processSettled({.width = width, .recovery = 2.0F}, sideTone(SETTLE_SAMPLES));
        EXPECT_EQ(measureMidSide(output, 0).midRms, 0.0);
    }
    const auto sideOff = processSettled({.sideGain = 0.0F, .width = 0.5F, .recovery = 2.0F}, sideTone(SETTLE_SAMPLES));
    EXPECT_EQ(sideOff.getMagnitude(0, SETTLE_SAMPLES), 0.0F);
}

/// With Mid off and Width 0, the output is only the recovered Side, at the level of the input Side.
TEST(Recovery, RecoversSideWithMidOff)
{
    const auto input = analyticalBuffer(2, SETTLE_SAMPLES + MEASURE_SAMPLES);
    const auto inputMeasured = measureMidSide(input, SETTLE_SAMPLES);
    const auto output = processSettled({.midGain = 0.0F, .width = 0.0F, .recovery = 1.0F}, input);
    const auto measured = measureMidSide(output, SETTLE_SAMPLES);
    EXPECT_EQ(measured.sideRms, 0.0);
    EXPECT_NEAR(measured.midRms, inputMeasured.sideRms, 0.01 * inputMeasured.sideRms);
}

/// Engaging and disengaging recovery glides, so the output never jumps between neighbouring samples.
TEST(Recovery, EngagesAndDisengagesWithoutJumps)
{
    constexpr int samples {6 * GLIDE_SAMPLES};
    juce::AudioBuffer<float> signal(2, samples);
    for (int sample = 0; sample < samples; ++sample) {
        const auto phase = static_cast<double>(sample) * 2.0 * std::numbers::pi * 50.0 / TEST_SAMPLE_RATE;
        signal.setSample(0, sample, static_cast<float>(0.5 * std::sin(phase)));
        signal.setSample(1, sample, static_cast<float>(0.5 * std::cos(phase)));
    }
    const float signalStep = largestStep(signal);
    auto strip = settledStrip({.width = 0.5F});
    auto output = signal;
    const std::array<float, 3> recoveries {0.0F, 2.0F, 0.0F};
    for (std::size_t stage = 0; stage < recoveries.size(); ++stage) {
        strip.setTargets({.width = 0.5F, .recovery = recoveries.at(stage)});
        const int start = static_cast<int>(stage) * 2 * GLIDE_SAMPLES;
        juce::AudioBuffer<float> block(output.getArrayOfWritePointers(), 2, start, 2 * GLIDE_SAMPLES);
        strip.process(block, 2);
    }
    EXPECT_LT(largestStep(output), 4.0F * signalStep);
}

/// The allpass paths keep running while the strip passes the input through,
/// so engaging recovery after a neutral stretch gives the same output as a strip that processed throughout.
TEST(Recovery, PathsKeepRunningThroughNeutralStretches)
{
    const auto input = analyticalBuffer(2, 3 * SETTLE_SAMPLES);
    const auto render = [&input](const StripTargets& early) {
        auto strip = settledStrip(early);
        auto output = input;
        juce::AudioBuffer<float> first(output.getArrayOfWritePointers(), 2, 0, SETTLE_SAMPLES);
        strip.process(first, 2);
        strip.setTargets({.width = 0.5F, .recovery = 1.0F});
        juce::AudioBuffer<float> rest(output.getArrayOfWritePointers(), 2, SETTLE_SAMPLES, 2 * SETTLE_SAMPLES);
        strip.process(rest, 2);
        return output;
    };
    const auto afterNeutral = render({});
    const auto afterProcessing = render({.midGain = 1.0F, .sideGain = 1.0F, .width = 0.999F});
    for (int channel = 0; channel < 2; ++channel) {
        for (int sample = 2 * SETTLE_SAMPLES; sample < 3 * SETTLE_SAMPLES; ++sample) {
            ASSERT_NEAR(afterNeutral.getSample(channel, sample), afterProcessing.getSample(channel, sample), 1.0e-6F);
        }
    }
}

/// A mono input has no Side, so Recover leaves mono to stereo output bit for bit unchanged.
TEST(Recovery, HasNoEffectOnMonoToStereo)
{
    const auto render = [](const float recoverPercent) {
        MSControlProcessor processor;
        juce::AudioProcessor::BusesLayout layout;
        layout.inputBuses.add(juce::AudioChannelSet::mono());
        layout.outputBuses.add(juce::AudioChannelSet::stereo());
        EXPECT_TRUE(processor.setBusesLayout(layout));
        for (const auto& [parameterId, value] :
             std::vector<std::pair<juce::String, float>> {
                 {WIDTH_ID, 0.5F},
                 {RECOVER_ID, recoverPercent},
                 {MID_ID, 3.0F},
             })
        {
            auto* parameter = processor.getParameters().getParameter(parameterId);
            parameter->setValueNotifyingHost(parameter->convertTo0to1(value));
        }
        processor.prepareToPlay(TEST_SAMPLE_RATE, MEASURE_SAMPLES);
        auto buffer = analyticalBuffer(2, MEASURE_SAMPLES);
        buffer.clear(1, 0, MEASURE_SAMPLES);
        juce::MidiBuffer midi;
        processor.processBlock(buffer, midi);
        return buffer;
    };
    EXPECT_TRUE(bitIdentical(render(200.0F), render(0.0F)));
}

/// With recovery engaged, the strip stays linear in its input.
TEST(RecoveryProperties, RecoveryIsLinear)
{
    EXPECT_TRUE(rc::check([] {
        const StripTargets targets {
            .midGain = static_cast<float>(*rc::gen::inRange(0, 9)) * 0.5F,
            .sideGain = static_cast<float>(*rc::gen::inRange(0, 9)) * 0.5F,
            .width = static_cast<float>(*rc::gen::inRange(0, 201)) * 0.01F,
            .recovery = static_cast<float>(*rc::gen::inRange(0, 201)) * 0.01F,
        };
        constexpr int samples {256};
        const auto first = analyticalBuffer(2, samples, *rc::gen::inRange(0, 48'000));
        const auto second = analyticalBuffer(2, samples, *rc::gen::inRange(0, 48'000));
        juce::AudioBuffer<float> combined(2, samples);
        for (int channel = 0; channel < 2; ++channel) {
            for (int sample = 0; sample < samples; ++sample) {
                combined.setSample(
                    channel, sample, first.getSample(channel, sample) + second.getSample(channel, sample)
                );
            }
        }
        const auto firstOutput = processSettled(targets, first);
        const auto secondOutput = processSettled(targets, second);
        const auto combinedOutput = processSettled(targets, combined);
        for (int channel = 0; channel < 2; ++channel) {
            for (int sample = 0; sample < samples; ++sample) {
                const float expected = firstOutput.getSample(channel, sample) + secondOutput.getSample(channel, sample);
                RC_ASSERT(std::abs(combinedOutput.getSample(channel, sample) - expected) <= 1.0e-5F);
            }
        }
    }));
}
}  // namespace esgrove::ms_control::test
