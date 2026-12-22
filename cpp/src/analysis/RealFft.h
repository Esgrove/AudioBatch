/// Declares RealFft, the double precision transform of the spectrogram.
/// juce::dsp::FFT only transforms single precision values,
/// whose rounding moves quiet cells beside loud tones across intensity steps differently on every platform.

#pragma once

#include <array>
#include <complex>
#include <cstddef>
#include <span>

namespace audiobatch
{
/// Transforms fixed-size blocks of real samples to their non-negative frequency bins in double precision.
/// The result is not normalized.
/// An instance holds only working memory, so it must not be shared between threads.
class RealFft
{
public:
    /// Real samples of one transform.
    static constexpr std::size_t SIZE {4096};
    /// Frequency bins from DC to Nyquist, both included.
    static constexpr std::size_t BINS {SIZE / 2 + 1};

    void transform(std::span<const double, SIZE> samples, std::span<std::complex<double>, BINS> bins) noexcept;

private:
    /// Points of the complex transform that holds two real samples in each point.
    static constexpr std::size_t POINTS {SIZE / 2};

    /// Complex points with separate parts, so that the compiler can vectorize the butterflies.
    struct Points {
        /// Real parts.
        std::array<double, POINTS> real {};
        /// Imaginary parts.
        std::array<double, POINTS> imaginary {};
    };

    /// The two buffers that the passes alternate between.
    std::array<Points, 2> work {};
};
}  // namespace audiobatch
