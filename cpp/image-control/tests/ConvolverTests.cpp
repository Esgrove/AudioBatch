/// Tests that the shared PartitionedConvolver computes the same causal convolution as a direct time-domain sum,
/// for several kernels sharing one input history.

#include "plugin-shared/dsp/CrossoverDesign.h"
#include "plugin-shared/dsp/LinearPhaseBank.h"
#include "plugin-shared/dsp/PartitionedConvolver.h"
#include "tests/TestSignals.h"

#include <gtest/gtest.h>

#include <juce_audio_basics/juce_audio_basics.h>

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <span>
#include <vector>

namespace esgrove::image_control::test
{
namespace
{
/// Partition size of the processing convolution, which sets the transform size and the accumulated partitions.
constexpr int CONVOLVER_TEST_PARTITION {256};

/// Returns the causal convolution of a signal with a kernel at one output sample.
double directConvolution(const std::vector<float>& signal, const std::vector<float>& kernel, const std::size_t sample)
{
    double sum = 0.0;
    for (std::size_t tap = 0; tap < kernel.size() && tap <= sample; ++tap) {
        sum += static_cast<double>(kernel[tap]) * static_cast<double>(signal[sample - tap]);
    }
    return sum;
}
}  // namespace

TEST(Convolver, MatchesDirectConvolutionForEveryKernel)
{
    constexpr int partitionSize = 64;
    const std::vector<std::vector<float>> kernels {
        makeNoise(0.1F, 1000, 1),
        makeNoise(0.1F, 1000, 2),
        makeNoise(0.1F, 1000, 3),
    };
    const plugin_shared::KernelSpectra spectra(kernels, partitionSize);
    ASSERT_EQ(spectra.getKernelCount(), 3U);
    ASSERT_EQ(spectra.getPartitionCount(), 16U);

    plugin_shared::PartitionedConvolver convolver;
    convolver.prepare(partitionSize, spectra.getPartitionCount());
    const auto input = makeNoise(1.0F, 4096, 4);
    std::vector<std::vector<float>> outputs(kernels.size(), std::vector<float>(input.size()));
    std::vector<float> partition(partitionSize);
    for (std::size_t start = 0; start < input.size(); start += partitionSize) {
        convolver.pushInput(std::span<const float>(input).subspan(start, partitionSize));
        for (std::size_t kernel = 0; kernel < kernels.size(); ++kernel) {
            convolver.convolve(spectra, kernel, partition);
            std::ranges::copy(partition, outputs[kernel].begin() + static_cast<std::ptrdiff_t>(start));
        }
    }

    for (std::size_t kernel = 0; kernel < kernels.size(); ++kernel) {
        for (std::size_t sample = 0; sample < input.size(); sample += 7) {
            ASSERT_NEAR(outputs[kernel][sample], directConvolution(input, kernels[kernel], sample), 1.0e-4)
                << "kernel " << kernel << " sample " << sample;
        }
    }
}

TEST(Convolver, PartitionBoundaryLengthsMatchEverySampleThroughTheTail)
{
    constexpr int partitionSize {32};
    const auto source = makeNoise(0.5F, partitionSize * 5 + 7, 91);
    for (const std::size_t length : {1U, 32U, 33U}) {
        SCOPED_TRACE(length);
        const std::vector<std::vector<float>> kernels {makeNoise(0.25F, length, 92)};
        const plugin_shared::KernelSpectra spectra(kernels, partitionSize);
        plugin_shared::PartitionedConvolver convolver;
        convolver.prepare(partitionSize, spectra.getPartitionCount());
        const std::size_t outputLength = source.size() + length - 1;
        const std::size_t paddedLength = (outputLength + partitionSize - 1) / partitionSize * partitionSize;
        std::vector<float> input(paddedLength, 0.0F);
        std::ranges::copy(source, input.begin());
        std::vector<float> output(partitionSize);
        for (std::size_t start = 0; start < paddedLength; start += partitionSize) {
            convolver.pushInput(std::span<const float>(input).subspan(start, partitionSize));
            convolver.convolve(spectra, 0, output);
            for (std::size_t sample = 0; sample < output.size(); ++sample) {
                EXPECT_NEAR(output[sample], directConvolution(input, kernels.front(), start + sample), 1.0e-6)
                    << start + sample;
            }
        }
    }
}

TEST(Convolver, ResetClearsHistory)
{
    constexpr int partitionSize = 32;
    const std::vector<std::vector<float>> kernels {makeNoise(0.5F, 100, 5)};
    const plugin_shared::KernelSpectra spectra(kernels, partitionSize);
    plugin_shared::PartitionedConvolver convolver;
    convolver.prepare(partitionSize, spectra.getPartitionCount());
    const auto noise = makeNoise(1.0F, partitionSize, 6);
    convolver.pushInput(noise);
    convolver.reset();

    const std::vector<float> silence(partitionSize, 0.0F);
    std::vector<float> output(partitionSize, 1.0F);
    convolver.pushInput(silence);
    convolver.convolve(spectra, 0, output);
    for (const float value : output) {
        EXPECT_NEAR(value, 0.0F, 1.0e-7F);
    }
}

/// The float partitioned convolution of a full-length crossover kernel stays close to a double-precision one.
/// The band differences cancel large signals, so this rounding error sets their noise floor.
/// The high band is the delayed input minus the lowpass, whose error is the convolution's rounding error.
TEST(Convolver, CrossoverKernelRoundingStaysBelowTheNoiseFloorBound)
{
    const int halfLength = plugin_shared::kernelHalfLength(TEST_SAMPLE_RATE);
    const auto kernel = plugin_shared::designLowpassKernel(100.0, TEST_SAMPLE_RATE, halfLength);
    const std::vector<std::vector<float>> kernels {kernel};
    const plugin_shared::KernelSpectra spectra(kernels, CONVOLVER_TEST_PARTITION);
    plugin_shared::PartitionedConvolver convolver;
    convolver.prepare(CONVOLVER_TEST_PARTITION, spectra.getPartitionCount());
    const auto input = makeNoise(1.0F, kernel.size() * 3, 5);
    std::vector<float> output(input.size());
    std::vector<float> partition(CONVOLVER_TEST_PARTITION);
    for (std::size_t start = 0; start + CONVOLVER_TEST_PARTITION <= input.size(); start += CONVOLVER_TEST_PARTITION) {
        convolver.pushInput(std::span<const float>(input).subspan(start, CONVOLVER_TEST_PARTITION));
        convolver.convolve(spectra, 0, partition);
        std::ranges::copy(partition, output.begin() + static_cast<std::ptrdiff_t>(start));
    }

    const auto delay = static_cast<std::size_t>(halfLength);
    double errorPower = 0.0;
    double signalPower = 0.0;
    for (std::size_t sample = kernel.size(); sample + CONVOLVER_TEST_PARTITION < input.size(); sample += 31) {
        const double reference = directConvolution(input, kernel, sample);
        const double highBand = static_cast<double>(input[sample - delay]) - static_cast<double>(output[sample]);
        const double referenceHighBand = static_cast<double>(input[sample - delay]) - reference;
        errorPower += (highBand - referenceHighBand) * (highBand - referenceHighBand);
        signalPower += static_cast<double>(input[sample]) * static_cast<double>(input[sample]);
    }
    const double floorDecibels = 10.0 * std::log10(errorPower / signalPower);
    RecordProperty("noise_floor_db", juce::String(floorDecibels, 1).toStdString());
    EXPECT_LT(floorDecibels, -135.0);
}

/// A left-only signal has identical Mid and Side histories.
/// A late Mid request must therefore reproduce the Side convolutions exactly,
/// without writing any Mid scratch on a Side-only request.
TEST(Convolver, QuadratureMidIsIndependentAndCanBeRequestedLate)
{
    constexpr int size = plugin_shared::PARTITION_SIZE;
    constexpr plugin_shared::BankCrossovers crossovers {120.0F, 500.0F, 5000.0F};
    plugin_shared::LinearPhaseBank bank;
    bank.prepare(TEST_SAMPLE_RATE, 2, crossovers);
    plugin_shared::BandSignals signals;
    for (auto* group : {&signals.quadratureLowpassed, &signals.quadratureMidLowpassed}) {
        for (auto& lowpass : *group) {
            lowpass.assign(size, -9.0F);
        }
    }
    signals.quadratureFull.resize(size);
    signals.quadratureMidFull.assign(size, -9.0F);
    juce::AudioBuffer<float> delayed(2, size);
    const auto input = makeBuffer({makeNoise(0.5F, size, 47), std::vector<float>(size)});
    for (int block = 0; block < 40; ++block) {
        bank.pushPartition(input, delayed);
        bank.computeSignals({.lowpasses = false, .quadrature = true}, signals);
    }
    const std::vector<float> untouched(size, -9.0F);
    EXPECT_EQ(signals.quadratureMidFull, untouched);
    for (const auto& lowpass : signals.quadratureMidLowpassed) {
        EXPECT_EQ(lowpass, untouched);
    }
    bank.computeSignals({.lowpasses = false, .quadratureMid = true}, signals);
    EXPECT_EQ(signals.quadratureMidFull, signals.quadratureFull);
    EXPECT_EQ(signals.quadratureMidLowpassed, signals.quadratureLowpassed);
    bank.release();
}
}  // namespace esgrove::image_control::test
