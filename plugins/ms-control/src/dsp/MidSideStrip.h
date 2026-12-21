/// Declares MidSideStrip, MS Control's zero-latency processing of one track:
/// the L/R swap and polarity inversion, the Mid and Side gains, Width, the quadrature recovery of narrowed Side,
/// the band trims of two or three Linkwitz-Riley bands, Pan with either law, the Listen selection,
/// the output gain, and the bypass crossfade, each gliding over SMOOTHING_SECONDS.
/// It uses no components and no parameter tree, so tests drive it directly with targets.

#pragma once

#include "Parameters.h"
#include "shared/dsp/LinkwitzRileySplitter.h"
#include "shared/dsp/QuadratureAllpass.h"
#include "shared/dsp/SmoothedGain.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <array>
#include <cstddef>
#include <span>

namespace esgrove::ms_control
{
/// Length of every control glide, in seconds.
constexpr double SMOOTHING_SECONDS {0.02};
/// Number of band topologies: one band, two bands, and three bands.
constexpr std::size_t TOPOLOGY_COUNT {MAX_BANDS};
/// Number of signals the band topologies split: the processed Mid, the ordinary Side, and the quadrature Side,
/// and the unprocessed Mid and Side that Delta subtracts.
constexpr std::size_t SPLIT_SIGNAL_COUNT {5};

/// Per-band values, from the lowest band to the highest.
using BandValues = std::array<float, MAX_BANDS>;
/// Crossover frequencies in Hz, from the lowest to the highest.
using CrossoverValues = std::array<float, CROSSOVER_COUNT>;
/// Band signals of one input sample, from the lowest band to the highest. Unused bands stay zero.
using BandSamples = std::array<double, plugin_shared::MAX_SPLIT_BANDS>;

/// The targets of every control of the strip, in the linear units the processing applies.
struct StripTargets final {
    /// Linear Mid gain, where 0 turns Mid off.
    float midGain {1.0F};
    /// Linear Side gain, where 0 turns Side off.
    float sideGain {1.0F};
    /// Side scale after the Side gain, from 0 for mono to 2.
    float width {1.0F};
    /// Linear recovery amount from 0 to 2, which adds the quadrature Side that Width below 1 removes to Mid.
    float recovery {0.0F};
    /// Pan from -1 for fully left through 0 for the centre to 1 for fully right.
    float pan {0.0F};
    /// Linear output gain.
    float outputGain {1.0F};
    /// Ordered crossover frequencies in Hz.
    CrossoverValues crossovers {DEFAULT_LOW_CROSSOVER, DEFAULT_HIGH_CROSSOVER};
    /// Linear Mid trim of each band, which only acts with more than one band.
    BandValues bandMidGains {1.0F, 1.0F, 1.0F};
    /// Linear Side trim of each band.
    BandValues bandSideGains {1.0F, 1.0F, 1.0F};
    /// Width trim of each band, which multiplies the global Width.
    BandValues bandWidths {1.0F, 1.0F, 1.0F};
    /// Number of bands, from 1 to MAX_BANDS.
    int bandCount {1};
    /// How Pan moves the signal.
    PanLaw panLaw {PanLaw::transfer};
    /// What the output carries.
    Listen listen {Listen::stereo};
    /// Whether the input channels trade places before everything else.
    bool swap {false};
    /// Whether the left input channel is inverted after the swap.
    bool invertLeft {false};
    /// Whether the right input channel is inverted after the swap.
    bool invertRight {false};
    /// Whether the output is the unprocessed input.
    bool bypassed {false};
};

/// The current value of every glide for one sample, in the units StripTargets uses.
/// Switches are weights between 0 and 1, and the polarities glide between 1 and -1.
struct StripValues final {
    /// Weight of the swapped channels.
    float swap {0.0F};
    /// Polarity of the left channel after the swap.
    float leftPolarity {1.0F};
    /// Polarity of the right channel after the swap.
    float rightPolarity {1.0F};
    /// Linear Mid gain.
    float midGain {1.0F};
    /// Linear Side gain.
    float sideGain {1.0F};
    /// Side scale after the Side gain.
    float width {1.0F};
    /// Linear recovery amount.
    float recovery {0.0F};
    /// Weight of the allpass-filtered Mid and Side against the unfiltered ones, 1 while recovery is engaged.
    float allpass {0.0F};
    /// Pan from -1 to 1.
    float pan {0.0F};
    /// Weight of the transferring pan law against the Balance law.
    float transfer {1.0F};
    /// Linear output gain.
    float outputGain {1.0F};
    /// Weight of the processed stereo signal in the output.
    float stereo {1.0F};
    /// Weight of the processed Mid on both output channels.
    float mid {0.0F};
    /// Weight of the processed Side on both output channels.
    float side {0.0F};
    /// Weight of the processed signal minus the input.
    float delta {0.0F};
    /// Weight of the processed output against the unprocessed input.
    float wet {1.0F};
    /// Linear Mid trim of each band.
    BandValues bandMidGains {1.0F, 1.0F, 1.0F};
    /// Linear Side trim of each band.
    BandValues bandSideGains {1.0F, 1.0F, 1.0F};
    /// Width trim of each band.
    BandValues bandWidths {1.0F, 1.0F, 1.0F};
    /// Weight of the one-, two-, and three-band topologies, which sum to 1.
    std::array<float, TOPOLOGY_COUNT> topologies {1.0F, 0.0F, 0.0F};
    /// Crossover frequencies in Hz.
    CrossoverValues crossovers {DEFAULT_LOW_CROSSOVER, DEFAULT_HIGH_CROSSOVER};
};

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
};

