/// Declares MinimumPhaseSplit, the zero-latency band split of ImageControl's minimum-phase mode.
/// It splits Mid, Side, and both quadrature signals with the shared Linkwitz-Riley splitters
/// and writes the same BandSignals as the linear-phase bank, so the imager mixes either mode the same way.

#pragma once

#include "Parameters.h"
#include "plugin-shared/dsp/LinearPhaseBank.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/dsp/QuadratureAllpass.h"
#include "plugin-shared/dsp/SmoothedGain.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <array>
#include <cstddef>

namespace esgrove::image_control
{
/// Number of signals the split filters: Mid, the ordinary Side, and both quadrature signals.
constexpr std::size_t MINIMUM_PHASE_SIGNAL_COUNT {4};

/// Minimum-phase band split of a mono or stereo signal with three Linkwitz-Riley crossovers.
/// For each signal it writes the cumulative sums of its bands as the lowpasses of BandSignals,
/// and the sum of every band as the reference, so the imager's band differences give the Linkwitz-Riley bands
/// and neutral bands sum to the reference, the input through the crossovers' allpasses.
///
/// While recovery is engaged, Mid and the ordinary Side pass the reference path of the quadrature allpass pair,
/// so the quadrature Side that recovery adds stays 90 degrees from them.
/// Engaging and releasing it crossfades between the direct and the allpass-filtered signals over the glide time.
/// The crossovers glide over the glide time, and the coefficients follow them sample by sample.
/// Every filter runs on every sample, so engaging recovery or soloing a band needs no warmup.
/// Preparation runs off the audio thread. Processing and target changes never allocate or lock.
class MinimumPhaseSplit
{
public:
    void prepare(double newSampleRate, const Crossovers& crossovers, plugin_shared::CrossoverSlope newSlope);
    void process(
        const juce::AudioBuffer<float>& input,
        int channels,
        std::size_t length,
        plugin_shared::BandSignals& signals,
        juce::AudioBuffer<float>& reference
    ) noexcept;
    void reset() noexcept;
    void setCrossovers(const Crossovers& crossovers) noexcept;
    void setRecovering(bool recovering) noexcept;
    void setSlope(plugin_shared::CrossoverSlope newSlope) noexcept;

private:
    void clearFilters() noexcept;
    void design(const Crossovers& crossovers) noexcept;

    /// Reference allpass path of Mid, used while recovery is engaged.
    plugin_shared::AllpassPath referenceMid;
    /// Reference allpass path of the ordinary Side.
    plugin_shared::AllpassPath referenceSide;
    /// Quadrature allpass path of the Side that recovery adds to Mid.
    plugin_shared::AllpassPath quadratureSide;
    /// Matched quadrature path for Mid.
    plugin_shared::AllpassPath quadratureMid;
    /// Coefficients of the three crossovers, which every splitter shares.
    plugin_shared::SplitCoefficients coefficients;
    /// Weight of the allpass-filtered Mid and Side against the direct ones, 1 while recovery is engaged.
    plugin_shared::SmoothedGain allpassSmoother;

    /// Splitters of Mid, the ordinary Side, and both quadrature signals.
    std::array<plugin_shared::LinkwitzRileySplitter, MINIMUM_PHASE_SIGNAL_COUNT> splitters;
    /// Glides of the crossover frequencies in Hz.
    std::array<plugin_shared::SmoothedGain, CROSSOVER_COUNT> crossoverSmoothers;
    /// Crossover frequencies the coefficients were last designed for.
    Crossovers designedCrossovers {DEFAULT_CROSSOVERS};

    /// Slope of the crossovers.
    plugin_shared::CrossoverSlope slope {plugin_shared::CrossoverSlope::decibels24};
    /// Sample rate the split is prepared for.
    double sampleRate {plugin_shared::REFERENCE_SAMPLE_RATE};
};
}  // namespace esgrove::image_control
