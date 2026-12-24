/// Tests MS Control's linear-phase mode through LinearPhaseStrip and the real processor:
/// the exact delayed neutral output in every layout and band count,
/// the latency and tail after every way of changing the mode and on any thread,
/// bands that sum to the delayed input with the shared crossover magnitudes and a symmetric response,
/// recovery that never filters Mid, a silent neutral Delta, block-split and offline independence,
/// and the faded switches between the phase modes.

#include "dsp/LinearPhaseStrip.h"
#include "dsp/StripControls.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/dsp/CrossoverDesign.h"
#include "plugin-shared/dsp/LinearPhaseBank.h"
#include "plugin-shared/dsp/PhaseSwitch.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/tests/PresetWorkflowTestSupport.h"
#include "tests/TestSignals.h"

#include <gtest/gtest.h>

#include <juce_audio_basics/juce_audio_basics.h>
#include <juce_audio_processors/juce_audio_processors.h>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <complex>
#include <cstddef>
#include <numbers>
#include <span>
#include <thread>
#include <utility>
#include <vector>

namespace esgrove::ms_control::test
{
namespace
{
/// Block size of the linear-phase tests.
constexpr int BLOCK_SIZE {512};
/// Latency of the linear-phase mode at the test sample rate: the kernel half length and one partition.
constexpr int LATENCY {plugin_shared::REFERENCE_HALF_LENGTH + plugin_shared::PARTITION_SIZE};
/// Kernel half length at the test sample rate.
constexpr int HALF_LENGTH {plugin_shared::REFERENCE_HALF_LENGTH};
/// Crossovers of the band tests, in Hz.
constexpr CrossoverValues TEST_CROSSOVERS {300.0F, 4000.0F, 12'000.0F};
/// Largest difference between a realized band magnitude and the shared crossover target at the test crossovers.
constexpr double MAGNITUDE_TOLERANCE {0.01};

/// Builds a layout with one main input and one main output bus.
juce::AudioProcessor::BusesLayout busLayout(const juce::AudioChannelSet& input, const juce::AudioChannelSet& output)
{
    juce::AudioProcessor::BusesLayout buses;
    buses.inputBuses.add(input);
    buses.outputBuses.add(output);
    return buses;
}

/// Sets a parameter to a plain value, as a host would.
void setPlain(MSControlProcessor& processor, const juce::String& parameterId, const float value)
{
    auto* parameter = processor.getParameters().getParameter(parameterId);
    ASSERT_NE(parameter, nullptr) << parameterId;
    parameter->setValueNotifyingHost(parameter->convertTo0to1(value));
}

/// Returns whether the first crossovers a bank uses equal requested crossovers bit for bit.
bool sameCrossovers(const plugin_shared::BankCrossovers& active, const CrossoverValues& requested)
{
    return std::ranges::equal(
        std::span(active).first(requested.size()), requested, [](const float left, const float right) {
            return juce::exactlyEqual(left, right);
        }
    );
}

/// Processes a buffer in place through a prepared processor, in blocks of a fixed size.
void renderBlocks(MSControlProcessor& processor, juce::AudioBuffer<float>& buffer, const int blockSize)
{
    juce::MidiBuffer midi;
    for (int start = 0; start < buffer.getNumSamples(); start += blockSize) {
        const int length = std::min(blockSize, buffer.getNumSamples() - start);
        juce::AudioBuffer<float> block(buffer.getArrayOfWritePointers(), buffer.getNumChannels(), start, length);
        processor.processBlock(block, midi);
    }
}

/// Processes a buffer in place through a prepared linear-phase strip with fixed targets.
juce::AudioBuffer<float> renderStrip(const StripTargets& targets, juce::AudioBuffer<float> buffer)
{
    LinearPhaseStrip strip;
    strip.setTargets(targets);
    strip.prepare(TEST_SAMPLE_RATE, buffer.getNumChannels());
    strip.process(buffer, buffer.getNumChannels());
    strip.release();
    return buffer;
}

/// Returns a stereo buffer holding one impulse in Mid, on both channels, at sample 0.
juce::AudioBuffer<float> midImpulse(const int samples)
{
    juce::AudioBuffer<float> buffer(2, samples);
    buffer.clear();
    buffer.setSample(0, 0, 1.0F);
    buffer.setSample(1, 0, 1.0F);
    return buffer;
}

/// Returns the magnitude of the Mid of an output at a frequency, from its discrete-time Fourier transform.
double midMagnitude(const juce::AudioBuffer<float>& buffer, const double frequency)
{
    std::complex<double> sum {0.0, 0.0};
    const double step = 2.0 * std::numbers::pi * frequency / TEST_SAMPLE_RATE;
    for (int sample = 0; sample < buffer.getNumSamples(); ++sample) {
        const double mid = 0.5 * static_cast<double>(buffer.getSample(0, sample) + buffer.getSample(1, sample));
        sum += mid * std::polar(1.0, -step * static_cast<double>(sample));
    }
    return std::abs(sum);
}

/// Returns a stereo buffer of sines: a Mid tone and a Side tone of the given amplitudes and frequency.
juce::AudioBuffer<float> midSideSine(
    const int samples,
    const double frequency,
    const double midAmplitude,
    const double sideAmplitude
)
{
    juce::AudioBuffer<float> buffer(2, samples);
    for (int sample = 0; sample < samples; ++sample) {
        const double phase = 2.0 * std::numbers::pi * frequency * static_cast<double>(sample) / TEST_SAMPLE_RATE;
        const double mid = midAmplitude * std::sin(phase);
        const double side = sideAmplitude * std::sin(phase);
        buffer.setSample(0, sample, static_cast<float>(mid + side));
        buffer.setSample(1, sample, static_cast<float>(mid - side));
    }
    return buffer;
}

/// Expects every output sample to be the input sample one latency earlier, bit for bit, and silence before it.
/// The output channel reads the input channel of the same index, or the first one for a mono input.
void expectDelayedInput(const juce::AudioBuffer<float>& output, const juce::AudioBuffer<float>& input, const int from)
{
    for (int channel = 0; channel < output.getNumChannels(); ++channel) {
        const int source = std::min(channel, input.getNumChannels() - 1);
        for (int sample = from; sample < output.getNumSamples(); ++sample) {
            const float expected = sample < LATENCY ? 0.0F : input.getSample(source, sample - LATENCY);
            if (!juce::exactlyEqual(output.getSample(channel, sample), expected)) {
                ADD_FAILURE() << "channel " << channel << " sample " << sample;
                return;
            }
        }
    }
}
}  // namespace

/// Neutral settings give the input delayed by the latency, bit for bit,
/// in every layout and with one, two, or three bands.
TEST(LinearPhase, NeutralOutputIsTheDelayedInputBitForBit)
{
    const auto mono = juce::AudioChannelSet::mono();
    const auto stereo = juce::AudioChannelSet::stereo();
    for (const auto& [input, output] : {std::pair {mono, mono}, std::pair {stereo, stereo}, std::pair {mono, stereo}}) {
        for (std::size_t bands = MIN_BANDS; bands <= MAX_BANDS; ++bands) {
            SCOPED_TRACE(
                input.getDescription() + " to " + output.getDescription() + ", " + juce::String(bands) + " bands"
            );
            MSControlProcessor processor;
            ASSERT_TRUE(processor.setBusesLayout(busLayout(input, output)));
            setPlain(processor, PHASE_ID, 0.0F);
            setPlain(processor, BAND_COUNT_ID, static_cast<float>(bands - MIN_BANDS));
            processor.prepareToPlay(TEST_SAMPLE_RATE, BLOCK_SIZE);
            const int samples = LATENCY + 4 * BLOCK_SIZE;
            const auto source = analyticalBuffer(input.size(), samples);
            juce::AudioBuffer<float> buffer(output.size(), samples);
            for (int channel = 0; channel < output.size(); ++channel) {
                buffer.copyFrom(channel, 0, source, std::min(channel, input.size() - 1), 0, samples);
            }
            renderBlocks(processor, buffer, BLOCK_SIZE);
            expectDelayedInput(buffer, source, 0);
            processor.releaseResources();
        }
    }
}

/// Linear-phase mode reports its latency and tail in every layout, and minimum-phase mode none.
/// Changing Phase by hand, by recalling an A/B slot, and by restoring host state publishes the new latency at once.
TEST(LinearPhase, LatencyAndTailFollowEveryWayOfChangingTheMode)
{
    const auto mono = juce::AudioChannelSet::mono();
    const auto stereo = juce::AudioChannelSet::stereo();
    for (const auto& [input, output] : {std::pair {mono, mono}, std::pair {stereo, stereo}, std::pair {mono, stereo}}) {
        SCOPED_TRACE(input.getDescription() + " to " + output.getDescription());
        MSControlProcessor processor;
        ASSERT_TRUE(processor.setBusesLayout(busLayout(input, output)));
        setPlain(processor, PHASE_ID, 0.0F);
        processor.prepareToPlay(TEST_SAMPLE_RATE, BLOCK_SIZE);
        EXPECT_EQ(processor.getLatencySamples(), LATENCY);
        EXPECT_DOUBLE_EQ(processor.getTailLengthSeconds(), HALF_LENGTH / TEST_SAMPLE_RATE);
        processor.releaseResources();
    }

    MSControlProcessor processor;
    processor.prepareToPlay(TEST_SAMPLE_RATE, BLOCK_SIZE);
    EXPECT_EQ(processor.getLatencySamples(), 0);
    EXPECT_DOUBLE_EQ(processor.getTailLengthSeconds(), 0.0);
    setPlain(processor, PHASE_ID, 0.0F);
    EXPECT_EQ(processor.getLatencySamples(), LATENCY);
    EXPECT_DOUBLE_EQ(processor.getTailLengthSeconds(), HALF_LENGTH / TEST_SAMPLE_RATE);

    ASSERT_TRUE(processor.selectComparisonSlot(1));
    setPlain(processor, PHASE_ID, 1.0F);
    EXPECT_EQ(processor.getLatencySamples(), 0);
    ASSERT_TRUE(processor.selectComparisonSlot(0));
    EXPECT_EQ(processor.getLatencySamples(), LATENCY);
    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_EQ(processor.getLatencySamples(), 0);

    juce::MemoryBlock linearState;
    {
        MSControlProcessor linear;
        setPlain(linear, PHASE_ID, 0.0F);
        linear.getStateInformation(linearState);
    }
    processor.setStateInformation(linearState.getData(), static_cast<int>(linearState.getSize()));
    EXPECT_EQ(processor.getLatencySamples(), LATENCY);
    processor.releaseResources();
}

/// A host that changes Phase off the message thread, as JUCE's VST3 wrapper does with automation during playback,
/// gets the new latency from the message-thread timer within a bounded wait, never from the thread that changed it.
TEST(LinearPhase, PhaseChangesOffTheMessageThreadPublishTheLatencyOnTheMessageThread)
{
    MSControlProcessor processor;
    setPlain(processor, PHASE_ID, 0.0F);
    processor.prepareToPlay(TEST_SAMPLE_RATE, BLOCK_SIZE);
    ASSERT_EQ(processor.getLatencySamples(), LATENCY);
    std::thread worker([&processor] { setPlain(processor, PHASE_ID, 1.0F); });
    worker.join();
    EXPECT_EQ(processor.getLatencySamples(), LATENCY);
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
TEST(LinearPhase, PreparationOffTheMessageThreadRepublishesItsLatency)
{
    constexpr double newSampleRate {96'000.0};
    MSControlProcessor reference;
    setPlain(reference, PHASE_ID, 0.0F);
    reference.prepareToPlay(newSampleRate, BLOCK_SIZE);
    const int expected = reference.getLatencySamples();
    reference.releaseResources();

    MSControlProcessor processor;
    setPlain(processor, PHASE_ID, 0.0F);
    processor.prepareToPlay(TEST_SAMPLE_RATE, BLOCK_SIZE);
    ASSERT_NE(processor.getLatencySamples(), expected);
    std::thread worker([&processor] { processor.prepareToPlay(newSampleRate, BLOCK_SIZE); });
    worker.join();
    // The message-thread publication computed before the preparation lands after it.
    processor.setLatencySamples(LATENCY);
    const auto deadline = juce::Time::getMillisecondCounterHiRes() + 3000.0;
    while (processor.getLatencySamples() != expected && juce::Time::getMillisecondCounterHiRes() < deadline) {
        plugin_shared::test::pumpPresetEvents();
    }
    EXPECT_EQ(processor.getLatencySamples(), expected);
    processor.releaseResources();
}

/// Moving the crossovers twice while the strip idles,
/// as it does while minimum phase plays, leaves its bank on the newest ones,
/// so a switch to linear phase starts with the kernels of a fresh strip prepared with the final crossovers,
/// rather than crossfading from the first request.
TEST(LinearPhase, IdleStripFollowsTheNewestCrossovers)
{
    constexpr CrossoverValues first {200.0F, 3000.0F, 9000.0F};
    constexpr CrossoverValues last {450.0F, 6000.0F, 12'000.0F};
    LinearPhaseStrip strip;
    strip.setTargets({.bandCount = 3});
    strip.prepare(TEST_SAMPLE_RATE, 2);
    const auto followFor = [&strip](const CrossoverValues& crossovers) {
        strip.setTargets({.crossovers = crossovers, .bandCount = 3});
        const auto deadline = juce::Time::getMillisecondCounterHiRes() + 3000.0;
        while (!sameCrossovers(strip.getActiveCrossovers(), crossovers)
               && juce::Time::getMillisecondCounterHiRes() < deadline)
        {
            strip.followCrossovers();
            std::this_thread::sleep_for(std::chrono::milliseconds(5));
        }
    };
    followFor(first);
    followFor(last);
    LinearPhaseStrip fresh;
    fresh.setTargets({.crossovers = last, .bandCount = 3});
    fresh.prepare(TEST_SAMPLE_RATE, 2);
    EXPECT_TRUE(sameCrossovers(strip.getActiveCrossovers(), last));
    EXPECT_TRUE(sameCrossovers(fresh.getActiveCrossovers(), last));
    strip.release();
    fresh.release();
}

/// Each band alone, with the others off, sums with the others to the delayed input,
/// because the bands are differences of the same linear-phase lowpasses.
TEST(LinearPhase, BandsSumToTheDelayedInput)
{
    const int samples = LATENCY + 4 * BLOCK_SIZE;
    const auto input = analyticalBuffer(2, samples);
    juce::AudioBuffer<float> sum(2, samples);
    sum.clear();
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        BandValues alone {};
        alone[band] = 1.0F;
        const auto output = renderStrip(
            {
                .crossovers = TEST_CROSSOVERS,
                .bandMidGains = alone,
                .bandSideGains = alone,
                .bandCount = static_cast<int>(MAX_BANDS),
            },
            input
        );
        for (int channel = 0; channel < 2; ++channel) {
            sum.addFrom(channel, 0, output, channel, 0, samples);
        }
    }
    for (int channel = 0; channel < 2; ++channel) {
        for (int sample = LATENCY; sample < samples; ++sample) {
            EXPECT_NEAR(sum.getSample(channel, sample), input.getSample(channel, sample - LATENCY), 1.0e-5F);
        }
    }
}

/// A band's magnitude follows the shared linear-phase crossover target,
/// and its impulse response is symmetric about the latency, so every frequency is delayed equally.
TEST(LinearPhase, BandsFollowTheSharedCrossoverMagnitudesWithLinearPhase)
{
    const int samples = LATENCY + HALF_LENGTH + 1;
    const auto high = renderStrip(
        {.crossovers = TEST_CROSSOVERS, .bandMidGains = {0.0F, 1.0F, 1.0F, 1.0F}, .bandCount = 2}, midImpulse(samples)
    );
    const auto low = renderStrip(
        {.crossovers = TEST_CROSSOVERS, .bandMidGains = {1.0F, 0.0F, 0.0F, 1.0F}, .bandCount = 2}, midImpulse(samples)
    );
    for (const double frequency : {40.0, 150.0, 250.0, 300.0, 360.0, 600.0, 2000.0, 12'000.0}) {
        SCOPED_TRACE(frequency);
        const double lowpass
            = plugin_shared::crossoverLowpassMagnitude(frequency, static_cast<double>(TEST_CROSSOVERS[0]));
        EXPECT_NEAR(midMagnitude(low, frequency), lowpass, MAGNITUDE_TOLERANCE);
        EXPECT_NEAR(midMagnitude(high, frequency), 1.0 - lowpass, MAGNITUDE_TOLERANCE);
    }
    for (int offset = 1; offset <= HALF_LENGTH; ++offset) {
        EXPECT_NEAR(low.getSample(0, LATENCY - offset), low.getSample(0, LATENCY + offset), 1.0e-6F) << offset;
    }
}

/// Recovery adds the quadrature Side to Mid without passing Mid through an allpass:
/// a Mid-only input leaves the output the delayed input while recovery is engaged,
/// and a Side-only sine narrowed to mono recovers into Mid at its own level, 90 degrees from the delayed Side.
TEST(LinearPhase, RecoveryAddsTheQuadratureSideWithoutFilteringMid)
{
    const int samples = 2 * LATENCY + 8 * BLOCK_SIZE;
    const auto midOnly = midSideSine(samples, 180.0, 0.5, 0.0);
    const auto recovered = renderStrip({.width = 0.5F, .recovery = 2.0F, .bandCount = 3}, midOnly);
    for (int channel = 0; channel < 2; ++channel) {
        for (int sample = LATENCY; sample < samples; ++sample) {
            EXPECT_NEAR(recovered.getSample(channel, sample), midOnly.getSample(channel, sample - LATENCY), 1.0e-6F);
        }
    }

    const auto sideOnly = midSideSine(samples, 1000.0, 0.0, 0.5);
    const auto narrowed = renderStrip({.width = 0.0F, .recovery = 1.0F}, sideOnly);
    double midEnergy {0.0};
    double sideEnergy {0.0};
    double inputEnergy {0.0};
    double crossEnergy {0.0};
    for (int sample = 2 * LATENCY; sample < samples; ++sample) {
        const double mid = 0.5 * static_cast<double>(narrowed.getSample(0, sample) + narrowed.getSample(1, sample));
        const double side = 0.5 * static_cast<double>(narrowed.getSample(0, sample) - narrowed.getSample(1, sample));
        const double inputSide = 0.5
            * static_cast<double>(sideOnly.getSample(0, sample - LATENCY) - sideOnly.getSample(1, sample - LATENCY));
        midEnergy += mid * mid;
        sideEnergy += side * side;
        inputEnergy += inputSide * inputSide;
        crossEnergy += mid * inputSide;
    }
    EXPECT_NEAR(std::sqrt(midEnergy / inputEnergy), 1.0, 0.01);
    EXPECT_LT(sideEnergy, 1.0e-12);
    EXPECT_LT(std::abs(crossEnergy) / inputEnergy, 0.01);
}

/// Recovery already reads quadrature Side when an inversion starts partway through a partition.
/// Muting Mid and narrowing the soloed band isolates the new quadrature Mid contribution.
TEST(LinearPhase, InversionRequestsWarmQuadratureMidAfterSideInTheSamePartition)
{
    constexpr int start = 40 * plugin_shared::PARTITION_SIZE + 37;
    constexpr int samples = start + 5 * plugin_shared::PARTITION_SIZE;
    auto actual = midSideSine(samples, 1000.0, 0.5, 0.0);
    StripTargets targets {.midGain = 0.0F, .width = 0.0F, .recovery = 1.0F};
    targets.bandSolos[1] = true;
    LinearPhaseStrip strip;
    strip.setTargets(targets);
    strip.prepare(TEST_SAMPLE_RATE, 2);
    juce::AudioBuffer<float> before(actual.getArrayOfWritePointers(), 2, start);
    strip.process(before, 2);
    targets.routing[1].invertRight = true;
    strip.setTargets(targets);
    juce::AudioBuffer<float> after(actual.getArrayOfWritePointers(), 2, start, samples - start);
    strip.process(after, 2);
    strip.release();
    const auto reference = renderStrip(targets, midSideSine(samples, 1000.0, 0.5, 0.0));
    ASSERT_GT(reference.getMagnitude(start, plugin_shared::PARTITION_SIZE), 0.4F);
    juce::SmoothedValue<float> weight(0.0F);
    weight.reset(TEST_SAMPLE_RATE, SMOOTHING_SECONDS);
    weight.setTargetValue(1.0F);
    for (int sample = start; sample < samples; ++sample) {
        ASSERT_EQ(actual.getSample(0, sample), weight.getNextValue() * reference.getSample(0, sample)) << sample;
    }
}

/// Delta subtracts the delayed input, so neutral band trims with recovery engaged at Width 1 are silent,
/// and a band trim plays exactly what it changes.
TEST(LinearPhase, NeutralDeltaIsSilent)
{
    const int samples = LATENCY + 8 * BLOCK_SIZE;
    const auto input = analyticalBuffer(2, samples);
    const auto delta = renderStrip(
        {.recovery = 1.0F, .crossovers = TEST_CROSSOVERS, .bandCount = 3, .listen = Listen::delta}, input
    );
    EXPECT_LT(delta.getMagnitude(0, samples), 1.0e-6F);

    const auto trimmed = renderStrip(
        {
            .crossovers = TEST_CROSSOVERS,
            .bandMidGains = {2.0F, 1.0F, 1.0F, 1.0F},
            .bandCount = 3,
            .listen = Listen::delta,
        },
        input
    );
    EXPECT_GT(trimmed.getMagnitude(LATENCY, samples - LATENCY), 0.1F);
}

/// Soloed bands play what turning the Mid and Side trims of the other bands off plays, in stereo and mono to mono,
/// and soloing every band is soloing none, bit for bit.
TEST(LinearPhase, SolosPlayOnlyTheSoloedBands)
{
    const int samples = LATENCY + 4 * BLOCK_SIZE;
    for (const int bandCount : {2, 3}) {
        const StripTargets base {
            .midGain = 1.2F,
            .sideGain = 0.7F,
            .width = 0.6F,
            .recovery = 1.0F,
            .crossovers = TEST_CROSSOVERS,
            .bandMidGains = {0.5F, 1.5F, 0.8F, 1.0F},
            .bandSideGains = {1.2F, 0.6F, 1.4F, 1.0F},
            .bandCount = bandCount,
        };
        for (const int channels : {1, 2}) {
            const auto input = analyticalBuffer(channels, samples);
            const auto whole = renderStrip(base, input);
            auto everySolo = base;
            for (int band = 0; band < bandCount; ++band) {
                SCOPED_TRACE(juce::String(bandCount) + " bands, band " + juce::String(band));
                const auto index = static_cast<std::size_t>(band);
                everySolo.bandSolos[index] = true;
                auto soloed = base;
                soloed.bandSolos[index] = true;
                auto trimmed = base;
                for (std::size_t other = 0; other < MAX_BANDS; ++other) {
                    if (other != index) {
                        trimmed.bandMidGains[other] = 0.0F;
                        trimmed.bandSideGains[other] = 0.0F;
                    }
                }
                const auto solo = renderStrip(soloed, input);
                const auto expected = renderStrip(trimmed, input);
                float difference {0.0F};
                float change {0.0F};
                for (int channel = 0; channel < channels; ++channel) {
                    for (int sample = 0; sample < samples; ++sample) {
                        difference = std::max(
                            difference, std::abs(solo.getSample(channel, sample) - expected.getSample(channel, sample))
                        );
                        change = std::max(
                            change, std::abs(solo.getSample(channel, sample) - whole.getSample(channel, sample))
                        );
                    }
                }
                EXPECT_LT(difference, 1.0e-6F);
                EXPECT_GT(change, 1.0e-3F);
            }
            EXPECT_TRUE(bitIdentical(renderStrip(everySolo, input), whole));
        }
    }
}

/// With solos, Delta subtracts only the soloed bands of the delayed input.
/// Neutral trims stay silent, and the deltas of each band soloed alone sum to the delta of every band,
/// also while the swap and a polarity change the input before the bands, in stereo and mono to mono.
TEST(LinearPhase, DeltaSubtractsOnlyTheSoloedBands)
{
    const int samples = LATENCY + 8 * BLOCK_SIZE;
    for (const int bandCount : {2, 3}) {
        const StripTargets neutral {.crossovers = TEST_CROSSOVERS, .bandCount = bandCount, .delta = true};
        const StripTargets active {
            .midGain = 1.2F,
            .width = 0.7F,
            .crossovers = TEST_CROSSOVERS,
            .bandMidGains = {0.5F, 1.5F, 0.8F, 1.0F},
            .bandSideGains = {1.2F, 0.6F, 1.4F, 1.0F},
            .bandCount = bandCount,
            .swap = true,
            .invertLeft = true,
            .delta = true,
        };
        for (const int channels : {1, 2}) {
            SCOPED_TRACE(juce::String(bandCount) + " bands, " + juce::String(channels) + " channels");
            const auto input = analyticalBuffer(channels, samples);
            const auto whole = renderStrip(active, input);
            juce::AudioBuffer<float> sum(channels, samples);
            sum.clear();
            for (int band = 0; band < bandCount; ++band) {
                auto silent = neutral;
                silent.bandSolos[static_cast<std::size_t>(band)] = true;
                EXPECT_LT(renderStrip(silent, input).getMagnitude(0, samples), 1.0e-5F);
                auto soloed = active;
                soloed.bandSolos[static_cast<std::size_t>(band)] = true;
                const auto delta = renderStrip(soloed, input);
                for (int channel = 0; channel < channels; ++channel) {
                    sum.addFrom(channel, 0, delta, channel, 0, samples);
                }
            }
            EXPECT_GT(whole.getMagnitude(LATENCY, samples - LATENCY), 0.1F);
            for (int channel = 0; channel < channels; ++channel) {
                for (int sample = 0; sample < samples; ++sample) {
                    ASSERT_NEAR(sum.getSample(channel, sample), whole.getSample(channel, sample), 1.0e-5F)
                        << "channel " << channel << ", sample " << sample;
                }
            }
        }
    }
}

/// Mono folds the final output of the linear-phase path equally into both channels, also while bypassed,
/// and the Delta switch plays what the Delta choice of Listen plays, bit for bit.
TEST(LinearPhase, MonoFoldsAndDeltaSwitchMatchesTheListenChoice)
{
    const int samples = LATENCY + 4 * BLOCK_SIZE;
    const auto input = analyticalBuffer(2, samples);
    const StripTargets processing {.midGain = 1.5F, .sideGain = 0.5F, .pan = 0.3F, .outputGain = 0.8F};
    auto bypassed = processing;
    bypassed.bypassed = true;
    for (const auto& variant : {processing, bypassed}) {
        auto mono = variant;
        mono.mono = true;
        const auto plain = renderStrip(variant, input);
        const auto folded = renderStrip(mono, input);
        for (int sample = 0; sample < samples; ++sample) {
            const float mid = (plain.getSample(0, sample) + plain.getSample(1, sample)) * 0.5F;
            ASSERT_EQ(folded.getSample(0, sample), mid) << sample;
            ASSERT_EQ(folded.getSample(1, sample), mid) << sample;
        }
    }
    auto choice = processing;
    choice.listen = Listen::delta;
    auto delta = processing;
    delta.delta = true;
    EXPECT_TRUE(bitIdentical(renderStrip(delta, input), renderStrip(choice, input)));
}

/// Offline renders with parameter changes give the same samples for any split of the host blocks,
/// and real-time and offline renders agree while the crossovers stay put.
TEST(LinearPhase, BlockSplitsAndOfflineRenderingGiveTheSameOutput)
{
    constexpr int changeSample {8192};
    constexpr int samples {changeSample + LATENCY + 8 * BLOCK_SIZE};
    const auto render = [](const std::vector<int>& blockSizes, const bool offline, const bool moveCrossover) {
        MSControlProcessor processor;
        processor.setNonRealtime(offline);
        setPlain(processor, PHASE_ID, 0.0F);
        setPlain(processor, BAND_COUNT_ID, 2.0F);
        setPlain(processor, bandMidParameterId(0), 3.0F);
        processor.prepareToPlay(TEST_SAMPLE_RATE, BLOCK_SIZE);
        auto buffer = analyticalBuffer(2, samples);
        juce::MidiBuffer midi;
        int done = 0;
        std::size_t next = 0;
        while (done < samples) {
            if (done == changeSample) {
                setPlain(processor, WIDTH_ID, 0.4F);
                setPlain(processor, RECOVER_ID, 80.0F);
                setPlain(processor, bandSideParameterId(2), -6.0F);
                if (moveCrossover) {
                    setPlain(processor, crossoverParameterId(0), 700.0F);
                }
            }
            int length = std::min(blockSizes[next++ % blockSizes.size()], samples - done);
            if (done < changeSample) {
                length = std::min(length, changeSample - done);
            }
            juce::AudioBuffer<float> block(buffer.getArrayOfWritePointers(), 2, done, length);
            processor.processBlock(block, midi);
            done += length;
        }
        processor.releaseResources();
        return buffer;
    };
    const auto regular = render({BLOCK_SIZE}, true, true);
    EXPECT_TRUE(bitIdentical(regular, render({37, 256, 1000, 3, 129}, true, true)));
    EXPECT_TRUE(bitIdentical(render({BLOCK_SIZE}, false, false), render({64, 777}, true, false)));
}

/// Changing Phase fades the output out, switches the path while it is silent, and fades the new path's input in,
/// so the output never steps, and linear-phase mode then plays the delayed input exactly.
TEST(LinearPhase, ModeSwitchesFadeThroughSilence)
{
    constexpr int blockSize {256};
    constexpr int fadeSamples {static_cast<int>(plugin_shared::PHASE_SWITCH_FADE_SECONDS * TEST_SAMPLE_RATE)};
    constexpr int toLinearBlock {16};
    constexpr int toLinear {toLinearBlock * blockSize};
    constexpr int toMinimumBlock {toLinearBlock + (LATENCY + 4 * fadeSamples) / blockSize + 8};
    constexpr int toMinimum {toMinimumBlock * blockSize};
    constexpr int samples {toMinimum + 16 * blockSize};
    const auto signal = midSideSine(samples, 440.0, 0.4, 0.2);
    MSControlProcessor processor;
    setPlain(processor, BAND_COUNT_ID, 1.0F);
    processor.prepareToPlay(TEST_SAMPLE_RATE, blockSize);
    auto output = signal;
    juce::MidiBuffer midi;
    for (int block = 0; block * blockSize < samples; ++block) {
        if (block == toLinearBlock) {
            setPlain(processor, PHASE_ID, 0.0F);
            EXPECT_EQ(processor.getLatencySamples(), LATENCY);
        } else if (block == toMinimumBlock) {
            setPlain(processor, PHASE_ID, 1.0F);
            EXPECT_EQ(processor.getLatencySamples(), 0);
        }
        juce::AudioBuffer<float> view(output.getArrayOfWritePointers(), 2, block * blockSize, blockSize);
        processor.processBlock(view, midi);
    }
    const float signalStep = largestStep(signal);
    for (const int switchSample : {toLinear, toMinimum}) {
        SCOPED_TRACE(switchSample);
        const juce::AudioBuffer<float> around(output.getArrayOfWritePointers(), 2, switchSample, 2 * fadeSamples);
        EXPECT_LT(largestStep(around), signalStep + 0.01F);
        EXPECT_LT(output.getMagnitude(switchSample + fadeSamples - 2, 4), 0.01F);
    }
    const int linearStart = toLinear + 2 * fadeSamples + LATENCY;
    for (int channel = 0; channel < 2; ++channel) {
        for (int sample = linearStart; sample < toMinimum; ++sample) {
            ASSERT_TRUE(
                juce::exactlyEqual(output.getSample(channel, sample), signal.getSample(channel, sample - LATENCY))
            ) << sample;
        }
    }
    processor.releaseResources();
}

/// Mono to mono splits through the linear-phase bands and applies the band Mid trims.
TEST(LinearPhase, MonoToMonoAppliesBandMidTrims)
{
    const auto render = [](const double frequency) {
        MSControlProcessor processor;
        EXPECT_TRUE(processor.setBusesLayout(busLayout(juce::AudioChannelSet::mono(), juce::AudioChannelSet::mono())));
        setPlain(processor, PHASE_ID, 0.0F);
        setPlain(processor, BAND_COUNT_ID, 0.0F);
        setPlain(processor, crossoverParameterId(0), 500.0F);
        setPlain(processor, bandMidParameterId(0), plugin_shared::GAIN_OFF_DB);
        processor.prepareToPlay(TEST_SAMPLE_RATE, BLOCK_SIZE);
        const int samples = LATENCY + 16 * BLOCK_SIZE;
        juce::AudioBuffer<float> buffer(1, samples);
        for (int sample = 0; sample < samples; ++sample) {
            buffer.setSample(
                0,
                sample,
                static_cast<float>(0.5 * std::sin(2.0 * std::numbers::pi * frequency * sample / TEST_SAMPLE_RATE))
            );
        }
        renderBlocks(processor, buffer, BLOCK_SIZE);
        processor.releaseResources();
        return buffer.getRMSLevel(0, 2 * LATENCY, samples - 2 * LATENCY);
    };
    EXPECT_LT(render(50.0), 0.001F);
    EXPECT_NEAR(render(8000.0), 0.5F / std::numbers::sqrt2_v<float>, 0.001F);
}

/// A strip processed before preparation, or after release, clears the buffer instead of reading unallocated partitions,
/// as ImageControl's imager does, so a host that processes out of order hears silence.
TEST(LinearPhase, UnpreparedAndReleasedProcessClearsBufferSafely)
{
    const auto silence = [](const int channels) {
        juce::AudioBuffer<float> cleared(channels, BLOCK_SIZE);
        cleared.clear();
        return cleared;
    };
    for (const int channels : {1, 2}) {
        SCOPED_TRACE(channels);
        LinearPhaseStrip strip;
        auto buffer = analyticalBuffer(channels, BLOCK_SIZE);
        strip.process(buffer, channels);
        EXPECT_TRUE(bitIdentical(buffer, silence(channels)));

        strip.prepare(TEST_SAMPLE_RATE, channels);
        strip.release();
        buffer = analyticalBuffer(channels, BLOCK_SIZE);
        strip.process(buffer, channels);
        EXPECT_TRUE(bitIdentical(buffer, silence(channels)));
    }
}
}  // namespace esgrove::ms_control::test