/// One stereo sample of the unprocessed input after the same phase networks as the processed signal,
/// which Listen Delta subtracts.
struct DrySample final {
    /// Left channel.
    float left {0.0F};
    /// Right channel.
    float right {0.0F};
};

/// Mid and Side of one sample after the gains, Width, recovery, and band trims.
struct MidSideSample final {
    /// Processed Mid.
    float mid {0.0F};
    /// Processed Side.
    float side {0.0F};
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
    [[nodiscard]] StripValues currentValues() const noexcept;
    [[nodiscard]] StripValues nextValues() noexcept;

    [[nodiscard]] bool isSmoothing() const noexcept;

    [[nodiscard]] float alignMonoDry(const StripValues& values, float sample) noexcept;
    [[nodiscard]] float processMonoBands(const StripValues& values, float sample) noexcept;

    template<typename Function>
    void forEachSmoother(const Function& function);

    void advanceFilters(std::span<const float> left, std::span<const float> right) noexcept;
    void designCrossovers(const CrossoverValues& crossovers) noexcept;
    void prepareBands(const StripValues& values) noexcept;
    void processMono(std::span<float> samples) noexcept;
    void processStereo(std::span<float> left, std::span<float> right) noexcept;

    /// Weight of the swapped channels.
    plugin_shared::SmoothedGain swapSmoother;
    /// Polarity of the left channel after the swap.
    plugin_shared::SmoothedGain leftPolaritySmoother;
    /// Polarity of the right channel after the swap.
    plugin_shared::SmoothedGain rightPolaritySmoother;

    /// Linear Mid gain.
    plugin_shared::SmoothedGain midGainSmoother;
    /// Linear Side gain.
    plugin_shared::SmoothedGain sideGainSmoother;
    /// Side scale after the Side gain.
    plugin_shared::SmoothedGain widthSmoother;
    /// Linear recovery amount.
    plugin_shared::SmoothedGain recoverySmoother;
    /// Weight of the allpass-filtered Mid and Side.
    plugin_shared::SmoothedGain allpassSmoother;
    /// Pan from -1 to 1.
    plugin_shared::SmoothedGain panSmoother;
    /// Weight of the transferring pan law against the Balance law.
    plugin_shared::SmoothedGain transferSmoother;

    /// Linear output gain.
    plugin_shared::SmoothedGain outputGainSmoother;
    /// Weight of Listen Stereo.
    plugin_shared::SmoothedGain stereoSmoother;
    /// Weight of Listen Mid.
    plugin_shared::SmoothedGain midListenSmoother;
    /// Weight of Listen Side.
    plugin_shared::SmoothedGain sideListenSmoother;
    /// Weight of Listen Delta.
    plugin_shared::SmoothedGain deltaSmoother;
    /// Weight of the processed output against the unprocessed input, 0 while bypassed.
    plugin_shared::SmoothedGain wetSmoother;

    /// Linear Mid trim of each band.
    std::array<plugin_shared::SmoothedGain, MAX_BANDS> bandMidSmoothers;
    /// Linear Side trim of each band.
    std::array<plugin_shared::SmoothedGain, MAX_BANDS> bandSideSmoothers;
    /// Width trim of each band.
    std::array<plugin_shared::SmoothedGain, MAX_BANDS> bandWidthSmoothers;
    /// Weight of each band topology.
    std::array<plugin_shared::SmoothedGain, TOPOLOGY_COUNT> topologySmoothers;
    /// Crossover frequencies in Hz.
    std::array<plugin_shared::SmoothedGain, CROSSOVER_COUNT> crossoverSmoothers;

    /// Reference allpass path of Mid, which runs on every stereo sample, so engaging recovery needs no warmup.
    plugin_shared::AllpassPath referenceMid;
    /// Reference allpass path of the ordinary Side.
    plugin_shared::AllpassPath referenceSide;
    /// Quadrature allpass path of the Side that recovery adds to Mid.
    plugin_shared::AllpassPath quadratureSide;
    /// Reference allpass path of the unprocessed Mid, which Delta subtracts.
    plugin_shared::AllpassPath dryReferenceMid;
    /// Reference allpass path of the unprocessed Side.
    plugin_shared::AllpassPath dryReferenceSide;

    /// Two-band splits of the processed Mid, Side, and quadrature Side, and the unprocessed Mid and Side.
    /// The Mid splits also split a mono to mono signal.
    std::array<plugin_shared::LinkwitzRileySplitter, SPLIT_SIGNAL_COUNT> twoBandSplitters;
    /// Three-band splits of the processed Mid, Side, and quadrature Side, and the unprocessed Mid and Side.
    std::array<plugin_shared::LinkwitzRileySplitter, SPLIT_SIGNAL_COUNT> threeBandSplitters;
    /// Coefficients of the first crossover, which every two-band splitter shares.
    plugin_shared::SplitCoefficients twoBandCoefficients;
    /// Coefficients of both crossovers, which every three-band splitter shares.
    plugin_shared::SplitCoefficients threeBandCoefficients;
    /// Slope of the crossovers.
    plugin_shared::CrossoverSlope slope {plugin_shared::CrossoverSlope::decibels24};

    /// Crossover frequencies the splitters were last designed for.
    CrossoverValues designedCrossovers {DEFAULT_LOW_CROSSOVER, DEFAULT_HIGH_CROSSOVER};
    /// Sample rate the strip is prepared for.
    double preparedSampleRate {48'000.0};
    /// Whether each topology was audible on the previous sample, so a multi-band one is cleared when it returns.
    std::array<bool, TOPOLOGY_COUNT> audibleTopologies {true, false, false};
};
}  // namespace esgrove::ms_control
