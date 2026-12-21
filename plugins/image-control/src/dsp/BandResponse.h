/// Declares BandResponseModel, which evaluates the magnitudes the four bands really have at a frequency,
/// so the editor draws what the crossovers do rather than their ideal targets.
/// The linear-phase kernels are modelled as their target smoothed by the main lobe of the window's spectrum,
/// which matters below about 100 Hz, where the kernel cannot resolve a one-octave transition.

#pragma once

#include "Parameters.h"
#include "shared/dsp/CrossoverDesign.h"

#include <array>
#include <vector>

namespace esgrove::image_control
{
/// Band magnitudes at one frequency, from the lowest band to the highest.
using BandMagnitudes = std::array<double, BAND_COUNT>;

/// What the realized band responses depend on besides the crossovers.
struct BandResponseSettings final {
    /// Sample rate the crossovers are designed for, in Hz.
    double sampleRate {plugin_shared::REFERENCE_SAMPLE_RATE};
};

/// Evaluates realized band magnitudes for one sample rate.
/// Configuring it builds the window lobe table, so evaluation needs only target lookups.
/// Runs on the message thread or in tests, never on the audio thread.
class BandResponseModel
{
public:
    [[nodiscard]] BandMagnitudes magnitudes(double frequency, const Crossovers& crossovers) const;
    [[nodiscard]] const BandResponseSettings& getSettings() const noexcept;
    [[nodiscard]] double lowpassMagnitude(double frequency, double crossover) const;

    void configure(const BandResponseSettings& newSettings);

private:
    /// Settings the lobe table was built for.
    BandResponseSettings settings;
    /// Frequency offsets of the lobe samples, in Hz, symmetric around zero.
    std::vector<double> lobeOffsets;
    /// Window spectrum weights of the lobe samples, normalized to sum to one.
    std::vector<double> lobeWeights;
    /// Half width of the lobe, in Hz.
    double lobeHalfWidth {0.0};
};
}  // namespace esgrove::image_control
