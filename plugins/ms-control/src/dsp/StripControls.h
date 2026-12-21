/// Declares the controls that both of MS Control's processing paths share:
/// StripTargets and StripValues, the StripControls glides between them,
/// and the per-sample stages that act on one stereo or Mid/Side sample:
/// the swap and polarities, the gains, Width, and recovery of one band, Pan, Delta, Listen,
/// the bypass crossfade, and the Mono fold.

#pragma once

#include "Parameters.h"
#include "shared/dsp/SmoothedGain.h"

#include <array>
#include <cstddef>

namespace esgrove::ms_control
{
/// Length of every control glide, in seconds.
constexpr double SMOOTHING_SECONDS {0.02};
/// Number of band topologies: one band, two bands, and three bands.
constexpr std::size_t TOPOLOGY_COUNT {MAX_BANDS};

/// Per-band values, from the lowest band to the highest.
using BandValues = std::array<float, MAX_BANDS>;
/// Crossover frequencies in Hz, from the lowest to the highest.
using CrossoverValues = std::array<float, CROSSOVER_COUNT>;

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
    /// Whether each band is soloed. Solos of the bands in use mute the other bands, and a single band ignores them.
    BandSolos bandSolos {};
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
    /// Whether the output is the processed signal minus the input.
    bool delta {false};
    /// Whether the final output is folded equally into both channels.
    bool mono {false};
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
    /// Weight of the input that Delta subtracts from the processed signal.
    float delta {0.0F};
    /// Weight of the processed output against the unprocessed input.
    float wet {1.0F};
    /// Weight of the Mono fold of the final output.
    float mono {0.0F};
    /// Linear Mid trim of each band.
    BandValues bandMidGains {1.0F, 1.0F, 1.0F};
    /// Linear Side trim of each band.
    BandValues bandSideGains {1.0F, 1.0F, 1.0F};
    /// Width trim of each band.
    BandValues bandWidths {1.0F, 1.0F, 1.0F};
    /// How much of each band is heard, 1 unless the solos of other bands mute it.
    BandValues bandLevels {1.0F, 1.0F, 1.0F};
    /// Weight of the one-, two-, and three-band topologies, which sum to 1.
    std::array<float, TOPOLOGY_COUNT> topologies {1.0F, 0.0F, 0.0F};
    /// Crossover frequencies in Hz.
    CrossoverValues crossovers {DEFAULT_LOW_CROSSOVER, DEFAULT_HIGH_CROSSOVER};
};

/// Mid and Side of one sample after the gains, Width, recovery, and band trims.
struct MidSideSample final {
    /// Processed Mid.
    float mid {0.0F};
    /// Processed Side.
    float side {0.0F};
};

/// The glides of every control, each moving linearly to its target over SMOOTHING_SECONDS.
/// Target changes do not allocate, and an unchanged target keeps its glide running.
class StripControls
{
public:
    StripControls();

    [[nodiscard]] StripValues currentValues() const noexcept;
    [[nodiscard]] StripValues nextValues() noexcept;

    [[nodiscard]] bool isSmoothing() const noexcept;

    void jumpToTargets() noexcept;
    void prepare(double sampleRate);
    void setTargets(const StripTargets& targets) noexcept;

private:
    template<typename Function>
    void forEachSmoother(const Function& function);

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
    /// Weight of the input that Delta subtracts.
    plugin_shared::SmoothedGain deltaSmoother;
    /// Weight of the processed output against the unprocessed input, 0 while bypassed.
    plugin_shared::SmoothedGain wetSmoother;
    /// Weight of the Mono fold.
    plugin_shared::SmoothedGain monoSmoother;

    /// Linear Mid trim of each band.
    std::array<plugin_shared::SmoothedGain, MAX_BANDS> bandMidSmoothers;
    /// Linear Side trim of each band.
    std::array<plugin_shared::SmoothedGain, MAX_BANDS> bandSideSmoothers;
    /// Width trim of each band.
    std::array<plugin_shared::SmoothedGain, MAX_BANDS> bandWidthSmoothers;
    /// How much of each band is heard.
    std::array<plugin_shared::SmoothedGain, MAX_BANDS> bandLevelSmoothers;
    /// Weight of each band topology.
    std::array<plugin_shared::SmoothedGain, TOPOLOGY_COUNT> topologySmoothers;
    /// Crossover frequencies in Hz.
    std::array<plugin_shared::SmoothedGain, CROSSOVER_COUNT> crossoverSmoothers;
};

[[nodiscard]] MidSideSample processBand(
    float mid,
    float side,
    float quadratureSide,
    float midGain,
    float sideGain,
    float width,
    float recovery
);

[[nodiscard]] bool isUnity(float value);
[[nodiscard]] bool isZero(float value);
[[nodiscard]] bool mutesBands(const StripValues& values, std::size_t bandCount);

[[nodiscard]] float bypassSample(float wet, float processed, float dry);
[[nodiscard]] float deltaSample(const StripValues& values, float processed, float reference);
[[nodiscard]] float listenSample(const StripValues& values, float signal, float mid, float side);

void applyMono(const StripValues& values, float& left, float& right);
void applyPan(const StripValues& values, float& left, float& right);
void applyPolarities(const StripValues& values, float& left, float& right);
void applySwap(const StripValues& values, float& left, float& right);
}  // namespace esgrove::ms_control
