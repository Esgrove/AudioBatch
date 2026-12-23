/// Designs and runs the shared quadrature allpass pair.
/// The coefficients come from the elliptic polyphase halfband design,
/// evaluated with a quarter-rate frequency shift so the two paths differ by 90 degrees instead of 180.

#include "plugin-shared/dsp/QuadratureAllpass.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <complex>
#include <cstddef>
#include <numbers>

namespace esgrove::plugin_shared
{
namespace
{
/// Fewest coefficients the design search tries.
constexpr std::size_t MIN_QUADRATURE_COEFFICIENTS {4};
/// Share of the lowest covered frequency where the design's transition band ends,
/// so the phase bound already holds at QUADRATURE_LOWEST_FREQUENCY.
constexpr double TRANSITION_SHARE {0.9};
/// Number of logarithmically spaced frequencies the design search checks.
constexpr std::size_t PHASE_CHECK_POINTS {512};
/// Series terms smaller than this no longer change the elliptic sums.
constexpr double SERIES_TERM_LIMIT {1e-100};
/// Most terms an elliptic sum takes, far more than any valid design needs.
/// A non-finite or out-of-range nome never reaches SERIES_TERM_LIMIT, so the bound ends its sum.
constexpr int MAX_SERIES_TERMS {256};
/// A quarter of pi, the angle that maps the halfband edge onto the elliptic selectivity factor.
constexpr double QUARTER_PI {std::numbers::pi * 0.25};
/// Phase difference that the two paths aim for, in degrees.
constexpr double QUADRATURE_DEGREES {90.0};

/// Elliptic modulus parameter and nome of a halfband design with the given normalized transition bandwidth.
struct TransitionParameters final {
    /// Squared selectivity factor.
    double modulus {0.0};
    /// Nome of the elliptic functions.
    double nome {0.0};
};

/// Computes the elliptic parameters of a halfband polyphase design from its transition bandwidth,
/// given as a share of the sample rate below one half.
TransitionParameters transitionParameters(const double transition)
{
    auto modulus = std::tan((1.0 - transition * 2.0) * QUARTER_PI);
    modulus *= modulus;
    const auto root = std::pow(1.0 - modulus * modulus, 0.25);
    const auto ratio = 0.5 * (1.0 - root) / (1.0 + root);
    const auto ratioSquared = ratio * ratio;
    const auto ratioFourth = ratioSquared * ratioSquared;
    const auto nome = ratio * (1.0 + ratioFourth * (2.0 + ratioFourth * (15.0 + 150.0 * ratioFourth)));
    return {.modulus = modulus, .nome = nome};
}

/// Sums the numerator series of one coefficient's elliptic function value,
/// until a term falls below SERIES_TERM_LIMIT or after MAX_SERIES_TERMS terms.
double numeratorSeries(const double nome, const int order, const int coefficient)
{
    double sum = 0.0;
    double sign = 1.0;
    for (int index = 0; index < MAX_SERIES_TERMS; ++index) {
        const auto term = std::pow(nome, index * (index + 1))
            * std::sin(static_cast<double>((index * 2 + 1) * coefficient) * std::numbers::pi / order) * sign;
        sum += term;
        sign = -sign;
        if (std::abs(term) <= SERIES_TERM_LIMIT) {
            return sum;
        }
    }
    return sum;
}

/// Sums the denominator series of one coefficient's elliptic function value,
/// until a term falls below SERIES_TERM_LIMIT or after MAX_SERIES_TERMS terms.
double denominatorSeries(const double nome, const int order, const int coefficient)
{
    double sum = 0.0;
    double sign = -1.0;
    for (int index = 1; index <= MAX_SERIES_TERMS; ++index) {
        const auto term = std::pow(nome, index * index)
            * std::cos(static_cast<double>(index * 2 * coefficient) * std::numbers::pi / order) * sign;
        sum += term;
        sign = -sign;
        if (std::abs(term) <= SERIES_TERM_LIMIT) {
            return sum;
        }
    }
    return sum;
}

/// Computes one allpass coefficient of a halfband polyphase design with `count` coefficients.
double designCoefficient(const TransitionParameters& parameters, const std::size_t count, const std::size_t index)
{
    const auto order = static_cast<int>(count * 2 + 1);
    const auto coefficient = static_cast<int>(index + 1);
    const auto numerator = numeratorSeries(parameters.nome, order, coefficient) * std::pow(parameters.nome, 0.25);
    const auto denominator = denominatorSeries(parameters.nome, order, coefficient) + 0.5;
    const auto value = numerator / denominator;
    const auto valueSquared = value * value;
    const auto root = std::sqrt((1.0 - valueSquared * parameters.modulus) * (1.0 - valueSquared / parameters.modulus))
        / (1.0 + valueSquared);
    return (1.0 - root) / (1.0 + root);
}

/// Evaluates one path's frequency response at a normalized angular frequency.
std::complex<double> pathResponse(
    const std::array<double, MAX_QUADRATURE_SECTIONS>& coefficients,
    const std::size_t sections,
    const bool delayed,
    const double angularFrequency
)
{
    const auto delaySquared = std::polar(1.0, -2.0 * angularFrequency);
    std::complex<double> response {1.0, 0.0};
    for (std::size_t section = 0; section < sections; ++section) {
        const auto coefficient = coefficients[section];
        response *= (coefficient - delaySquared) / (1.0 - coefficient * delaySquared);
    }
    if (delayed) {
        response *= std::polar(1.0, -angularFrequency);
    }
    return response;
}

/// Measures the largest deviation from 90 degrees between the paths within the covered band.
double phaseError(const QuadratureDesign& design, const double sampleRate)
{
    const auto highest = std::min(QUADRATURE_HIGHEST_FREQUENCY, sampleRate * QUADRATURE_HIGHEST_SHARE);
    const auto ratio = std::log(highest / QUADRATURE_LOWEST_FREQUENCY);
    double worst = 0.0;
    for (std::size_t point = 0; point < PHASE_CHECK_POINTS; ++point) {
        const auto position = static_cast<double>(point) / static_cast<double>(PHASE_CHECK_POINTS - 1);
        const auto frequency = QUADRATURE_LOWEST_FREQUENCY * std::exp(ratio * position);
        const auto angularFrequency = 2.0 * std::numbers::pi * frequency / sampleRate;
        const auto reference = pathResponse(design.reference, design.referenceSections, false, angularFrequency);
        const auto quadrature = pathResponse(design.quadrature, design.quadratureSections, true, angularFrequency);
        const auto degrees = std::arg(reference / quadrature) * 180.0 / std::numbers::pi;
        worst = std::max(worst, std::abs(degrees - QUADRATURE_DEGREES));
    }
    return worst;
}

/// Designs a pair with `count` coefficients, alternating them between the reference and quadrature paths.
QuadratureDesign designWithCount(const double sampleRate, const std::size_t count)
{
    const auto parameters = transitionParameters(QUADRATURE_LOWEST_FREQUENCY * TRANSITION_SHARE / sampleRate);
    QuadratureDesign design;
    for (std::size_t index = 0; index < count; ++index) {
        const auto coefficient = designCoefficient(parameters, count, index);
        if (index % 2 == 0) {
            design.reference[design.referenceSections++] = coefficient;
        } else {
            design.quadrature[design.quadratureSections++] = coefficient;
        }
    }
    design.phaseErrorDegrees = phaseError(design, sampleRate);
    return design;
}
}  // namespace

/// Designs the smallest pair whose phase difference stays within QUADRATURE_PHASE_TOLERANCE_DEGREES
/// of 90 degrees from QUADRATURE_LOWEST_FREQUENCY to the top of the covered band at this sample rate.
/// Runs during preparation, off the audio thread. Returns the largest design when no smaller one meets the bound.
QuadratureDesign designQuadraturePair(const double sampleRate)
{
    QuadratureDesign design;
    for (auto count = MIN_QUADRATURE_COEFFICIENTS; count <= MAX_QUADRATURE_COEFFICIENTS; count += 2) {
        design = designWithCount(sampleRate, count);
        if (design.phaseErrorDegrees <= QUADRATURE_PHASE_TOLERANCE_DEGREES) {
            break;
        }
    }
    return design;
}

/// Loads a path's coefficients and clears its state. Runs during preparation, off the audio thread.
void AllpassPath::configure(
    const std::array<double, MAX_QUADRATURE_SECTIONS>& sectionCoefficients,
    const std::size_t sections,
    const bool delayed
)
{
    coefficients = sectionCoefficients;
    sectionCount = std::min(sections, MAX_QUADRATURE_SECTIONS);
    delay = delayed;
    reset();
}

/// Returns whether the signal history is finite.
/// A non-finite input sample stays in the recursive outputs forever,
/// so the owner checks this once per block and resets the path when it fails.
bool AllpassPath::hasFiniteState() const noexcept
{
    const auto finite = [](const AllpassSectionState& state) {
        return std::isfinite(state.input1) && std::isfinite(state.input2) && std::isfinite(state.output1)
            && std::isfinite(state.output2);
    };
    return std::isfinite(delayedInput) && std::ranges::all_of(states, finite);
}

/// Clears the signal history without changing the coefficients.
void AllpassPath::reset() noexcept
{
    states.fill({});
    delayedInput = 0.0;
}

/// Filters one sample through every section, each computing y[n] = c x[n] - x[n-2] + c y[n-2].
double AllpassPath::process(const double input) noexcept
{
    auto signal = input;
    if (delay) {
        signal = delayedInput;
        delayedInput = input;
    }
    for (std::size_t section = 0; section < sectionCount; ++section) {
        auto& state = states[section];
        const auto coefficient = coefficients[section];
        const auto output = coefficient * (signal + state.output2) - state.input2;
        state.input2 = state.input1;
        state.input1 = signal;
        state.output2 = state.output1;
        state.output1 = output;
        signal = output;
    }
    return signal;
}
}  // namespace esgrove::plugin_shared
