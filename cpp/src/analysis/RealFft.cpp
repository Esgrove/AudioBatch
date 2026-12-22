/// Real transform through a half-size complex Stockham FFT, which needs no bit reversal pass.
/// It uses only additions and multiplications of tabulated twiddles, without platform libraries.

#include "analysis/RealFft.h"

#include <array>
#include <cmath>
#include <complex>
#include <cstddef>
#include <numbers>
#include <span>
#include <utility>

namespace audiobatch
{
namespace
{
constexpr std::size_t HALF_SIZE {RealFft::SIZE / 2};

/// Unit circle points exp(-2 * pi * i * k / RealFft::SIZE) for k in [0, HALF_SIZE).
struct TwiddleTable {
    TwiddleTable();

    /// Cosines of the negative angles.
    std::array<double, HALF_SIZE> real {};
    /// Sines of the negative angles.
    std::array<double, HALF_SIZE> imaginary {};
};

/// Calculates every twiddle directly from its angle, so that no rounding accumulates.
TwiddleTable::TwiddleTable()
{
    for (std::size_t index = 0; index < HALF_SIZE; ++index) {
        const auto angle = -2.0 * std::numbers::pi * static_cast<double>(index) / static_cast<double>(RealFft::SIZE);
        real[index] = std::cos(angle);
        imaginary[index] = std::sin(angle);
    }
}

/// Initializes the immutable table once, safely across concurrent decoding workers.
const TwiddleTable& twiddleTable()
{
    static const TwiddleTable TABLE;
    return TABLE;
}
}  // namespace

/// Packs even samples as real and odd samples as imaginary parts, transforms them,
/// and separates the spectra of the even and odd samples to combine them into the real spectrum.
void RealFft::transform(
    const std::span<const double, SIZE> samples,
    const std::span<std::complex<double>, BINS> bins
) noexcept
{
    const auto& twiddles = twiddleTable();
    auto* source = &work.front();
    auto* destination = &work.back();
    for (std::size_t point = 0; point < POINTS; ++point) {
        source->real[point] = samples[2 * point];
        source->imaginary[point] = samples[2 * point + 1];
    }

    // Each pass halves the block length and doubles the count of interleaved blocks.
    for (std::size_t stride = 1; stride < POINTS; stride *= 2) {
        const auto butterflies = POINTS / (2 * stride);
        for (std::size_t butterfly = 0; butterfly < butterflies; ++butterfly) {
            const auto twiddleReal = twiddles.real[2 * butterfly * stride];
            const auto twiddleImaginary = twiddles.imaginary[2 * butterfly * stride];
            const auto realIn = std::span(std::as_const(source->real)).subspan(butterfly * stride);
            const auto imaginaryIn = std::span(std::as_const(source->imaginary)).subspan(butterfly * stride);
            const auto realOut = std::span(destination->real).subspan(2 * butterfly * stride);
            const auto imaginaryOut = std::span(destination->imaginary).subspan(2 * butterfly * stride);
            for (std::size_t index = 0; index < stride; ++index) {
                const auto firstReal = realIn[index];
                const auto firstImaginary = imaginaryIn[index];
                const auto secondReal = realIn[index + POINTS / 2];
                const auto secondImaginary = imaginaryIn[index + POINTS / 2];
                const auto differenceReal = firstReal - secondReal;
                const auto differenceImaginary = firstImaginary - secondImaginary;
                realOut[index] = firstReal + secondReal;
                imaginaryOut[index] = firstImaginary + secondImaginary;
                realOut[index + stride] = differenceReal * twiddleReal - differenceImaginary * twiddleImaginary;
                imaginaryOut[index + stride] = differenceReal * twiddleImaginary + differenceImaginary * twiddleReal;
            }
        }
        std::swap(source, destination);
    }

    // DC and Nyquist are the sum and difference of the even and odd sample sums, with no imaginary part.
    bins[0] = {source->real[0] + source->imaginary[0], 0.0};
    bins[POINTS] = {source->real[0] - source->imaginary[0], 0.0};
    for (std::size_t bin = 1; bin < POINTS; ++bin) {
        const auto mirrored = POINTS - bin;
        const auto evenReal = 0.5 * (source->real[bin] + source->real[mirrored]);
        const auto evenImaginary = 0.5 * (source->imaginary[bin] - source->imaginary[mirrored]);
        const auto oddReal = 0.5 * (source->imaginary[bin] + source->imaginary[mirrored]);
        const auto oddImaginary = 0.5 * (source->real[mirrored] - source->real[bin]);
        bins[bin] = {
            evenReal + oddReal * twiddles.real[bin] - oddImaginary * twiddles.imaginary[bin],
            evenImaginary + oddReal * twiddles.imaginary[bin] + oddImaginary * twiddles.real[bin],
        };
    }
}
}  // namespace audiobatch
