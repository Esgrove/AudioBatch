/// Tests MidSideStrip against analytical L/R signals with known Mid and Side:
/// the Mid/Side matrix, Width, both pan laws, every Listen mode, the Delta and Mono switches,
/// the swap and polarity switches, the mono layouts, the exact neutral output,
/// block splits, a settled bypass that keeps the crossovers running, glides, and RapidCheck properties of linearity,
/// neutrality, the L/R mirror, and the swap.

#include "dsp/MidSideStrip.h"
#include "dsp/StripControls.h"
#include "Parameters.h"
#include "tests/TestSignals.h"

#include <gtest/gtest.h>

#include <juce_audio_basics/juce_audio_basics.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <limits>
#include <numbers>
#include <rapidcheck.h>
#include <span>
#include <utility>
#include <vector>

namespace esgrove::ms_control::test
{
namespace
{
/// Samples in one processed test block.
constexpr int BLOCK_SAMPLES {2048};
/// Largest difference allowed where the strip and a formula round in a different order.
constexpr float FORMULA_TOLERANCE {1.0e-6F};
/// Samples one glide takes at the test sample rate.
constexpr int GLIDE_SAMPLES {static_cast<int>(SMOOTHING_SECONDS * TEST_SAMPLE_RATE)};

/// The expected output of one sample, computed from the formulas of the signal flow.
struct StereoSample final {
    /// Left channel.
    float left {0.0F};
    /// Right channel.
    float right {0.0F};
};

/// Returns a prepared strip that has jumped to its targets, so it processes without a glide.
MidSideStrip settledStrip(const StripTargets& targets)
{
    MidSideStrip strip;
    strip.setTargets(targets);
    strip.prepare(TEST_SAMPLE_RATE);
    return strip;
}

/// Processes the analytical signal through a settled strip and returns the result.
juce::AudioBuffer<float> processSettled(
    const StripTargets& targets,
    const int channels = 2,
    const int inputChannels = 2
)
{
    auto strip = settledStrip(targets);
    auto buffer = analyticalBuffer(channels, BLOCK_SAMPLES);
    strip.process(buffer, inputChannels);
    return buffer;
}

/// Applies the Mid and Side gains and Width to one input sample with the documented matrix.
StereoSample expectedMatrix(const StripTargets& targets, const float left, const float right)
{
    const double mid
        = 0.5 * (static_cast<double>(left) + static_cast<double>(right)) * static_cast<double>(targets.midGain);
    const double side = 0.5 * (static_cast<double>(left) - static_cast<double>(right))
        * static_cast<double>(targets.sideGain) * static_cast<double>(targets.width);
    return {.left = static_cast<float>(mid + side), .right = static_cast<float>(mid - side)};
}

/// Expects every sample of two buffers within a tolerance.
void expectNear(const juce::AudioBuffer<float>& actual, const juce::AudioBuffer<float>& expected, const float tolerance)
{
    ASSERT_EQ(actual.getNumChannels(), expected.getNumChannels());
    ASSERT_EQ(actual.getNumSamples(), expected.getNumSamples());
    for (int channel = 0; channel < actual.getNumChannels(); ++channel) {
        for (int sample = 0; sample < actual.getNumSamples(); ++sample) {
            ASSERT_NEAR(actual.getSample(channel, sample), expected.getSample(channel, sample), tolerance)
                << "channel " << channel << ", sample " << sample;
        }
    }
}

/// Builds the expected output of a settled strip by applying a per-sample formula to the analytical signal.
template<typename Formula>
juce::AudioBuffer<float> expectedOutput(const Formula& formula)
{
    juce::AudioBuffer<float> expected(2, BLOCK_SAMPLES);
    for (int sample = 0; sample < BLOCK_SAMPLES; ++sample) {
        const auto [left, right] = formula(analyticalLeft(sample), analyticalRight(sample));
        expected.setSample(0, sample, left);
        expected.setSample(1, sample, right);
    }
    return expected;
}

/// Generates a random settled control set within the legal ranges, with the given Listen choice.
StripTargets generateTargets(const Listen listen)
{
    constexpr int steps {400};
    const auto unit = [] { return static_cast<float>(*rc::gen::inRange(0, steps + 1)) / steps; };
    return {
        .midGain = 4.0F * unit(),
        .sideGain = 4.0F * unit(),
        .width = 2.0F * unit(),
        .pan = 2.0F * unit() - 1.0F,
        .outputGain = 4.0F * unit(),
        .panLaw = *rc::gen::element(PanLaw::transfer, PanLaw::balance),
        .listen = listen,
        .swap = *rc::gen::arbitrary<bool>(),
        .invertLeft = *rc::gen::arbitrary<bool>(),
        .invertRight = *rc::gen::arbitrary<bool>(),
        .bypassed = false,
    };
}

/// Generates a random stereo block of audio between -1 and 1.
juce::AudioBuffer<float> generateBuffer(const int samples)
{
    constexpr int resolution {65'536};
    juce::AudioBuffer<float> buffer(2, samples);
    for (int channel = 0; channel < 2; ++channel) {
        for (int sample = 0; sample < samples; ++sample) {
            buffer.setSample(
                channel, sample, static_cast<float>(*rc::gen::inRange(-resolution, resolution + 1)) / resolution
            );
        }
    }
    return buffer;
}

/// Returns a copy of a stereo buffer with its channels traded.
juce::AudioBuffer<float> mirrored(const juce::AudioBuffer<float>& buffer)
{
    juce::AudioBuffer<float> result(2, buffer.getNumSamples());
    result.copyFrom(0, 0, buffer, 1, 0, buffer.getNumSamples());
    result.copyFrom(1, 0, buffer, 0, 0, buffer.getNumSamples());
    return result;
}
}  // namespace

/// The Mid and Side gains and Width follow the documented matrix.
TEST(Strip, MidSideMatrixFollowsItsFormula)
{
    const StripTargets targets {.midGain = 2.0F, .sideGain = 0.5F, .width = 1.5F};
    expectNear(
        processSettled(targets),
        expectedOutput([&targets](const float left, const float right) {
            const auto result = expectedMatrix(targets, left, right);
            return std::pair {result.left, result.right};
        }),
        FORMULA_TOLERANCE
    );
}

/// Width 0 leaves only Mid on both channels, and Width 2 doubles Side.
TEST(Strip, WidthScalesSide)
{
    for (const float width : {0.0F, 1.0F, 2.0F}) {
        SCOPED_TRACE(width);
        const StripTargets targets {.midGain = 1.25F, .width = width};
        expectNear(
            processSettled(targets),
            expectedOutput([&targets](const float left, const float right) {
                const auto result = expectedMatrix(targets, left, right);
                return std::pair {result.left, result.right};
            }),
            FORMULA_TOLERANCE
        );
    }
}

/// The transferring law moves the attenuated share into the receiving channel, and Balance only attenuates.
/// A leftward pan mirrors a rightward one.
TEST(Strip, PanLawsFollowTheirFormulas)
{
    for (const auto law : {PanLaw::transfer, PanLaw::balance}) {
        const float transfer = law == PanLaw::transfer ? 1.0F : 0.0F;
        SCOPED_TRACE(static_cast<int>(law));
        expectNear(
            processSettled({.pan = 0.4F, .panLaw = law}),
            expectedOutput([transfer](const float left, const float right) {
                return std::pair {0.6F * left, right + transfer * 0.4F * left};
            }),
            FORMULA_TOLERANCE
        );
        expectNear(
            processSettled({.pan = -0.4F, .panLaw = law}),
            expectedOutput([transfer](const float left, const float right) {
                return std::pair {left + transfer * 0.4F * right, 0.6F * right};
            }),
            FORMULA_TOLERANCE
        );
    }
}

/// Listen Mid and Side put the processed Mid or Side on both channels,
/// and Delta is the processed signal minus the input.
TEST(Strip, ListenSelectsMidSideOrDelta)
{
    const StripTargets processing {.midGain = 1.5F, .sideGain = 0.5F, .outputGain = 0.8F};
    const auto processed = [&processing](const float left, const float right) {
        const auto result = expectedMatrix(processing, left, right);
        return StereoSample {.left = result.left * 0.8F, .right = result.right * 0.8F};
    };
    auto targets = processing;
    targets.listen = Listen::mid;
    expectNear(
        processSettled(targets),
        expectedOutput([&processed](const float left, const float right) {
            const auto result = processed(left, right);
            const float mid = 0.5F * (result.left + result.right);
            return std::pair {mid, mid};
        }),
        FORMULA_TOLERANCE
    );
    targets.listen = Listen::side;
    expectNear(
        processSettled(targets),
        expectedOutput([&processed](const float left, const float right) {
            const auto result = processed(left, right);
            const float side = 0.5F * (result.left - result.right);
            return std::pair {side, side};
        }),
        FORMULA_TOLERANCE
    );
    targets.listen = Listen::delta;
    expectNear(
        processSettled(targets),
        expectedOutput([&processed](const float left, const float right) {
            const auto result = processed(left, right);
            return std::pair {result.left - left, result.right - right};
        }),
        FORMULA_TOLERANCE
    );
}

/// The Delta switch plays what the Delta choice of Listen plays, bit for bit, also with both set,
/// and it combines with Listen: Mid or Side of the processed signal minus the input.
TEST(Strip, DeltaSwitchCombinesWithListen)
{
    const StripTargets processing {.midGain = 1.5F, .sideGain = 0.5F, .outputGain = 0.8F};
    auto choice = processing;
    choice.listen = Listen::delta;
    auto targets = processing;
    targets.delta = true;
    EXPECT_TRUE(bitIdentical(processSettled(targets), processSettled(choice)));
    EXPECT_TRUE(bitIdentical(processSettled(targets, 1, 1), processSettled(choice, 1, 1)));
    choice.delta = true;
    EXPECT_TRUE(bitIdentical(processSettled(targets), processSettled(choice)));

    const auto changed = [&processing](const float left, const float right) {
        const auto result = expectedMatrix(processing, left, right);
        return StereoSample {.left = result.left * 0.8F - left, .right = result.right * 0.8F - right};
    };
    targets.listen = Listen::mid;
    expectNear(
        processSettled(targets),
        expectedOutput([&changed](const float left, const float right) {
            const auto difference = changed(left, right);
            const float mid = 0.5F * (difference.left + difference.right);
            return std::pair {mid, mid};
        }),
        FORMULA_TOLERANCE
    );
    targets.listen = Listen::side;
    expectNear(
        processSettled(targets),
        expectedOutput([&changed](const float left, const float right) {
            const auto difference = changed(left, right);
            const float side = 0.5F * (difference.left - difference.right);
            return std::pair {side, side};
        }),
        FORMULA_TOLERANCE
    );
}

/// Mono folds the final output equally into both channels, whatever Listen, Delta, and Bypass make it,
/// so it also folds the bypassed input. Mono of the stereo signal is its Mid, and a mono output has nothing to fold.
TEST(Strip, MonoFoldsTheFinalOutput)
{
    const StripTargets processing {.midGain = 1.5F, .sideGain = 0.5F, .pan = 0.3F, .outputGain = 0.8F};
    const auto folded = [](juce::AudioBuffer<float> buffer) {
        for (int sample = 0; sample < buffer.getNumSamples(); ++sample) {
            const float mid = (buffer.getSample(0, sample) + buffer.getSample(1, sample)) * 0.5F;
            buffer.setSample(0, sample, mid);
            buffer.setSample(1, sample, mid);
        }
        return buffer;
    };
    auto side = processing;
    side.listen = Listen::side;
    auto delta = processing;
    delta.delta = true;
    auto bypassed = processing;
    bypassed.bypassed = true;
    const std::array<StripTargets, 5> variants {StripTargets {}, processing, side, delta, bypassed};
    for (std::size_t index = 0; index < variants.size(); ++index) {
        SCOPED_TRACE(index);
        auto mono = variants[index];
        mono.mono = true;
        expectNear(processSettled(mono), folded(processSettled(variants[index])), 0.0F);
        EXPECT_TRUE(bitIdentical(processSettled(mono, 1, 1), processSettled(variants[index], 1, 1)));
    }
    auto mid = processing;
    mid.listen = Listen::mid;
    auto mono = processing;
    mono.mono = true;
    expectNear(processSettled(mono), processSettled(mid), 0.0F);
}

/// Swap and polarity inversion match direct channel operations exactly, and the swap comes first.
TEST(Strip, SwapAndPolarityMatchDirectChannelOperations)
{
    EXPECT_TRUE(bitIdentical(processSettled({.swap = true}), expectedOutput([](const float left, const float right) {
                                 return std::pair {right, left};
                             })));
    EXPECT_TRUE(
        bitIdentical(processSettled({.invertLeft = true}), expectedOutput([](const float left, const float right) {
                         return std::pair {-left, right};
                     }))
    );
    EXPECT_TRUE(
        bitIdentical(processSettled({.invertRight = true}), expectedOutput([](const float left, const float right) {
                         return std::pair {left, -right};
                     }))
    );
    EXPECT_TRUE(bitIdentical(
        processSettled({.swap = true, .invertLeft = true}),
        expectedOutput([](const float left, const float right) { return std::pair {-right, left}; })
    ));
}

/// Mono to stereo is stereo processing of identical channels, bit for bit.
TEST(Strip, MonoToStereoEqualsStereoProcessingOfIdenticalChannels)
{
    const StripTargets targets {.midGain = 1.5F, .sideGain = 0.0F, .pan = 0.3F, .invertRight = true};
    auto monoToStereo = analyticalBuffer(2, BLOCK_SAMPLES);
    monoToStereo.clear(1, 0, BLOCK_SAMPLES);
    auto strip = settledStrip(targets);
    strip.process(monoToStereo, 1);

    auto dualMono = analyticalBuffer(2, BLOCK_SAMPLES);
    dualMono.copyFrom(1, 0, dualMono, 0, 0, BLOCK_SAMPLES);
    auto stereoStrip = settledStrip(targets);
    stereoStrip.process(dualMono, 2);
    EXPECT_TRUE(bitIdentical(monoToStereo, dualMono));
}

/// Mono to mono applies the left polarity, the Mid gain, and the output gain, and has no Side to listen to.
TEST(Strip, MonoToMonoAppliesMidPolarityAndOutput)
{
    const StripTargets targets {
        .midGain = 2.0F,
        .sideGain = 0.0F,
        .width = 0.0F,
        .pan = 1.0F,
        .outputGain = 0.5F,
        .swap = true,
        .invertLeft = true,
        .invertRight = true,
    };
    const auto output = processSettled(targets, 1, 1);
    for (int sample = 0; sample < BLOCK_SAMPLES; ++sample) {
        ASSERT_FLOAT_EQ(output.getSample(0, sample), -analyticalLeft(sample));
    }
    auto side = targets;
    side.listen = Listen::side;
    const auto sideOutput = processSettled(side, 1, 1);
    EXPECT_FLOAT_EQ(sideOutput.getMagnitude(0, 0, BLOCK_SAMPLES), 0.0F);
}

/// Neutral controls, and a settled bypass, pass every layout through bit for bit.
TEST(Strip, NeutralAndBypassedOutputIsTheInputBitForBit)
{
    for (const bool bypassed : {false, true}) {
        SCOPED_TRACE(bypassed);
        StripTargets targets {.bypassed = bypassed};
        if (bypassed) {
            targets = {.midGain = 2.0F, .pan = 0.5F, .listen = Listen::side, .swap = true, .bypassed = true};
        }
        EXPECT_TRUE(bitIdentical(processSettled(targets), analyticalBuffer(2, BLOCK_SAMPLES)));
        EXPECT_TRUE(bitIdentical(processSettled(targets, 1, 1), analyticalBuffer(1, BLOCK_SAMPLES)));
        auto expected = analyticalBuffer(2, BLOCK_SAMPLES);
        expected.copyFrom(1, 0, expected, 0, 0, BLOCK_SAMPLES);
        EXPECT_TRUE(bitIdentical(processSettled(targets, 2, 1), expected));
    }
}

/// A neutral strip passes its input bit for bit throughout a bypass glide in either direction.
TEST(Strip, NeutralBypassGlideIsTheInputBitForBit)
{
    for (const bool bypassed : {true, false}) {
        SCOPED_TRACE(bypassed);
        auto strip = settledStrip({.bypassed = !bypassed});
        strip.setTargets({.bypassed = bypassed});
        auto output = analyticalBuffer(2, BLOCK_SAMPLES);
        strip.process(output, 2);
        EXPECT_TRUE(bitIdentical(output, analyticalBuffer(2, BLOCK_SAMPLES)));
    }
}

/// Delta at otherwise neutral settings is exactly silent, since the neutral processed signal is the input.
TEST(Strip, NeutralDeltaIsSilent)
{
    const auto output = processSettled({.listen = Listen::delta});
    EXPECT_EQ(output.getMagnitude(0, BLOCK_SAMPLES), 0.0F);
}

/// Delta plays only what the processing changes.
/// Neutral band trims and a Recover that Width 1 leaves without effect only pass the signal through allpass networks,
/// so Delta, which subtracts the input passed through the same networks, stays silent.
TEST(Strip, DeltaIsSilentWhenOnlyThePhaseNetworksAct)
{
    const std::array<StripTargets, 4> cases {
        StripTargets {.bandCount = 2, .listen = Listen::delta},
        StripTargets {.bandCount = 3, .listen = Listen::delta},
        StripTargets {.recovery = 1.0F, .listen = Listen::delta},
        StripTargets {.recovery = 2.0F, .bandCount = 3, .listen = Listen::delta},
    };
    for (const auto& targets : cases) {
        SCOPED_TRACE(targets.bandCount);
        EXPECT_LT(processSettled(targets).getMagnitude(0, BLOCK_SAMPLES), 1.0e-5F);
        EXPECT_LT(processSettled(targets, 1, 1).getMagnitude(0, BLOCK_SAMPLES), 1.0e-5F);
    }
}

/// Splitting the host blocks differently, with the same control changes at the same samples,
/// gives the same output bit for bit, including during glides.
TEST(Strip, BlockSplitsDoNotChangeTheOutput)
{
    const StripTargets first {.midGain = 0.5F, .pan = -0.2F};
    const StripTargets second {
        .midGain = 1.8F,
        .sideGain = 0.3F,
        .width = 0.6F,
        .recovery = 1.5F,
        .pan = 0.6F,
        .bandSolos = {false, true, false},
        .bandCount = 2,
        .panLaw = PanLaw::balance,
        .listen = Listen::mid,
        .invertLeft = true,
        .delta = true,
        .mono = true,
    };
    const auto render = [&](const std::vector<int>& blocks) {
        auto strip = settledStrip(first);
        auto output = analyticalBuffer(2, BLOCK_SAMPLES);
        int start = 0;
        for (const int length : blocks) {
            strip.setTargets(start < 300 ? first : second);
            juce::AudioBuffer<float> block(output.getArrayOfWritePointers(), 2, start, length);
            strip.process(block, 2);
            start += length;
        }
        return output;
    };
    const auto whole = render({300, BLOCK_SAMPLES - 300});
    EXPECT_TRUE(bitIdentical(whole, render({1, 128, 171, 7, 64, 900, BLOCK_SAMPLES - 1271})));
    EXPECT_TRUE(bitIdentical(whole, render({300, 1, 1, 1, BLOCK_SAMPLES - 303})));
}

/// Holding Bypass past its glide keeps the crossovers of two and three bands running,
/// so the output after releasing it does not depend on where the host split the blocks,
/// in stereo and mono to mono, while the settled bypass still passes the input bit for bit.
TEST(Strip, SettledBypassKeepsTheCrossoversRunning)
{
    constexpr int samples {8192};
    constexpr int bypassStart {300};
    constexpr int bypassEnd {4000};
    for (const int bandCount : {2, 3}) {
        for (const int channels : {1, 2}) {
            SCOPED_TRACE(testing::Message() << bandCount << " bands, " << channels << " channels");
            StripTargets active {
                .midGain = 1.2F,
                .width = 1.4F,
                .bandMidGains = {0.5F, 1.5F, 0.8F, 1.0F},
                .bandSideGains = {1.3F, 0.7F, 1.1F, 1.0F},
                .bandCount = bandCount,
            };
            auto bypassed = active;
            bypassed.bypassed = true;
            const auto render = [&](const std::vector<int>& blocks) {
                auto strip = settledStrip(active);
                auto output = analyticalBuffer(channels, samples);
                int start = 0;
                for (const int length : blocks) {
                    strip.setTargets(start >= bypassStart && start < bypassEnd ? bypassed : active);
                    juce::AudioBuffer<float> block(output.getArrayOfWritePointers(), channels, start, length);
                    strip.process(block, channels);
                    start += length;
                }
                return output;
            };
            const auto whole = render({bypassStart, bypassEnd - bypassStart, samples - bypassEnd});
            const auto split = render({bypassStart, 1100, 500, 2100, 1, samples - bypassEnd - 1});
            EXPECT_TRUE(bitIdentical(whole, split));
            const auto input = analyticalBuffer(channels, samples);
            for (int channel = 0; channel < channels; ++channel) {
                for (int sample = bypassStart + GLIDE_SAMPLES; sample < bypassEnd; ++sample) {
                    ASSERT_EQ(split.getSample(channel, sample), input.getSample(channel, sample)) << sample;
                }
            }
        }
    }
}

/// One non-finite input sample makes that block non-finite,
/// and the strip clears its filter state at the end of the block, so the next blocks are finite again.
/// This holds for every band count, for mono and stereo, with recovery and Listen Delta,
/// and for a neutral strip whose filters run in the background before a control changes.
TEST(Strip, NonFiniteInputRecoversWithinOneBlock)
{
    constexpr int blockSize {512};
    constexpr int recoveryBlocks {4};
    for (const int bandCount : {2, 3, 4}) {
        for (const int channels : {1, 2}) {
            for (const bool startNeutral : {false, true}) {
                SCOPED_TRACE(
                    testing::Message() << bandCount << " bands, " << channels << " channels, neutral " << startNeutral
                );
                const StripTargets active {
                    .width = 1.4F,
                    .recovery = 0.6F,
                    .bandMidGains = {0.5F, 1.5F, 0.8F, 1.2F},
                    .bandSideGains = {1.3F, 0.7F, 1.1F, 0.9F},
                    .bandCount = bandCount,
                    .listen = Listen::delta,
                };
                auto strip = settledStrip(startNeutral ? StripTargets {} : active);
                auto poisoned = analyticalBuffer(channels, blockSize);
                poisoned.setSample(0, 100, std::numeric_limits<float>::quiet_NaN());
                strip.process(poisoned, channels);
                strip.setTargets(active);
                for (int block = 0; block < recoveryBlocks; ++block) {
                    auto buffer = analyticalBuffer(channels, blockSize);
                    strip.process(buffer, channels);
                    for (int channel = 0; channel < channels; ++channel) {
                        const auto samples = std::span {buffer.getReadPointer(channel), std::size_t {blockSize}};
                        EXPECT_TRUE(
                            std::ranges::all_of(samples, [](const float value) { return std::isfinite(value); })
                        ) << "block "
                          << block;
                    }
                }
            }
        }
    }
}

/// Every switch, choice, and gain change glides, so a slow sine never jumps between neighbouring samples.
TEST(Strip, ControlChangesGlideWithoutJumps)
{
    constexpr int samples {4 * GLIDE_SAMPLES};
    // Both channels start at zero, so crossovers that start without history add no step of their own.
    juce::AudioBuffer<float> signal(2, samples);
    for (int sample = 0; sample < samples; ++sample) {
        const auto phase = static_cast<double>(sample) * 2.0 * std::numbers::pi * 50.0 / TEST_SAMPLE_RATE;
        signal.setSample(0, sample, static_cast<float>(0.5 * std::sin(phase)));
        signal.setSample(1, sample, static_cast<float>(0.5 * std::sin(1.5 * phase)));
    }
    const float signalStep = largestStep(signal);
    const std::vector<std::pair<StripTargets, StripTargets>> changes {
        {{}, {.swap = true}},
        {{}, {.invertLeft = true}},
        {{.pan = 1.0F}, {.pan = 1.0F, .panLaw = PanLaw::balance}},
        {{}, {.listen = Listen::side}},
        {{}, {.listen = Listen::delta}},
        {{}, {.delta = true}},
        {{.listen = Listen::side}, {.listen = Listen::side, .delta = true}},
        {{}, {.mono = true}},
        {{.bypassed = true}, {.bypassed = true, .mono = true}},
        {{.bandCount = 3}, {.bandSolos = {false, true, false}, .bandCount = 3}},
        {{.bandCount = 2, .delta = true}, {.bandSolos = {true, false, false}, .bandCount = 2, .delta = true}},
        {{}, {.midGain = 0.0F, .sideGain = 2.0F}},
        {{}, {.pan = -1.0F}},
        {{}, {.bypassed = true}},
        {{.midGain = 2.0F, .swap = true}, {.midGain = 2.0F, .swap = true, .bypassed = true}},
    };
    for (std::size_t index = 0; index < changes.size(); ++index) {
        SCOPED_TRACE(index);
        auto strip = settledStrip(changes[index].first);
        auto output = signal;
        juce::AudioBuffer<float> before(output.getArrayOfWritePointers(), 2, 0, GLIDE_SAMPLES);
        strip.process(before, 2);
        strip.setTargets(changes[index].second);
        juce::AudioBuffer<float> after(output.getArrayOfWritePointers(), 2, GLIDE_SAMPLES, samples - GLIDE_SAMPLES);
        strip.process(after, 2);
        EXPECT_LT(largestStep(output), 4.0F * signalStep);
    }
}

/// A glide ends exactly at its target, so the strip returns to the exact neutral output after a round trip.
TEST(Strip, GlidesSettleExactlyAtTheirTargets)
{
    auto strip = settledStrip({});
    auto warmup = analyticalBuffer(2, GLIDE_SAMPLES);
    strip.setTargets({.midGain = 2.0F, .pan = 0.5F, .swap = true});
    strip.process(warmup, 2);
    strip.setTargets({});
    auto glide = analyticalBuffer(2, 2 * GLIDE_SAMPLES);
    strip.process(glide, 2);
    EXPECT_TRUE(strip.isSettledNeutral());
    auto settled = analyticalBuffer(2, BLOCK_SAMPLES);
    strip.process(settled, 2);
    EXPECT_TRUE(bitIdentical(settled, analyticalBuffer(2, BLOCK_SAMPLES)));
}

/// The strip is linear in its input for any settled controls.
TEST(StripProperties, ProcessingIsLinear)
{
    EXPECT_TRUE(rc::check([] {
        const auto targets = generateTargets(*rc::gen::element(Listen::stereo, Listen::mid, Listen::side));
        constexpr int samples {64};
        const auto first = generateBuffer(samples);
        const auto second = generateBuffer(samples);
        const float scale = static_cast<float>(*rc::gen::inRange(-8, 9)) * 0.25F;
        juce::AudioBuffer<float> combined(2, samples);
        for (int channel = 0; channel < 2; ++channel) {
            for (int sample = 0; sample < samples; ++sample) {
                combined.setSample(
                    channel, sample, scale * first.getSample(channel, sample) + second.getSample(channel, sample)
                );
            }
        }
        auto firstOutput = first;
        auto secondOutput = second;
        auto combinedOutput = combined;
        settledStrip(targets).process(firstOutput, 2);
        settledStrip(targets).process(secondOutput, 2);
        settledStrip(targets).process(combinedOutput, 2);
        for (int channel = 0; channel < 2; ++channel) {
            for (int sample = 0; sample < samples; ++sample) {
                const float expected
                    = scale * firstOutput.getSample(channel, sample) + secondOutput.getSample(channel, sample);
                RC_ASSERT(
                    std::abs(combinedOutput.getSample(channel, sample) - expected)
                    <= 1.0e-5F * (1.0F + std::abs(expected)) * 8.0F
                );
            }
        }
    }));
}

/// Neutral controls return any input bit for bit.
TEST(StripProperties, NeutralControlsAreTheIdentity)
{
    EXPECT_TRUE(rc::check([] {
        const auto input = generateBuffer(*rc::gen::inRange(1, 257));
        auto output = input;
        settledStrip({}).process(output, 2);
        RC_ASSERT(bitIdentical(output, input));
    }));
}

/// Mirroring the input channels, the pan direction, and the polarities mirrors the output, for both pan laws.
TEST(StripProperties, PanLawsAreMirrorSymmetric)
{
    EXPECT_TRUE(rc::check([] {
        const auto targets = generateTargets(Listen::stereo);
        auto mirroredTargets = targets;
        mirroredTargets.pan = -targets.pan;
        mirroredTargets.invertLeft = targets.invertRight;
        mirroredTargets.invertRight = targets.invertLeft;
        const auto input = generateBuffer(64);
        auto output = input;
        settledStrip(targets).process(output, 2);
        auto mirroredOutput = mirrored(input);
        settledStrip(mirroredTargets).process(mirroredOutput, 2);
        const auto expected = mirrored(output);
        for (int channel = 0; channel < 2; ++channel) {
            for (int sample = 0; sample < input.getNumSamples(); ++sample) {
                const float value = expected.getSample(channel, sample);
                RC_ASSERT(
                    std::abs(mirroredOutput.getSample(channel, sample) - value) <= 1.0e-6F * (1.0F + std::abs(value))
                );
            }
        }
    }));
}

/// Swapping a swapped input gives the same output as the original input without the swap, bit for bit.
/// Delta subtracts the unswapped input, so it is left out.
TEST(StripProperties, SwappingTwiceIsTheIdentity)
{
    EXPECT_TRUE(rc::check([] {
        auto targets = generateTargets(*rc::gen::element(Listen::stereo, Listen::mid, Listen::side));
        targets.swap = false;
        auto swappedTargets = targets;
        swappedTargets.swap = true;
        const auto input = generateBuffer(64);
        auto output = input;
        settledStrip(targets).process(output, 2);
        auto swapped = mirrored(input);
        settledStrip(swappedTargets).process(swapped, 2);
        RC_ASSERT(bitIdentical(swapped, output));
    }));
}
}  // namespace esgrove::ms_control::test
