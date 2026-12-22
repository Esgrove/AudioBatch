/// Centered, zero-padded Hann STFTs with channel-power averaging and bounded max reduction.
/// Quantization is monotone, so quantize(max(power)) equals max(quantize(power)).
/// Keeping quantized maxima therefore preserves the exact output while bounding storage to 4096 * 512 bytes.

#include "analysis/SpectrogramBuilder.h"

#include "analysis/RealFft.h"
#include "analysis/SpectrogramData.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <complex>
#include <cstddef>
#include <cstdint>
#include <limits>
#include <memory>
#include <numbers>
#include <span>
#include <utility>
namespace audiobatch
{
namespace
{
constexpr int HALF_WINDOW {SpectrogramData::FFT_SIZE / 2};
static_assert(RealFft::SIZE == static_cast<std::size_t>(SpectrogramData::FFT_SIZE));
constexpr int MAXIMUM_CHANNELS {2};
constexpr double DECIBEL_STEPS {255.0};
constexpr double POWER_DECIBEL_FACTOR {10.0};
constexpr double MINIMUM_POWER {1.0e-12};

/// Inclusive FFT bin range whose half-bin frequency cells overlap a mel row.
/// Sharing the nearest bin for sub-bin rows avoids artificial empty low-frequency stripes.
struct SpectrogramRowSupport {
    int firstBin {0};
    int lastBin {0};
};

/// Immutable symmetric Hann coefficients and their double-precision sum, shared by every builder.
struct SpectrogramWindow {
    SpectrogramWindow();

    /// Float coefficients used directly by the source-rate FFT input multiplication.
    std::array<float, SpectrogramData::FFT_SIZE> symmetricHann {};
    /// Stored float coefficients accumulated in ascending sample order in double precision.
    double sum {0.0};
};

/// Calculates the explicit Hann formula without substituting precomputed or native FFT window tables.
/// Casting each coefficient to float before its double accumulation preserves the algorithm's operation order.
SpectrogramWindow::SpectrogramWindow()
{
    for (int frame = 0; frame < SpectrogramData::FFT_SIZE; ++frame) {
        const auto coefficient = static_cast<float>(
            0.5 - 0.5 * std::cos(2.0 * std::numbers::pi * frame / (SpectrogramData::FFT_SIZE - 1))
        );
        symmetricHann[static_cast<std::size_t>(frame)] = coefficient;
        sum += static_cast<double>(coefficient);
    }
}

/// Initializes the immutable calculation data once, safely across concurrent decoding workers.
const SpectrogramWindow& spectrogramWindow()
{
    static const SpectrogramWindow WINDOW;
    return WINDOW;
}

/// Rounds one FFT part to single precision, as the Rust application does, or to infinity beyond the float range.
double roundToFloat(const double value)
{
    if (std::abs(value) > static_cast<double>(std::numeric_limits<float>::max())) {
        return std::numeric_limits<double>::infinity();
    }
    return static_cast<double>(static_cast<float>(value));
}

/// Clips power to the fixed dB profile and rounds to nearest byte, with half-way values rounded upward.
/// Both applications transform in double precision,
/// and the Rust shared-cache tests require equal grids on the shared spectral fixtures.
std::uint8_t quantizePower(const double power)
{
    const auto decibels = POWER_DECIBEL_FACTOR * std::log10(std::max(power, MINIMUM_POWER));
    const auto normalized = (std::clamp(decibels, SpectrogramData::MINIMUM_DECIBELS, SpectrogramData::MAXIMUM_DECIBELS)
                             - SpectrogramData::MINIMUM_DECIBELS)
        / (SpectrogramData::MAXIMUM_DECIBELS - SpectrogramData::MINIMUM_DECIBELS);
    return static_cast<std::uint8_t>(std::floor(normalized * DECIBEL_STEPS + 0.5));
}
}  // namespace

/// Single-threaded implementation with fixed PCM/FFT scratch and one bounded byte vector.
struct SpectrogramBuilderState {
    SpectrogramBuilderState(int channels, int sampleRate);

    void appendColumn();
    void mergePairs();

    /// Bounded column-major artifact and its actual decoded source geometry.
    SpectrogramData data;
    /// Reusable FFT working memory, private to this decoding worker.
    RealFft fft;
    /// Published immutable artifact retained for idempotent completion.
    std::shared_ptr<const SpectrogramData> result;

    /// Fixed source-frame ring storage for the supported mono or stereo channels.
    std::array<std::array<float, SpectrogramData::FFT_SIZE>, MAXIMUM_CHANNELS> pcm {};
    /// Independent channel powers accumulated for the current source window.
    std::array<double, RealFft::BINS> powers {};
    /// Per-source-rate mel row supports calculated once for this builder.
    std::array<SpectrogramRowSupport, SpectrogramData::FREQUENCY_ROWS> rowSupports {};
    /// Windowed samples of one channel, reused for every FFT.
    std::array<double, RealFft::SIZE> windowed {};
    /// Frequency bins of one channel, reused for every FFT.
    std::array<std::complex<double>, RealFft::BINS> bins {};

