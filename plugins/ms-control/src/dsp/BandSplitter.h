/// Declares MS Control's zero-latency band split:
/// fourth-order Linkwitz-Riley crossovers built from cascaded Butterworth biquads.
/// Two bands sum to one second-order allpass. Three bands add allpass compensation to the low band,
/// so all three sum to the same cascade of two allpasses.

#pragma once

#include "Parameters.h"

#include <array>
#include <cstdint>

namespace esgrove::ms_control
{
/// One normalized biquad: y = b0 x + b1 x[n-1] + b2 x[n-2] - a1 y[n-1] - a2 y[n-2].
struct BiquadCoefficients final {
    /// Feedforward coefficient of the current input.
    double b0 {1.0};
    /// Feedforward coefficient of the previous input.
    double b1 {0.0};
    /// Feedforward coefficient of the input two samples ago.
    double b2 {0.0};
    /// Feedback coefficient of the previous output.
    double a1 {0.0};
    /// Feedback coefficient of the output two samples ago.
    double a2 {0.0};
};

/// Response type of a crossover biquad.
enum class BiquadType : std::uint8_t {
    lowpass,
    highpass,
    allpass,
};

/// A transposed direct form II biquad in double precision.
/// Every method runs without allocation or locking, so it is safe on the audio thread.
class Biquad
{
public:
    [[nodiscard]] double process(double input) noexcept;

    void reset() noexcept;
    void setCoefficients(const BiquadCoefficients& newCoefficients) noexcept;

private:
    /// Current coefficients.
    BiquadCoefficients coefficients;
    /// First state variable.
    double state1 {0.0};
    /// Second state variable.
    double state2 {0.0};
};

/// A fourth-order Linkwitz-Riley lowpass or highpass, as two identical Butterworth biquads.
class LinkwitzRileyFilter
{
public:
    [[nodiscard]] double process(double input) noexcept;

    void reset() noexcept;
    void setCoefficients(const BiquadCoefficients& coefficients) noexcept;

private:
    /// First Butterworth stage.
    Biquad first;
    /// Second Butterworth stage.
    Biquad second;
};

/// Band signals of one input sample, from the lowest band to the highest. Unused bands stay zero.
using BandSamples = std::array<double, MAX_BANDS>;

/// Splits one signal into two or three Linkwitz-Riley bands.
/// The two- and three-band topologies keep separate filter states, so a topology change can crossfade between them.
class BandSplitter
{
public:
    [[nodiscard]] BandSamples processThree(double input) noexcept;
    [[nodiscard]] BandSamples processTwo(double input) noexcept;

    void resetThree() noexcept;
    void resetTwo() noexcept;
    void setCrossovers(const std::array<float, CROSSOVER_COUNT>& frequencies, double sampleRate) noexcept;

private:
    /// Two-band lowpass at the first crossover.
    LinkwitzRileyFilter twoBandLow;
    /// Two-band highpass at the first crossover.
    LinkwitzRileyFilter twoBandHigh;
    /// Three-band lowpass at the first crossover.
    LinkwitzRileyFilter threeBandLow;
    /// Three-band highpass at the first crossover.
    LinkwitzRileyFilter threeBandUpper;
    /// Three-band lowpass at the second crossover, applied to the upper part.
    LinkwitzRileyFilter threeBandMid;
    /// Three-band highpass at the second crossover, applied to the upper part.
    LinkwitzRileyFilter threeBandHigh;
    /// Allpass at the second crossover that aligns the low band's phase with the upper bands.
    Biquad lowCompensation;
};

[[nodiscard]] BiquadCoefficients designBiquad(BiquadType type, double frequency, double sampleRate) noexcept;
}  // namespace esgrove::ms_control
