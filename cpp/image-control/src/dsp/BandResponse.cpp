/// Implements BandResponseModel: the window-smoothed linear-phase targets and the band magnitudes derived from them.

#include "dsp/BandResponse.h"

#include "Parameters.h"
#include "plugin-shared/dsp/CrossoverDesign.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"

#include <juce_core/juce_core.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <numbers>
#include <vector>

namespace esgrove::image_control
{
namespace
{
/// Number of samples across the window's main lobe, which bounds the model error well below a display pixel.
constexpr int LOBE_SAMPLES {129};
/// Below this magnitude the sine in the Dirichlet kernel's denominator is treated as zero, where the kernel peaks.
constexpr double DIRICHLET_SINGULARITY {1.0e-15};
/// Half width of the four-term Blackman-Harris main lobe, in DFT bins of a kernel of 2 * halfLength taps.
constexpr double LOBE_HALF_WIDTH_BINS {4.0};

/// Lowpass and highpass magnitudes of one Linkwitz-Riley crossover at a frequency.
struct LinkwitzRileyMagnitudes {
    /// Magnitude of the lowpass.
    double lowpass {1.0};
    /// Magnitude of the highpass.
    double highpass {0.0};
};

/// Returns the Dirichlet kernel of a symmetric window of 2 * halfLength + 1 taps at an angular frequency.
double dirichlet(const double angle, const int halfLength)
{
    const double denominator = std::sin(angle * 0.5);
    if (std::abs(denominator) < DIRICHLET_SINGULARITY) {
        return 2.0 * static_cast<double>(halfLength) + 1.0;
    }
    return std::sin((static_cast<double>(halfLength) + 0.5) * angle) / denominator;
}

/// Returns the spectrum of the centred Blackman-Harris window at an angular frequency.
/// In centred coordinates every cosine term of the window is positive,
/// so its spectrum is a sum of Dirichlet kernels shifted by multiples of pi / halfLength.
double windowSpectrum(const double angle, const int halfLength)
{
    const double shift = std::numbers::pi / static_cast<double>(halfLength);
    double value = 0.0;
    for (std::size_t term = 0; term < plugin_shared::BLACKMAN_HARRIS.size(); ++term) {
        const double offset = shift * static_cast<double>(term);
        value += plugin_shared::BLACKMAN_HARRIS.at(term) * 0.5
            * (dirichlet(angle - offset, halfLength) + dirichlet(angle + offset, halfLength));
    }
    return value;
}

/// Returns the Linkwitz-Riley lowpass and highpass magnitudes of a minimum-phase crossover at a frequency.
/// The filters are designed with the bilinear transform at the prewarped crossover,
/// so with Ω = tan(πf / fs) / tan(πfc / fs) the lowpass is 1 / (1 + Ω^n) and the highpass Ω^n / (1 + Ω^n),
/// where n is 4 for 24 dB per octave and 8 for 48 dB per octave. At and above Nyquist only the highpass passes.
/// The crossover is limited to the highest design frequency, as the realized filters are.
LinkwitzRileyMagnitudes linkwitzRileyMagnitudes(
    const double frequency,
    const double crossover,
    const double sampleRate,
    const plugin_shared::CrossoverSlope slope
)
{
    const double nyquist = sampleRate * 0.5;
    if (frequency >= nyquist) {
        return {.lowpass = 0.0, .highpass = 1.0};
    }
    const double designed = std::min(crossover, plugin_shared::MAX_DESIGN_FREQUENCY_RATIO * sampleRate);
    const double warped
        = std::tan(std::numbers::pi * frequency / sampleRate) / std::tan(std::numbers::pi * designed / sampleRate);
    const double power
        = slope == plugin_shared::CrossoverSlope::decibels24 ? std::pow(warped, 4.0) : std::pow(warped, 8.0);
    return {.lowpass = 1.0 / (1.0 + power), .highpass = power / (1.0 + power)};
}
}  // namespace

/// Builds the lobe table of the window spectrum for the sample rate's kernel half length.
/// The kernel's DC normalization makes the smoothed target exactly one at DC, so the weights sum to one.
void BandResponseModel::configure(const BandResponseSettings& newSettings)
{
    settings = newSettings;
    const int halfLength = plugin_shared::kernelHalfLength(settings.sampleRate);
    const double lobeAngle = LOBE_HALF_WIDTH_BINS * std::numbers::pi / static_cast<double>(halfLength);
    lobeHalfWidth = lobeAngle * settings.sampleRate / (2.0 * std::numbers::pi);
    lobeOffsets.assign(LOBE_SAMPLES, 0.0);
    lobeWeights.assign(LOBE_SAMPLES, 0.0);
    double sum = 0.0;
    for (int sample = 0; sample < LOBE_SAMPLES; ++sample) {
        const double position = static_cast<double>(sample) / static_cast<double>(LOBE_SAMPLES - 1) * 2.0 - 1.0;
        const double angle = position * lobeAngle;
        // Trapezoidal integration halves the two end samples.
        const double edge = sample == 0 || sample == LOBE_SAMPLES - 1 ? 0.5 : 1.0;
        const double weight = windowSpectrum(angle, halfLength) * edge;
        lobeOffsets[static_cast<std::size_t>(sample)] = position * lobeHalfWidth;
        lobeWeights[static_cast<std::size_t>(sample)] = weight;
        sum += weight;
    }
    for (auto& weight : lobeWeights) {
        weight /= sum;
    }
}

/// Returns whether the model was configured with these settings, so a caller can skip an unchanged configuration.
bool BandResponseModel::hasSettings(const BandResponseSettings& candidate) const noexcept
{
    return juce::exactlyEqual(settings.sampleRate, candidate.sampleRate) && settings.phase == candidate.phase
        && settings.slope == candidate.slope;
}

/// Returns the settings the model was configured with.
const BandResponseSettings& BandResponseModel::getSettings() const noexcept
{
    return settings;
}

/// Returns the magnitude of the designed linear-phase lowpass at a frequency:
/// the target smoothed by the window's main lobe, which the kernel's finite length imposes.
/// Frequencies whose whole lobe lies in the passband or the stopband return the target exactly.
double BandResponseModel::lowpassMagnitude(const double frequency, const double crossover) const
{
    const double transitionLow = crossover * std::pow(2.0, -plugin_shared::TRANSITION_OCTAVES * 0.5);
    const double transitionHigh = crossover * std::pow(2.0, plugin_shared::TRANSITION_OCTAVES * 0.5);
    if (lobeWeights.empty() || frequency + lobeHalfWidth <= transitionLow) {
        return plugin_shared::crossoverLowpassMagnitude(frequency, crossover);
    }
    if (frequency - lobeHalfWidth >= transitionHigh) {
        return 0.0;
    }
    double value = 0.0;
    for (std::size_t sample = 0; sample < lobeWeights.size(); ++sample) {
        // The target of a real filter is even in frequency, so negative frequencies fold back.
        value += lobeWeights[sample]
            * plugin_shared::crossoverLowpassMagnitude(std::abs(frequency - lobeOffsets[sample]), crossover);
    }
    return value;
}

/// Returns the realized magnitude of each band at a frequency, for crossovers in ascending order.
/// The linear-phase bands are differences of zero-phase lowpasses, so their magnitudes are those differences.
/// The minimum-phase bands come from a Linkwitz-Riley tree: each band is the highpasses of every crossover below it
/// and the lowpass of the crossover above it, and the allpasses that align the lower bands have a unit magnitude.
BandMagnitudes BandResponseModel::magnitudes(const double frequency, const Crossovers& crossovers) const
{
    if (settings.phase == plugin_shared::PhaseMode::minimum) {
        BandMagnitudes result {};
        double highpassed = 1.0;
        for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
            const auto filters = linkwitzRileyMagnitudes(
                frequency, static_cast<double>(crossovers.at(crossover)), settings.sampleRate, settings.slope
            );
            result.at(crossover) = highpassed * filters.lowpass;
            highpassed *= filters.highpass;
        }
        result.back() = highpassed;
        return result;
    }
    std::array<double, BAND_COUNT + 1> lowpasses {};
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        lowpasses.at(crossover + 1) = lowpassMagnitude(frequency, static_cast<double>(crossovers.at(crossover)));
    }
    lowpasses.back() = 1.0;
    BandMagnitudes result {};
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        result.at(band) = std::max(0.0, lowpasses.at(band + 1) - lowpasses.at(band));
    }
    return result;
}
}  // namespace esgrove::image_control
