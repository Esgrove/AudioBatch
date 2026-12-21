/// Declares the zero-latency quadrature allpass pair that both plugins' minimum-phase Recover uses:
/// two parallel IIR allpass paths whose outputs differ in phase by 90 degrees across the audio band.
/// The reference path carries Mid and the ordinary Side, and the quadrature path the Side that recovery adds to Mid,
/// so all three share one phase response and keep their magnitudes.

#pragma once

#include <array>
#include <cstddef>

namespace esgrove::plugin_shared
{
/// Most coefficients a design may use, split evenly between the reference and quadrature paths.
constexpr std::size_t MAX_QUADRATURE_COEFFICIENTS {32};
/// Most second-order allpass sections in one path.
constexpr std::size_t MAX_QUADRATURE_SECTIONS {MAX_QUADRATURE_COEFFICIENTS / 2};
/// Lowest frequency the quadrature phase bound covers, in Hz.
constexpr double QUADRATURE_LOWEST_FREQUENCY {20.0};
/// Highest frequency the quadrature phase bound covers, in Hz, unless the Nyquist limit is lower.
constexpr double QUADRATURE_HIGHEST_FREQUENCY {20'000.0};
/// Share of the sample rate that caps the covered band at high frequencies.
constexpr double QUADRATURE_HIGHEST_SHARE {0.45};
/// Largest deviation from 90 degrees that a design accepts within the covered band, in degrees.
constexpr double QUADRATURE_PHASE_TOLERANCE_DEGREES {1.0};

/// Coefficients of the two allpass paths.
/// Each coefficient c forms the section (c - z^-2) / (1 - c z^-2).
/// The quadrature path also delays its input by one sample.
/// Relative to the reference path, the quadrature path lags by 90 degrees,
/// so a cosine on the reference path appears as a sine on the quadrature path.
struct QuadratureDesign final {
    /// Section coefficients of the reference path.
    std::array<double, MAX_QUADRATURE_SECTIONS> reference {};
    /// Section coefficients of the quadrature path.
    std::array<double, MAX_QUADRATURE_SECTIONS> quadrature {};
    /// Number of used reference sections.
    std::size_t referenceSections {0};
    /// Number of used quadrature sections.
    std::size_t quadratureSections {0};
    /// Largest deviation from 90 degrees within the covered band, in degrees, as measured by the design search.
    double phaseErrorDegrees {0.0};
};

/// The state of one second-order allpass section in z^-2.
struct AllpassSectionState final {
    /// Input one sample ago.
    double input1 {0.0};
    /// Input two samples ago.
    double input2 {0.0};
    /// Output one sample ago.
    double output1 {0.0};
    /// Output two samples ago.
    double output2 {0.0};
};

/// One allpass path, processing one signal sample by sample in double precision.
/// Every method runs without allocation or locking, so it is safe on the audio thread.
class AllpassPath
{
public:
    [[nodiscard]] double process(double input) noexcept;

    [[nodiscard]] bool hasFiniteState() const noexcept;

    void configure(const std::array<double, MAX_QUADRATURE_SECTIONS>& coefficients, std::size_t sections, bool delayed);
    void reset() noexcept;

private:
    /// Section coefficients, of which the first `sectionCount` are used.
    std::array<double, MAX_QUADRATURE_SECTIONS> coefficients {};
    /// Section states, of which the first `sectionCount` are used.
    std::array<AllpassSectionState, MAX_QUADRATURE_SECTIONS> states {};
    /// Number of used sections.
    std::size_t sectionCount {0};
    /// Previous input, for the one-sample delay of the quadrature path.
    double delayedInput {0.0};
    /// Whether the path delays its input by one sample.
    bool delay {false};
};

[[nodiscard]] QuadratureDesign designQuadraturePair(double sampleRate);
}  // namespace esgrove::plugin_shared