    /// Channel-average and window-sum power normalization, constant throughout this stream.
    double inverseWindowPower {0.0};
    /// Source sample at the next centered hop, independent of output time reduction.
    std::int64_t nextCenter {0};
    /// Whether completion has frozen the artifact and prohibited further pushes.
    bool finished {false};
    /// Whether every consumed range and PCM sample remains suitable for an optional artifact.
    bool valid {true};
};

/// Prepares the reusable FFT, shared symmetric Hann normalization, and source-rate mel support.
/// The window is float(0.5 - 0.5 * cos(2 * pi * n / (N - 1))), with n in [0, N).
/// The normalization sums these stored float coefficients in double precision.
SpectrogramBuilderState::SpectrogramBuilderState(const int channels, const int sampleRate) :
    valid(channels >= 1 && channels <= MAXIMUM_CHANNELS && sampleRate > 0)
{
    data.channelCount = channels;
    data.sampleRate = sampleRate;

    if (!valid) {
        return;
    }
    data.intensities.reserve(
        static_cast<std::size_t>(SpectrogramData::MAXIMUM_COLUMNS) * SpectrogramData::FREQUENCY_ROWS
    );
    const auto windowSum = spectrogramWindow().sum;
    inverseWindowPower = 1.0 / (windowSum * windowSum * channels);
    const auto maximumMel = frequencyToMel(sampleRate * 0.5);
    const auto melStep = maximumMel / SpectrogramData::FREQUENCY_ROWS;
    const auto frequencyToBin = static_cast<double>(SpectrogramData::FFT_SIZE) / sampleRate;
    for (int row = 0; row < SpectrogramData::FREQUENCY_ROWS; ++row) {
        const auto lowBin = melToFrequency(row * melStep) * frequencyToBin;
        const auto highBin = melToFrequency((row + 1) * melStep) * frequencyToBin;
        auto& support = rowSupports[static_cast<std::size_t>(row)];
        support.firstBin = std::clamp(static_cast<int>(std::ceil(lowBin - 0.5)), 0, HALF_WINDOW);
        support.lastBin = std::clamp(static_cast<int>(std::floor(highBin + 0.5)), support.firstBin, HALF_WINDOW);
    }
}

/// Reduces adjacent byte columns in place without allocating another image or losing isolated peaks.
/// Destination column k reads source columns 2k and 2k + 1 before writing,
/// and never overlaps a source column that a later destination still needs.
void SpectrogramBuilderState::mergePairs()
{
    constexpr auto rows = static_cast<std::size_t>(SpectrogramData::FREQUENCY_ROWS);
    const auto columns = data.columnCount();
    const std::span intensities(data.intensities);
    for (std::size_t column = 0; column < columns / 2; ++column) {
        const auto first = intensities.subspan(2 * column * rows, rows);
        const auto second = intensities.subspan((2 * column + 1) * rows, rows);
        const auto destination = intensities.subspan(column * rows, rows);
        for (std::size_t row = 0; row < rows; ++row) {
            destination[row] = std::max(first[row], second[row]);
        }
    }
    data.intensities.resize((columns / 2) * SpectrogramData::FREQUENCY_ROWS);
    data.samplesPerColumn *= 2;
}

/// Measures one source hop center using leading/trailing zero padding and mean independent channel powers.
/// Interior FFT bins use 4 * magnitudeSquared / windowSumSquared for sinusoid amplitude calibration.
/// DC and Nyquist use factor 1, since their real sinusoids have no distinct negative-frequency partner.
/// Windowed samples and FFT values are rounded to single precision like those of the Rust application,
/// so both share the power arithmetic and reject a spectrum that overflows a float.
void SpectrogramBuilderState::appendColumn()
{
    const auto& window = spectrogramWindow().symmetricHann;
    powers.fill(0.0);
    // The window covers source frames [center - HALF_WINDOW, center + HALF_WINDOW).
    // Frames before zero or at EOF stay zero, and the valid span maps to at most two contiguous ring segments.
    const auto firstFrame = static_cast<std::size_t>(std::max<std::int64_t>(HALF_WINDOW - nextCenter, 0));
    const auto firstSource = std::max<std::int64_t>(nextCenter - HALF_WINDOW, 0);
    const auto lastSource = std::min<std::int64_t>(nextCenter + HALF_WINDOW, data.lengthInSamples);
    const auto validFrames = static_cast<std::size_t>(std::max<std::int64_t>(lastSource - firstSource, 0));
    const auto ringStart = static_cast<std::size_t>(firstSource % SpectrogramData::FFT_SIZE);
    const auto leading = std::min(validFrames, static_cast<std::size_t>(SpectrogramData::FFT_SIZE) - ringStart);
    for (int channel = 0; channel < data.channelCount; ++channel) {
        windowed.fill(0.0);
        const auto& ring = pcm[static_cast<std::size_t>(channel)];
        for (std::size_t index = 0; index < leading; ++index) {
            windowed[firstFrame + index] = static_cast<double>(ring[ringStart + index] * window[firstFrame + index]);
        }
        for (std::size_t index = leading; index < validFrames; ++index) {
            windowed[firstFrame + index] = static_cast<double>(ring[index - leading] * window[firstFrame + index]);
        }
        fft.transform(windowed, bins);
        for (std::size_t bin = 0; bin < bins.size(); ++bin) {
            const auto real = roundToFloat(bins[bin].real());
            const auto imaginary = roundToFloat(bins[bin].imag());
            const auto factor = bin == 0 || bin == bins.size() - 1 ? 1.0 : 4.0;
            powers[bin] += (real * real + imaginary * imaginary) * factor * inverseWindowPower;
        }
    }
    // Finite PCM may overflow the single precision FFT values.
    // Treat that as a missing artifact rather than quantizing NaNs.
    if (std::ranges::any_of(powers, [](const auto power) { return !std::isfinite(power); })) {
        valid = false;
        return;
    }
    if (nextCenter / data.samplesPerColumn >= SpectrogramData::MAXIMUM_COLUMNS) {
        mergePairs();
    }
    const auto column = static_cast<std::size_t>(nextCenter / data.samplesPerColumn);
    if (column == data.columnCount()) {
        data.intensities.resize(data.intensities.size() + SpectrogramData::FREQUENCY_ROWS, 0);
    }
    for (std::size_t row = 0; row < rowSupports.size(); ++row) {
        const auto support = rowSupports[row];
        double maximumPower = 0.0;
        for (int bin = support.firstBin; bin <= support.lastBin; ++bin) {
            maximumPower = std::max(maximumPower, powers[static_cast<std::size_t>(bin)]);
        }
        auto& intensity = data.intensities[column * SpectrogramData::FREQUENCY_ROWS + row];
        intensity = std::max(intensity, quantizePower(maximumPower));
    }
    nextCenter += SpectrogramData::HOP_SIZE;
}

/// Creates an isolated optional-artifact builder, without holding or changing caller PCM.
SpectrogramBuilder::SpectrogramBuilder(const int channels, const int sampleRate) :
    state(std::make_unique<SpectrogramBuilderState>(channels, sampleRate))
{}

/// Releases FFT resources and bounded working memory on the owner's decoding thread.
SpectrogramBuilder::~SpectrogramBuilder() = default;

/// Consumes a checked range of consecutive frames, scheduling a center as soon as its right half is available.
/// A zero-frame range is harmless. Malformed ranges and nonfinite samples invalidate only this builder.
void SpectrogramBuilder::push(const juce::AudioBuffer<float>& samples, const int firstSample, const int frames)
{
    auto& working = *state;
    if (!working.valid || working.finished) {
        return;
    }
    if (firstSample < 0 || frames < 0 || firstSample > samples.getNumSamples()
        || frames > samples.getNumSamples() - firstSample || samples.getNumChannels() != working.data.channelCount
        || working.data.lengthInSamples > std::numeric_limits<std::int64_t>::max() - SpectrogramData::FFT_SIZE - frames)
    {
        working.valid = false;
        return;
    }
    for (int frame = 0; frame < frames; ++frame) {
        const auto position = static_cast<std::size_t>(working.data.lengthInSamples % SpectrogramData::FFT_SIZE);
        for (int channel = 0; channel < working.data.channelCount; ++channel) {
            const auto sample = samples.getSample(channel, firstSample + frame);
            if (!std::isfinite(sample)) {
                working.valid = false;
                return;
            }
            working.pcm[static_cast<std::size_t>(channel)][position] = sample;
        }
        ++working.data.lengthInSamples;
        if (working.data.lengthInSamples == working.nextCenter + HALF_WINDOW) {
            working.appendColumn();
            if (!working.valid) {
                return;
            }
        }
    }
}

/// Flushes just the remaining centers before actual EOF, padding only their missing PCM with zero.
std::shared_ptr<const SpectrogramData> SpectrogramBuilder::finish()
{
    auto& working = *state;
    if (working.finished) {
        return working.result;
    }
    working.finished = true;
    while (working.valid && working.nextCenter < working.data.lengthInSamples) {
        working.appendColumn();
    }
    if (working.valid && isValidSpectrogramData(working.data)) {
        working.result = std::make_shared<SpectrogramData>(std::move(working.data));
    }
    return working.result;
}
}  // namespace audiobatch
