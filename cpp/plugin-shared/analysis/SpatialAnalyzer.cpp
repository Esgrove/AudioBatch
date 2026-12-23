/// Implements SpatialAnalyzer: the tiers, the ring of recent samples, the packed transform of both channels,
/// the zero-padded Hann-windowed transforms, and the per-bin position, balance, level, and coherence.

#include "plugin-shared/analysis/SpatialAnalyzer.h"

#include "plugin-shared/analysis/StereoPositionCurve.h"
#include "plugin-shared/dsp/CrossoverDesign.h"
#include "plugin-shared/ParameterSupport.h"

#include <algorithm>
#include <cmath>
#include <complex>
#include <cstddef>
#include <functional>
#include <memory>
#include <span>
#include <utility>
#include <vector>

namespace esgrove::plugin_shared
{
namespace
{
/// Sample rate up to which the tier layouts apply. Each doubling above it doubles the windows and hops.
constexpr double TIER_REFERENCE_SAMPLE_RATE {48'000.0};
/// Bins whose normalized level is below this, about −120 dB, are not reported.
constexpr float SILENCE_LEVEL {1.0e-12F};
/// Weight of the spectrum two bins to each side of a bin in the periodic Hann window,
/// applied to a transform zero padded to twice the window length: H[k] = X[k] / 2 − (X[k − 2] + X[k + 2]) / 4.
constexpr float HANN_SIDE_WEIGHT {0.25F};
/// Transform-bin reach of the periodic Hann spectral filters after twofold zero padding.
constexpr int HANN_FILTER_BIN_REACH {2};

/// Builds a tier for a layout at a sample rate: its FFT, spectra, and level scale.
AnalysisTier makeTier(const TierLayout& layout, const int doublings)
{
    AnalysisTier tier;
    const int windowOrder = layout.windowOrder + doublings;
    tier.windowLength = std::size_t {1} << static_cast<unsigned>(windowOrder);
    // The transform is twice the window, so the zero padding interpolates between the window's own bins.
    tier.fft = std::make_unique<juce::dsp::FFT>(windowOrder + 1);
    const auto fftSize = static_cast<std::size_t>(tier.fft->getSize());
    tier.samples.assign(fftSize, {});
    tier.spectrum.assign(fftSize, {});
    tier.minFrequency = layout.minFrequency;
    tier.maxFrequency = layout.maxFrequency;
    tier.hop = layout.hop << static_cast<unsigned>(doublings);

    // The periodic Hann window sums to half its length,
    // and a sine of amplitude A peaks at A times half the window sum in its bin.
    const double windowSum = static_cast<double>(tier.windowLength) * 0.5;
    const double fullScaleMagnitude = windowSum * 0.5;
    tier.levelScale = static_cast<float>(1.0 / (fullScaleMagnitude * fullScaleMagnitude));
    return tier;
}

/// Separates the left and right spectra at a bin from the packed transform of both channels,
/// wrapping bins below 0 and above the transform length, which the spectrum filters reach at its edges.
/// Since both inputs are real, the packed spectrum X separates into
/// L[k] = (X[k] + conj(X[N − k])) / 2 and R[k] = (X[k] − conj(X[N − k])) / 2i.
std::pair<std::complex<float>, std::complex<float>> separateChannels(
    const std::span<const std::complex<float>> spectrum,
    const int bin
)
{
    const auto size = static_cast<int>(spectrum.size());
    const int wrapped = ((bin % size) + size) % size;
    const std::complex<float> packed = spectrum[static_cast<std::size_t>(wrapped)];
    const std::complex<float> mirrored = std::conj(spectrum[static_cast<std::size_t>((size - wrapped) % size)]);
    const std::complex<float> left = (packed + mirrored) * 0.5F;
    const std::complex<float> difference = (packed - mirrored) * 0.5F;
    // Dividing by i turns a + bi into b − ai.
    return {left, {difference.imag(), -difference.real()}};
}

/// Returns a spectrum value divided by 2i: (a + bi) / 2i = (b − ai) / 2.
std::complex<float> divideByTwoI(const std::complex<float> value)
{
    return {value.imag() * 0.5F, -value.real() * 0.5F};
}
}  // namespace

/// Creates an analyzer with a tier per layout, given from the lowest frequencies to the highest,
/// for 48 kHz audio with the default stereo position curve. Copies the layouts, of which there is at least one.
SpatialAnalyzer::SpatialAnalyzer(const std::span<const TierLayout> tierLayouts) :
    layouts(tierLayouts.begin(), tierLayouts.end())
{
    jassert(!layouts.empty());
    prepare(ANALYZER_DEFAULT_SAMPLE_RATE);
}

/// Forgets the recent samples, as if the input had been silent.
void SpatialAnalyzer::clear()
{
    std::ranges::fill(leftHistory, 0.0F);
    std::ranges::fill(rightHistory, 0.0F);
    for (auto& tier : tiers) {
        tier.samplesSinceFrame = 0;
    }
    processedSamples = 0;
    writePosition = 0;
}

/// Builds the tiers for a sample rate and clears the recent samples.
/// Allocates, so it runs when the editor opens or the sample rate changes.
void SpatialAnalyzer::prepare(const double newSampleRate)
{
    sampleRate = newSampleRate;
    const int doublings = sampleRateDoublings(sampleRate, TIER_REFERENCE_SAMPLE_RATE);
    tiers.clear();
    std::size_t longestWindow = 0;
    std::size_t mostPoints = 0;
    for (const auto& layout : layouts) {
        tiers.push_back(makeTier(layout, doublings));
        longestWindow = std::max(longestWindow, tiers.back().windowLength);
        mostPoints = std::max(mostPoints, tiers.back().windowLength);
    }
    leftHistory.assign(longestWindow, 0.0F);
    rightHistory.assign(longestWindow, 0.0F);
    // A tier reports at most half its transform, its window length, and the spectrum filters reach two bins further.
    points.reserve(mostPoints);
    rawLeft.reserve(mostPoints + static_cast<std::size_t>(2 * HANN_FILTER_BIN_REACH));
    rawRight.reserve(mostPoints + static_cast<std::size_t>(2 * HANN_FILTER_BIN_REACH));
    hannLeft.reserve(mostPoints);
    hannRight.reserve(mostPoints);
    crossPowers.reserve(mostPoints);
    leftPowers.reserve(mostPoints);
    reassignedFrequencies.reserve(mostPoints);
    rightPowers.reserve(mostPoints);
    clear();
}

/// Adds equally sized channel spans and reports tiers exactly at their next audio-time deadline.
/// Simultaneous deadlines arrive low-to-high with one group end, independently of caller chunk boundaries.
/// Non-finite samples become silence only in this display history. The source audio is never modified.
void SpatialAnalyzer::pushSamples(const std::span<const float> left, const std::span<const float> right)
{
    jassert(left.size() == right.size());
    if (left.size() != right.size()) {
        return;
    }
    const std::size_t ringMask = leftHistory.size() - 1;
    std::size_t consumed = 0;
    while (consumed < left.size()) {
        std::size_t count = left.size() - consumed;
        for (const auto& tier : tiers) {
            count = std::min(count, tier.hop - tier.samplesSinceFrame);
        }
        for (std::size_t sample = 0; sample < count; ++sample) {
            const float leftValue = left[consumed + sample];
            const float rightValue = right[consumed + sample];
            leftHistory[writePosition] = std::isfinite(leftValue) ? leftValue : 0.0F;
            rightHistory[writePosition] = std::isfinite(rightValue) ? rightValue : 0.0F;
            writePosition = (writePosition + 1) & ringMask;
        }
        consumed += count;
        processedSamples += count;
        advanceTierDeadlines(count);
    }
}

/// Advances all tier counters after a bounded history write and reports the due tiers in frequency order.
/// The final due tier closes their shared audio-time group.
void SpatialAnalyzer::advanceTierDeadlines(const std::size_t count)
{
    std::size_t lastDue = tiers.size();
    for (std::size_t index = 0; index < tiers.size(); ++index) {
        auto& tier = tiers[index];
        tier.samplesSinceFrame += count;
        if (tier.samplesSinceFrame == tier.hop) {
            lastDue = index;
        }
    }
    for (std::size_t index = 0; index < tiers.size(); ++index) {
        auto& tier = tiers[index];
        if (tier.samplesSinceFrame == tier.hop) {
            tier.samplesSinceFrame = 0;
            analyzeTier(
                tier,
                SpectralFrameInfo {
                    .tierIndex = index,
                    .frameSeconds = static_cast<double>(tier.hop) / sampleRate,
                    .endSeconds = static_cast<double>(processedSamples) / sampleRate,
                    .lastAtTime = index == lastDue,
                }
            );
        }
    }
}

/// Sets the function that receives every analyzed frame.
void SpatialAnalyzer::setFrameCallback(SpectralFrameCallback callback)
{
    frameCallback = std::move(callback);
}

/// Sets the curve that maps the level difference between the channels to the stereo position.
void SpatialAnalyzer::setPositionCurve(const StereoPositionCurve& curve)
{
    positionCurve = curve;
}

/// Transforms the newest window of both channels for a tier,
/// and reports the bins in the tier's frequency range that are not silent.
/// Both channels share one complex transform, the left as the real part and the right as the imaginary part.
///
/// The frame is transformed unwindowed, and the periodic Hann window h(n) = 1/2 − cos(2πn/W)/2 is applied
/// to the spectrum: with the transform twice the window length W, its cosine shifts the spectrum by two bins,
/// so H[k] = X[k]/2 − (X[k − 2] + X[k + 2])/4.
/// Its time derivative h'(n) = (π/W) sin(2πn/W) gives D[k] = (π/W) (X[k − 2] − X[k + 2]) / 2i the same way.
/// Each bin is reassigned to the frequency its energy comes from, f − fs/2π · Im(D · conj(H)) / |H|²,
/// summed over both channels, and keeps its own frequency when that lies outside the window's main lobe.
///
/// The stereo position, balance, and coherence are measured over the bins within POSITION_SMOOTHING_OCTAVES,
/// which draws decorrelated content at its average position, while the level is the bin's own.
void SpatialAnalyzer::analyzeTier(AnalysisTier& tier, const SpectralFrameInfo& frame)
{
    const std::size_t windowLength = tier.windowLength;
    const std::size_t ringMask = leftHistory.size() - 1;
    const std::size_t start = (writePosition + leftHistory.size() - windowLength) & ringMask;
    for (std::size_t sample = 0; sample < windowLength; ++sample) {
        const std::size_t index = (start + sample) & ringMask;
        tier.samples[sample] = {leftHistory[index], rightHistory[index]};
    }
    // The zero padding after the window stays zero, since the transform does not write its input.
    tier.fft->perform(tier.samples.data(), tier.spectrum.data(), false);

    const int fftSize = tier.fft->getSize();
    const double binWidth = sampleRate / static_cast<double>(fftSize);
    const double lowest = std::max(tier.minFrequency, static_cast<double>(MIN_FREQUENCY));
    const double highest = std::min(tier.maxFrequency, static_cast<double>(MAX_FREQUENCY));
    const int firstBin = std::max(1, static_cast<int>(std::ceil(lowest / binWidth)));
    const int lastBin = std::min(fftSize / 2 - 1, static_cast<int>(std::floor(highest / binWidth)));

    points.clear();
    if (lastBin >= firstBin) {
        const auto binCount = static_cast<std::size_t>(lastBin - firstBin) + 1;
        rawLeft.resize(binCount + static_cast<std::size_t>(2 * HANN_FILTER_BIN_REACH));
        rawRight.resize(binCount + static_cast<std::size_t>(2 * HANN_FILTER_BIN_REACH));
        for (std::size_t offset = 0; offset < binCount + static_cast<std::size_t>(2 * HANN_FILTER_BIN_REACH); ++offset)
        {
            const auto [left, right]
                = separateChannels(tier.spectrum, firstBin - HANN_FILTER_BIN_REACH + static_cast<int>(offset));
            rawLeft[offset] = left;
            rawRight[offset] = right;
        }

        hannLeft.resize(binCount);
        hannRight.resize(binCount);
        crossPowers.resize(binCount);
        leftPowers.resize(binCount);
        reassignedFrequencies.resize(binCount);
        rightPowers.resize(binCount);
        const auto derivativeScale
            = static_cast<float>(juce::MathConstants<double>::pi / static_cast<double>(windowLength));
        const double radiansToHertz = sampleRate / juce::MathConstants<double>::twoPi;
        // The main lobe of the Hann window reaches two of its own bins, four transform bins, to each side.
        const double lobeHalfWidth = 4.0 * binWidth;
        for (std::size_t index = 0; index < binCount; ++index) {
            const std::size_t centre = index + HANN_FILTER_BIN_REACH;
            hannLeft[index] = rawLeft[centre] * 0.5F
                - (rawLeft[centre - HANN_FILTER_BIN_REACH] + rawLeft[centre + HANN_FILTER_BIN_REACH])
                    * HANN_SIDE_WEIGHT;
            hannRight[index] = rawRight[centre] * 0.5F
                - (rawRight[centre - HANN_FILTER_BIN_REACH] + rawRight[centre + HANN_FILTER_BIN_REACH])
                    * HANN_SIDE_WEIGHT;
            const std::complex<float> derivativeLeft
                = divideByTwoI(rawLeft[centre - HANN_FILTER_BIN_REACH] - rawLeft[centre + HANN_FILTER_BIN_REACH])
                * derivativeScale;
            const std::complex<float> derivativeRight
                = divideByTwoI(rawRight[centre - HANN_FILTER_BIN_REACH] - rawRight[centre + HANN_FILTER_BIN_REACH])
                * derivativeScale;
            leftPowers[index] = std::norm(hannLeft[index]);
            rightPowers[index] = std::norm(hannRight[index]);
            crossPowers[index] = (hannLeft[index] * std::conj(hannRight[index])).real();
            const float power = leftPowers[index] + rightPowers[index];
            const double frequency = static_cast<double>(firstBin + static_cast<int>(index)) * binWidth;
            double reassigned = frequency;
            if (power > 0.0F) {
                const float shift = (derivativeLeft * std::conj(hannLeft[index])).imag()
                    + (derivativeRight * std::conj(hannRight[index])).imag();
                const double correction = radiansToHertz * static_cast<double>(shift / power);
                if (std::abs(correction) <= lobeHalfWidth) {
                    reassigned = frequency - correction;
                }
            }
            reassignedFrequencies[index] = static_cast<float>(
                std::clamp(reassigned, static_cast<double>(MIN_FREQUENCY), static_cast<double>(MAX_FREQUENCY))
            );
        }

        appendSpectralPoints(firstBin, binCount, binWidth, tier.levelScale);
    }
    if (frameCallback) {
        frameCallback(points, frame);
    }
}

/// Builds finite display points from cached bin powers, preserving ascending neighbourhood summation order.
void SpatialAnalyzer::appendSpectralPoints(
    const int firstBin,
    const std::size_t binCount,
    const double binWidth,
    const float levelScale
)
{
    const double smoothingRatio = std::exp2(POSITION_SMOOTHING_OCTAVES * 0.5) - 1.0;
    for (std::size_t index = 0; index < binCount; ++index) {
        const float level = (leftPowers[index] + rightPowers[index]) * levelScale;
        if (!std::isfinite(level) || level < SILENCE_LEVEL) {
            continue;
        }
        const double frequency = static_cast<double>(firstBin + static_cast<int>(index)) * binWidth;
        const auto reach = static_cast<std::size_t>(std::floor(frequency * smoothingRatio / binWidth));
        const std::size_t firstNeighbour = index - std::min(index, reach);
        const std::size_t lastNeighbour = std::min(binCount - 1, index + reach);
        float leftPower = 0.0F;
        float rightPower = 0.0F;
        float crossPower = 0.0F;
        for (std::size_t neighbour = firstNeighbour; neighbour <= lastNeighbour; ++neighbour) {
            leftPower += leftPowers[neighbour];
            rightPower += rightPowers[neighbour];
            crossPower += crossPowers[neighbour];
        }
        const float powerProduct = leftPower * rightPower;
        if (!std::isfinite(leftPower) || !std::isfinite(rightPower) || !std::isfinite(crossPower)
            || !std::isfinite(powerProduct))
        {
            continue;
        }
        const float position = positionFromMagnitudes(std::sqrt(leftPower), std::sqrt(rightPower), positionCurve);
        // The bin's own power is above SILENCE_LEVEL, so the sum is positive,
        // and the product would overflow before the sum does.
        const float balance = (leftPower - rightPower) / (leftPower + rightPower);
        const float coherence = powerProduct > 0.0F ? crossPower / std::sqrt(powerProduct) : 1.0F;
        if (!std::isfinite(position) || !std::isfinite(coherence)) {
            continue;
        }
        points.push_back({
            .frequency = static_cast<float>(frequency),
            .reassignedFrequency = reassignedFrequencies[index],
            .spacing = static_cast<float>(binWidth),
            .position = position,
            .balance = balance,
            .level = level,
            .coherence = std::clamp(coherence, -1.0F, 1.0F),
        });
    }
}

}  // namespace esgrove::plugin_shared
