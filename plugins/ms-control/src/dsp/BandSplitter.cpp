/// Implements the Butterworth biquads and the Linkwitz-Riley band split of MS Control.

#include "dsp/BandSplitter.h"

#include "Parameters.h"

#include <array>
#include <cmath>
#include <numbers>

namespace esgrove::ms_control
{
namespace
{
/// Quality factor of a second-order Butterworth stage, and of the allpass that two Linkwitz-Riley halves sum to.
constexpr double BUTTERWORTH_Q {std::numbers::sqrt2 * 0.5};
}  // namespace

/// Designs a crossover biquad with the bilinear transform and frequency prewarping, as in the RBJ cookbook.
/// The allpass has the Butterworth quality factor, so it equals the sum of the Linkwitz-Riley lowpass and highpass.
BiquadCoefficients designBiquad(const BiquadType type, const double frequency, const double sampleRate) noexcept
{
    const auto angularFrequency = 2.0 * std::numbers::pi * frequency / sampleRate;
    const auto cosine = std::cos(angularFrequency);
    const auto alpha = std::sin(angularFrequency) / (2.0 * BUTTERWORTH_Q);
    BiquadCoefficients unnormalized {.a1 = -2.0 * cosine, .a2 = 1.0 - alpha};
    switch (type) {
        case BiquadType::lowpass:
            unnormalized.b0 = (1.0 - cosine) * 0.5;
            unnormalized.b1 = 1.0 - cosine;
            unnormalized.b2 = unnormalized.b0;
            break;
        case BiquadType::highpass:
            unnormalized.b0 = (1.0 + cosine) * 0.5;
            unnormalized.b1 = -(1.0 + cosine);
            unnormalized.b2 = unnormalized.b0;
            break;
        case BiquadType::allpass:
            unnormalized.b0 = 1.0 - alpha;
            unnormalized.b1 = -2.0 * cosine;
            unnormalized.b2 = 1.0 + alpha;
            break;
    }
    const auto normalizer = 1.0 + alpha;
    return {
        .b0 = unnormalized.b0 / normalizer,
        .b1 = unnormalized.b1 / normalizer,
        .b2 = unnormalized.b2 / normalizer,
        .a1 = unnormalized.a1 / normalizer,
        .a2 = unnormalized.a2 / normalizer,
    };
}

/// Filters one sample in transposed direct form II.
double Biquad::process(const double input) noexcept
{
    const auto output = coefficients.b0 * input + state1;
    state1 = coefficients.b1 * input - coefficients.a1 * output + state2;
    state2 = coefficients.b2 * input - coefficients.a2 * output;
    return output;
}

/// Clears the filter history.
void Biquad::reset() noexcept
{
    state1 = 0.0;
    state2 = 0.0;
}

/// Replaces the coefficients and keeps the state, so a gliding crossover changes without restarting.
void Biquad::setCoefficients(const BiquadCoefficients& newCoefficients) noexcept
{
    coefficients = newCoefficients;
}

/// Filters one sample through both Butterworth stages.
double LinkwitzRileyFilter::process(const double input) noexcept
{
    return second.process(first.process(input));
}

/// Clears both stages.
void LinkwitzRileyFilter::reset() noexcept
{
    first.reset();
    second.reset();
}

/// Gives both stages the same Butterworth coefficients.
void LinkwitzRileyFilter::setCoefficients(const BiquadCoefficients& coefficients) noexcept
{
    first.setCoefficients(coefficients);
    second.setCoefficients(coefficients);
}

/// Updates every filter for the given crossover frequencies, which the caller keeps ordered.
void BandSplitter::setCrossovers(
    const std::array<float, CROSSOVER_COUNT>& frequencies,
    const double sampleRate
) noexcept
{
    const auto lowLowpass = designBiquad(BiquadType::lowpass, frequencies[0], sampleRate);
    const auto lowHighpass = designBiquad(BiquadType::highpass, frequencies[0], sampleRate);
    twoBandLow.setCoefficients(lowLowpass);
    twoBandHigh.setCoefficients(lowHighpass);
    threeBandLow.setCoefficients(lowLowpass);
    threeBandUpper.setCoefficients(lowHighpass);
    threeBandMid.setCoefficients(designBiquad(BiquadType::lowpass, frequencies[1], sampleRate));
    threeBandHigh.setCoefficients(designBiquad(BiquadType::highpass, frequencies[1], sampleRate));
    lowCompensation.setCoefficients(designBiquad(BiquadType::allpass, frequencies[1], sampleRate));
}

/// Splits one sample at the first crossover. The third band stays zero.
BandSamples BandSplitter::processTwo(const double input) noexcept
{
    return {twoBandLow.process(input), twoBandHigh.process(input), 0.0};
}

/// Splits one sample at both crossovers, with the low band passed through the second crossover's allpass.
BandSamples BandSplitter::processThree(const double input) noexcept
{
    const auto low = lowCompensation.process(threeBandLow.process(input));
    const auto upper = threeBandUpper.process(input);
    return {low, threeBandMid.process(upper), threeBandHigh.process(upper)};
}

/// Clears the two-band filters before the topology becomes audible again.
void BandSplitter::resetTwo() noexcept
{
    twoBandLow.reset();
    twoBandHigh.reset();
}

/// Clears the three-band filters before the topology becomes audible again.
void BandSplitter::resetThree() noexcept
{
    threeBandLow.reset();
    threeBandUpper.reset();
    threeBandMid.reset();
    threeBandHigh.reset();
    lowCompensation.reset();
}
}  // namespace esgrove::ms_control
