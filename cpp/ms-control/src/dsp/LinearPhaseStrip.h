/// Declares LinearPhaseStrip, MS Control's linear-phase processing of one track.
/// The swap and polarities act on the input, which the shared LinearPhaseBank delays and splits,
/// and the gains, Width, recovery, band trims and solos, Pan, the output gain, Delta, Listen, bypass,
/// and the Mono fold act on its aligned output, each gliding over SMOOTHING_SECONDS.
/// It uses no components and no parameter tree, so tests drive it directly with targets.

#pragma once

#include "dsp/StripControls.h"
#include "plugin-shared/dsp/CrossoverDesign.h"
#include "plugin-shared/dsp/LinearPhaseBank.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <cstddef>
#include <span>

namespace esgrove::ms_control
{
/// The linear-phase Mid/Side processing of one track, with the latency of the shared bank,
/// its kernel half length plus one partition.
/// Every band of two to four is the difference of neighbouring linear-phase lowpasses,
/// so the bands sum to the delayed input whatever their crossovers,
/// and recovery adds the bank's quadrature Side, so Mid and Side never pass an allpass.
/// The input enters the current partition while the output comes from the previous one,
/// and the controls apply per output sample, so a glide starts at the first sample of the block that changed it,
/// whatever the host block size.
/// The bank computes the band filters of a partition only once a control needs them,
/// so a neutral strip, or one without band trims, solos, or recovery, only delays the input.
/// Neutral settings give the input delayed by the latency, bit for bit, for every band count.
/// Preparation allocates every buffer and starts the bank's design thread,
/// and processing allocates only while the host renders offline and the crossovers change.
class LinearPhaseStrip
{
public:
    LinearPhaseStrip() = default;

    ~LinearPhaseStrip() = default;

    LinearPhaseStrip(const LinearPhaseStrip&) = delete;
    LinearPhaseStrip(LinearPhaseStrip&&) = delete;
    LinearPhaseStrip& operator=(const LinearPhaseStrip&) = delete;
    LinearPhaseStrip& operator=(LinearPhaseStrip&&) = delete;

    [[nodiscard]] plugin_shared::BankCrossovers getActiveCrossovers() const;
    [[nodiscard]] double getTailLengthSeconds() const noexcept;

    [[nodiscard]] int getLatencySamples() const noexcept;

    void followCrossovers();
    void prepare(double sampleRate, int channels);
    void process(juce::AudioBuffer<float>& buffer, int inputChannels);
    void release();
    void reset() noexcept;
    void setNonRealtime(bool nonRealtime) noexcept;
    void setTargets(const StripTargets& targets) noexcept;

private:
    [[nodiscard]] MidSideSample processBands(
        const StripValues& values,
        float mid,
        float side,
        float quadratureSide,
        std::size_t index
    ) const noexcept;

    [[nodiscard]] MidSideSample mutedBands(
        const StripValues& values,
        float mid,
        float side,
        std::size_t index
    ) const noexcept;

    [[nodiscard]] float processMonoBands(const StripValues& values, float mid, std::size_t index) const noexcept;

    void advancePartition();
    [[nodiscard]] bool prepareSignals(const StripValues& values, bool stereo);
    void processMono(std::span<float> samples);
    void processStereo(std::span<float> left, std::span<float> right);

    /// Glides of every control.
    StripControls controls;
    /// The linear-phase crossovers of every band topology, which splits with the lowest ones, one fewer than its bands.
    plugin_shared::LinearPhaseBank bank;
    /// The bank's filter outputs for the partition being read out.
    plugin_shared::BandSignals signals;

    /// The input of the current partition after the swap and polarities, which the bank splits.
    juce::AudioBuffer<float> inputPartition;
    /// The unprocessed input of the current partition, which bypass and Delta play once delayed.
    juce::AudioBuffer<float> rawPartition;
    /// The bank's delayed input of the partition being read out.
    juce::AudioBuffer<float> delayedPartition;
    /// The unprocessed input of the partition being read out, delayed as the bank delays its input.
    juce::AudioBuffer<float> dryPartition;
    /// Ring per channel that delays the unprocessed input by the bank's kernel half length.
    juce::AudioBuffer<float> dryRing;
    /// The swap weight and the left and right polarity of each sample of the current partition,
    /// which turn the bands that the solos mute back into bands of the unprocessed input for Delta.
    juce::AudioBuffer<float> stagePartition;
    /// The input stage values of the partition being read out, delayed like the unprocessed input.
    juce::AudioBuffer<float> delayedStagePartition;
    /// Ring per input stage value that delays it by the bank's kernel half length.
    juce::AudioBuffer<float> stageRing;

    /// Crossovers last requested, which the bank receives at the next partition boundary.
    CrossoverValues requestedCrossovers {DEFAULT_CROSSOVERS};

    /// Sample rate the strip was prepared for.
    double sampleRate {plugin_shared::REFERENCE_SAMPLE_RATE};
    /// Whether the host renders offline, so the bank designs new kernels on the audio thread.
    bool offline {false};
    /// Whether the lowpasses of the partition being read out are computed.
    bool lowpassesReady {false};
    /// Whether the current partition already has quadrature Mid for inverted bands.
    bool quadratureMidReady {false};
    /// Whether the quadrature Side outputs of the partition being read out are computed.
    bool quadratureReady {false};
    /// Number of channels the strip was prepared for, one or two.
    int channelCount {2};
    /// Position of the next unprocessed sample in the dry ring.
    int dryPosition {0};
    /// Position in the current input partition and in the partition being read out.
    int position {0};
};
}  // namespace esgrove::ms_control
