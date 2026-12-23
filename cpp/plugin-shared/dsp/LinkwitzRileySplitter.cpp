/// Implements the topology-preserving-transform state variable filter and the Linkwitz-Riley band split built from it.

#include "plugin-shared/dsp/LinkwitzRileySplitter.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <numbers>
#include <span>

namespace esgrove::plugin_shared
{
namespace
{
/// Damping of the single section of a second-order Butterworth filter, the square root of two.
constexpr double BUTTERWORTH_2_DAMPING {std::numbers::sqrt2};
/// Dampings of the two sections of a fourth-order Butterworth filter, 2 cos(pi / 8) and 2 cos(3 pi / 8),
/// from the lowest quality factor.
constexpr std::array<double, MAX_BUTTERWORTH_SECTIONS> BUTTERWORTH_4_DAMPINGS {
    1.847'759'065'022'573'5,
    0.765'366'864'730'179'6,
};

/// Designs one state variable section with a prewarped cutoff,
/// which matches the bilinear transform of the analog section at every frequency
/// and puts the cutoff exactly at the requested frequency.
StateVariableCoefficients designSection(const double prewarpedCutoff, const double damping)
{
    const double gain1 = 1.0 / (1.0 + prewarpedCutoff * (prewarpedCutoff + damping));
    const double gain2 = prewarpedCutoff * gain1;
    return {.damping = damping, .gain1 = gain1, .gain2 = gain2, .gain3 = prewarpedCutoff * gain2};
}

/// Returns the index of the compensation states of one band and one higher crossover.
std::size_t compensationIndex(const std::size_t band, const std::size_t crossover, const std::size_t section)
{
    return (band * MAX_SPLIT_CROSSOVERS + crossover) * MAX_BUTTERWORTH_SECTIONS + section;
}

/// Returns whether both integrator memories of a state variable section are finite.
bool isFiniteState(const StateVariableState& state) noexcept
{
    return std::isfinite(state.integrator1) && std::isfinite(state.integrator2);
}
}  // namespace

/// Designs the coefficients of every crossover for ascending frequencies and a positive sample rate.
/// A frequency above MAX_DESIGN_FREQUENCY_RATIO of the sample rate is designed at that frequency,
/// so every crossover stays stable at low sample rates, and lower frequencies keep their exact design.
/// Runs on the audio thread while a crossover glides, so it neither allocates nor locks.
SplitCoefficients designSplit(
    const std::span<const float> frequencies,
    const double sampleRate,
    const CrossoverSlope slope
) noexcept
{
    SplitCoefficients result;
    result.crossoverCount = std::min(frequencies.size(), MAX_SPLIT_CROSSOVERS);
    for (std::size_t crossover = 0; crossover < result.crossoverCount; ++crossover) {
        const double frequency
            = std::min(static_cast<double>(frequencies[crossover]), MAX_DESIGN_FREQUENCY_RATIO * sampleRate);
        const double prewarped = std::tan(std::numbers::pi * frequency / sampleRate);
        auto& coefficients = result.crossovers.at(crossover);
        switch (slope) {
            case CrossoverSlope::decibels24:
                coefficients.sectionCount = 1;
                coefficients.sections[0] = designSection(prewarped, BUTTERWORTH_2_DAMPING);
                break;
            case CrossoverSlope::decibels48:
                coefficients.sectionCount = MAX_BUTTERWORTH_SECTIONS;
                for (std::size_t section = 0; section < MAX_BUTTERWORTH_SECTIONS; ++section) {
                    coefficients.sections.at(section) = designSection(prewarped, BUTTERWORTH_4_DAMPINGS.at(section));
                }
                break;
        }
    }
    return result;
}

/// Filters one sample through a state variable section and returns its lowpass, bandpass, and highpass outputs.
/// The trapezoidal integrators keep the section stable and its state meaningful while the coefficients change.
StateVariableOutputs processStateVariable(
    const double input,
    const StateVariableCoefficients& coefficients,
    StateVariableState& state
) noexcept
{
    const double difference = input - state.integrator2;
    const double bandpass = coefficients.gain1 * state.integrator1 + coefficients.gain2 * difference;
    const double lowpass = state.integrator2 + coefficients.gain2 * state.integrator1 + coefficients.gain3 * difference;
    state.integrator1 = 2.0 * bandpass - state.integrator1;
    state.integrator2 = 2.0 * lowpass - state.integrator2;
    return {
        .lowpass = lowpass,
        .bandpass = bandpass,
        .highpass = input - coefficients.damping * bandpass - lowpass,
    };
}

/// Splits one sample. Each crossover squares its Butterworth lowpass and highpass into a Linkwitz-Riley pair,
/// splits what the crossover below passed upward, and every band below a crossover passes that crossover's allpass,
/// the Butterworth sections with the bandpass subtracted twice, so all bands share one phase response.
std::array<double, MAX_SPLIT_BANDS> LinkwitzRileySplitter::process(
    const double input,
    const SplitCoefficients& coefficients
) noexcept
{
    std::array<double, MAX_SPLIT_BANDS> bands {};
    double remaining = input;
    for (std::size_t crossover = 0; crossover < coefficients.crossoverCount; ++crossover) {
        const auto& sections = coefficients.crossovers[crossover].sections;
        const std::size_t sectionCount = coefficients.crossovers[crossover].sectionCount;
        std::size_t state = crossover * CROSSOVER_STATE_COUNT;
        const auto first = processStateVariable(remaining, sections[0], crossoverStates[state++]);
        double lowpass = first.lowpass;
        double highpass = first.highpass;
        for (std::size_t section = 1; section < sectionCount; ++section) {
            lowpass = processStateVariable(lowpass, sections[section], crossoverStates[state++]).lowpass;
            highpass = processStateVariable(highpass, sections[section], crossoverStates[state++]).highpass;
        }
        for (std::size_t section = 0; section < sectionCount; ++section) {
            lowpass = processStateVariable(lowpass, sections[section], crossoverStates[state++]).lowpass;
            highpass = processStateVariable(highpass, sections[section], crossoverStates[state++]).highpass;
        }
        bands[crossover] = lowpass;
        remaining = highpass;
    }
    bands[coefficients.crossoverCount] = remaining;

    for (std::size_t band = 0; band + 1 < coefficients.crossoverCount; ++band) {
        for (std::size_t crossover = band + 1; crossover < coefficients.crossoverCount; ++crossover) {
            const auto& compensation = coefficients.crossovers[crossover];
            for (std::size_t section = 0; section < compensation.sectionCount; ++section) {
                const auto& sectionCoefficients = compensation.sections[section];
                const auto outputs = processStateVariable(
                    bands[band], sectionCoefficients, compensationStates[compensationIndex(band, crossover, section)]
                );
                bands[band] -= 2.0 * sectionCoefficients.damping * outputs.bandpass;
            }
        }
    }
    return bands;
}

/// Returns whether every filter state is finite.
/// A non-finite input sample stays in the recursive state forever,
/// so the owner checks this once per block and resets the splitter when it fails.
bool LinkwitzRileySplitter::hasFiniteState() const noexcept
{
    return std::ranges::all_of(crossoverStates, isFiniteState)
        && std::ranges::all_of(compensationStates, isFiniteState);
}

/// Clears every filter state, so the next sample starts without history.
void LinkwitzRileySplitter::reset() noexcept
{
    crossoverStates.fill({});
    compensationStates.fill({});
}
}  // namespace esgrove::plugin_shared
