/// Declares the minimum-phase band split that both plugins share:
/// Linkwitz-Riley crossovers of fourth or eighth order,
/// built from topology-preserving-transform state variable filters,
/// with allpass compensation so that every band count sums to an allpass cascade.
/// The state variable filters keep their state meaningful while their coefficients glide,
/// and one coefficient set serves every splitter of a plugin.

#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <span>

namespace esgrove::plugin_shared
{
/// Most crossovers one splitter supports.
constexpr std::size_t MAX_SPLIT_CROSSOVERS {3};
/// Most bands one splitter produces.
constexpr std::size_t MAX_SPLIT_BANDS {MAX_SPLIT_CROSSOVERS + 1};
/// Most second-order sections of one crossover's Butterworth filter, two for eighth-order Linkwitz-Riley.
constexpr std::size_t MAX_BUTTERWORTH_SECTIONS {2};
/// Highest crossover design frequency as a share of the sample rate, 95 percent of the Nyquist frequency.
/// Prewarping maps frequencies at or above the Nyquist frequency to a non-positive cutoff with unstable poles,
/// so designSplit designs a higher crossover at this frequency instead, and the overlay model follows it.
/// At 44.1 kHz it is above 20 kHz, the highest crossover, so the clamp only acts at lower sample rates.
constexpr double MAX_DESIGN_FREQUENCY_RATIO {0.475};
/// State variable filter states of one crossover: the first section shared by its lowpass and highpass,
/// the later sections of the first Butterworth pass for each of them, and every section of the second pass for each.
constexpr std::size_t CROSSOVER_STATE_COUNT {4 * MAX_BUTTERWORTH_SECTIONS - 1};

/// How a plugin splits its bands.
/// Linear phase delays every frequency equally through long FIR filters, with latency.
/// Minimum phase uses Linkwitz-Riley IIR crossovers, with zero latency and a frequency-dependent phase shift.
enum class PhaseMode : std::uint8_t { linear, minimum };
/// Number of phase modes.
constexpr int PHASE_MODE_COUNT {2};

/// Slope of the minimum-phase Linkwitz-Riley crossovers.
/// 24 dB per octave squares a second-order Butterworth filter, and 48 dB per octave a fourth-order one.
enum class CrossoverSlope : std::uint8_t { decibels24, decibels48 };
/// Number of crossover slopes.
constexpr int CROSSOVER_SLOPE_COUNT {2};

/// Coefficients of one topology-preserving-transform state variable filter section.
struct StateVariableCoefficients final {
    /// Damping, the inverse of the quality factor.
    double damping {0.0};
    /// First integrator gain, 1 / (1 + g (g + damping)) for the prewarped cutoff g.
    double gain1 {0.0};
    /// Second integrator gain, g times gain1.
    double gain2 {0.0};
    /// Third integrator gain, g times gain2.
    double gain3 {0.0};
};

/// State of one state variable filter section: its two integrator memories.
struct StateVariableState final {
    /// First integrator memory.
    double integrator1 {0.0};
    /// Second integrator memory.
    double integrator2 {0.0};
};

/// Outputs of one state variable filter section for one sample.
struct StateVariableOutputs final {
    /// Lowpass output.
    double lowpass {0.0};
    /// Bandpass output.
    double bandpass {0.0};
    /// Highpass output.
    double highpass {0.0};
};

/// Coefficients of one crossover: its Butterworth sections from the lowest quality factor.
struct CrossoverCoefficients final {
    /// Butterworth sections, of which the first `sectionCount` are used.
    std::array<StateVariableCoefficients, MAX_BUTTERWORTH_SECTIONS> sections {};
    /// Number of used sections, one for 24 dB per octave and two for 48 dB per octave.
    std::size_t sectionCount {1};
};

/// Coefficients of a whole split, which every splitter of a plugin shares.
struct SplitCoefficients final {
    /// Coefficients of each crossover, from the lowest.
    std::array<CrossoverCoefficients, MAX_SPLIT_CROSSOVERS> crossovers {};
    /// Number of used crossovers.
    std::size_t crossoverCount {0};
};

/// Splits one signal into Linkwitz-Riley bands, from one to MAX_SPLIT_CROSSOVERS crossovers.
/// Band i is the lowpass of crossover i applied to the highpass of crossover i - 1,
/// and the lower bands pass the allpasses of every higher crossover,
/// so all bands sum to the cascade of every crossover's allpass, with a flat magnitude.
/// Every method runs without allocation or locking, so it is safe on the audio thread.
class LinkwitzRileySplitter
{
public:
    [[nodiscard]] std::array<double, MAX_SPLIT_BANDS> process(
        double input,
        const SplitCoefficients& coefficients
    ) noexcept;

    [[nodiscard]] bool hasFiniteState() const noexcept;

    void reset() noexcept;

private:
    /// States of every crossover's Linkwitz-Riley lowpass and highpass, CROSSOVER_STATE_COUNT per crossover.
    std::array<StateVariableState, CROSSOVER_STATE_COUNT * MAX_SPLIT_CROSSOVERS> crossoverStates {};
    /// States of the compensation allpasses, one set of sections per lower band and higher crossover.
    std::array<StateVariableState, MAX_BUTTERWORTH_SECTIONS * MAX_SPLIT_CROSSOVERS * MAX_SPLIT_CROSSOVERS>
        compensationStates {};
};

[[nodiscard]] SplitCoefficients designSplit(
    std::span<const float> frequencies,
    double sampleRate,
    CrossoverSlope slope
) noexcept;

[[nodiscard]] StateVariableOutputs processStateVariable(
    double input,
    const StateVariableCoefficients& coefficients,
    StateVariableState& state
) noexcept;
}  // namespace esgrove::plugin_shared
