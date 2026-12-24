/// Declares MidSideStrip, MS Control's zero-latency minimum-phase processing of one track:
/// the L/R swap and polarity inversion, the Mid and Side gains, Width, the quadrature recovery of narrowed Side,
/// the band trims and solos of two to four Linkwitz-Riley bands, Pan with either law, the output gain,
/// Delta, the Listen selection, the bypass crossfade, and the Mono fold, each gliding over SMOOTHING_SECONDS.
/// It uses no components and no parameter tree, so tests drive it directly with targets.

#pragma once

#include "dsp/StripControls.h"
#include "Parameters.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/dsp/QuadratureAllpass.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <array>
#include <cstddef>
#include <span>

namespace esgrove::ms_control
{
/// Sample rate assumed until the host prepares the processing.
constexpr double DEFAULT_SAMPLE_RATE {48'000.0};

/// Number of signals the band topologies split: the processed Mid, the ordinary Side, and both quadrature signals,
/// and the unprocessed Mid and Side that Delta subtracts.
constexpr std::size_t SPLIT_SIGNAL_COUNT {6};

/// Number of band topologies that split the signal: two, three, and four bands.
constexpr std::size_t SPLIT_TOPOLOGY_COUNT {TOPOLOGY_COUNT - 1};

/// The splitters of one band topology, one per split signal.
using TopologySplitters = std::array<plugin_shared::LinkwitzRileySplitter, SPLIT_SIGNAL_COUNT>;

/// Band signals of one input sample, from the lowest band to the highest. Unused bands stay zero.
using BandSamples = std::array<double, plugin_shared::MAX_SPLIT_BANDS>;

/// Mid and Side of one stereo sample after the input stage, with their allpass-filtered versions.
struct FilteredSample final {
    /// Unfiltered Mid.
    float mid {0.0F};
    /// Unfiltered Side.
    float side {0.0F};
    /// Mid through the reference path.
    float referenceMid {0.0F};
    /// Side through the reference path.
    float referenceSide {0.0F};
    /// Side through the quadrature path, 90 degrees behind the reference paths.
    float quadratureSide {0.0F};
    /// Rotated Mid for recovery after a single-channel inversion.
    float quadratureMid {0.0F};
};

/// One stereo sample of the unprocessed input after the same phase networks as the processed signal,
/// which Delta subtracts.
struct DrySample final {
    /// Left channel.
    float left {0.0F};
    /// Right channel.
    float right {0.0F};
};

/// The Mid/Side processing of one track, with zero latency.
/// A neutral strip passes the input through bit for bit,
/// because every stage is skipped while its controls sit exactly at their neutral values,
/// and every control glides from the first sample of the block that changed it,
/// so the output does not depend on how the host splits its blocks.
/// Target changes do not allocate, and processing neither allocates nor locks.
class MidSideStrip
{
public:
    MidSideStrip();

    [[nodiscard]] bool isSettledNeutral() const noexcept;

    void prepare(double sampleRate);
    void process(juce::AudioBuffer<float>& buffer, int inputChannels) noexcept;
    void reset() noexcept;
    void setSlope(plugin_shared::CrossoverSlope newSlope) noexcept;
    void setTargets(const StripTargets& targets) noexcept;

private:
    [[nodiscard]] DrySample alignDry(
        const StripValues& values,
        const FilteredSample& dry,
        float left,
        float right
    ) noexcept;
    [[nodiscard]] FilteredSample filter(float left, float right) noexcept;
    [[nodiscard]] FilteredSample filterDry(float left, float right) noexcept;
    [[nodiscard]] MidSideSample processBands(const StripValues& values, const FilteredSample& filtered) noexcept;
    [[nodiscard]] bool hasFiniteFilters() const noexcept;
    [[nodiscard]] float alignMonoDry(const StripValues& values, float sample) noexcept;
    [[nodiscard]] float processMonoBands(const StripValues& values, float sample) noexcept;

    void advanceFilters(std::span<const float> left, std::span<const float> right) noexcept;
    void clearFilters() noexcept;
    void designCrossovers(const CrossoverValues& crossovers) noexcept;
    void prepareBands(const StripValues& values) noexcept;
    void processMono(std::span<float> samples) noexcept;
    void processStereo(std::span<float> left, std::span<float> right) noexcept;

    /// Glides of every control.
    StripControls controls;

    /// Reference allpass path of Mid, which runs on every stereo sample, so engaging recovery needs no warmup.
    plugin_shared::AllpassPath referenceMid;
    /// Reference allpass path of the ordinary Side.
    plugin_shared::AllpassPath referenceSide;
    /// Quadrature allpass path of the Side that recovery adds to Mid.
    plugin_shared::AllpassPath quadratureSide;
    /// Matched quadrature path for Mid.
    plugin_shared::AllpassPath quadratureMid;
    /// Reference allpass path of the unprocessed Mid, which Delta subtracts.
    plugin_shared::AllpassPath dryReferenceMid;
    /// Reference allpass path of the unprocessed Side.
    plugin_shared::AllpassPath dryReferenceSide;

    /// Splits of the processed Mid, Side, and quadrature Side, and the unprocessed Mid and Side,
    /// into two, three, and four bands. The Mid splits also split a mono to mono signal.
    std::array<TopologySplitters, SPLIT_TOPOLOGY_COUNT> bandSplitters;
    /// Coefficients that the splitters of each of those topologies share:
    /// the lowest crossovers, one fewer than its bands.
    std::array<plugin_shared::SplitCoefficients, SPLIT_TOPOLOGY_COUNT> bandCoefficients;
    /// Slope of the crossovers.
    plugin_shared::CrossoverSlope slope {plugin_shared::CrossoverSlope::decibels24};

    /// Crossover frequencies the splitters were last designed for.
    CrossoverValues designedCrossovers {DEFAULT_CROSSOVERS};
    /// Sample rate the strip is prepared for.
    double preparedSampleRate {DEFAULT_SAMPLE_RATE};
    /// Whether each topology was audible on the previous sample, so a multi-band one is cleared when it returns.
    std::array<bool, TOPOLOGY_COUNT> audibleTopologies {true};
};
}  // namespace esgrove::ms_control
