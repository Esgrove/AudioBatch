/// Declares MultibandImager, the audio processing of ImageControl.
/// The imager splits stereo into Mid/Side and four linear-phase bands, then applies source trims and Width/Recover.
/// It reconstructs and pans each band before summing.
/// The bands telescope to the delayed input algebraically.
/// Exact neutral settings copy that delayed input rather than summing rounded filter outputs.

#pragma once

#include "dsp/BandCorrelation.h"
#include "dsp/MinimumPhaseSplit.h"
#include "Parameters.h"
#include "shared/dsp/LinearPhaseBank.h"
#include "shared/dsp/LinkwitzRileySplitter.h"
#include "shared/dsp/SmoothedGain.h"

#include <juce_audio_basics/juce_audio_basics.h>
#include <juce_core/juce_core.h>

#include <array>
#include <cstddef>
#include <cstdint>
#include <vector>

namespace esgrove::image_control
{
/// Samples per convolution partition of the linear-phase bank, which adds to the latency.
constexpr int PARTITION_SIZE {plugin_shared::PARTITION_SIZE};
/// Time the output fades out, and the newly selected path fades in, when the phase mode or the slope changes.
constexpr double PHASE_SWITCH_FADE_SECONDS {0.01};

/// Stage of a change of the phase mode or the slope.
enum class PhaseSwitchStage : std::uint8_t { steady, fadingOut, fadingIn };

/// Multiband mid/side processing with linear-phase crossovers.
///
/// Mid and side each go through three lowpass kernels.
/// The bands are the lowest lowpass, the differences between neighbouring lowpasses,
/// and the delayed signal minus the highest lowpass, so they sum to the delayed signal whatever the kernels are.
/// The mid and side of each band are scaled by source gains, then Width independently scales Side.
/// Optional Recover mixes a quadrature version of the narrowed Side into Mid before reconstruction.
/// Direct finite FIR recovery shares raw Side history and crossover delay, without changing normal Mid phase.
/// Each band is then panned, after its gains, so a band narrowed to mono can still be moved to one side.
/// The pan moves the band toward one channel without discarding the other:
/// panning right by p scales left by 1 - p and adds p times left to right, and panning left mirrors that.
/// The bands are summed back and scaled by the output gain.
/// Solos mute the bands that are not soloed, unless no band or every band is soloed.
///
/// The latency is the kernel half length plus one partition.
/// While every audible gain and Width satisfies settled unity, every audible pan is centred, and no band is muted,
/// the output is the input delayed by the latency, bit for bit. Mono ignores Side, Width, Recover, and Pan.
/// In delta mode the delayed input is subtracted from the output, so it carries only what the processing changed,
/// and neutral settings give exact silence.
/// With solos, delta subtracts only the soloed bands of the delayed input.
///
/// Preparation, release, and destruction require stopped callbacks and may run on host lifecycle threads.
/// Control setters and process run on the audio thread, or during stopped preparation/reset,
/// and never allocate during real-time playback.
/// During non-real-time rendering the audio thread designs kernels itself and the design thread stands by,
/// so the output never depends on thread timing.
class MultibandImager
{
public:
    MultibandImager();

    ~MultibandImager();

    MultibandImager(const MultibandImager&) = delete;
    MultibandImager(MultibandImager&&) = delete;
    MultibandImager& operator=(const MultibandImager&) = delete;
    MultibandImager& operator=(MultibandImager&&) = delete;

    [[nodiscard]] BandCorrelations getBandCorrelations() const noexcept;
    [[nodiscard]] Crossovers getActiveCrossovers() const;
    [[nodiscard]] MeasuredWidths getMeasuredWidths() const noexcept;
    [[nodiscard]] plugin_shared::StereoReading getFullBandReading() const noexcept;

    [[nodiscard]] plugin_shared::PhaseMode getPhaseMode() const noexcept;

    [[nodiscard]] double getTailLengthSeconds() const noexcept;
    [[nodiscard]] double getTailLengthSeconds(plugin_shared::PhaseMode mode) const noexcept;
    [[nodiscard]] int getLatencySamples() const;
    [[nodiscard]] int getLatencySamples(plugin_shared::PhaseMode mode) const;

    void prepare(
        double newSampleRate,
        int newChannelCount,
        const Crossovers& crossovers,
        plugin_shared::PhaseMode mode = plugin_shared::PhaseMode::linear,
        plugin_shared::CrossoverSlope slope = plugin_shared::CrossoverSlope::decibels24
    );
    void process(juce::AudioBuffer<float>& buffer);
    void release();
    void reset() noexcept;
    void setBypassed(bool bypassed);
    void setCorrelationEnabled(bool enabled) noexcept;
    void setCrossovers(const Crossovers& crossovers, bool offline);
    void setDelta(bool delta);
    void setFullBand(float midGain, float sideGain, float width);
    void setGains(const BandGains& midGains, const BandGains& sideGains, float outputGain);
    void setPans(const BandPans& pans);
    void setPhase(plugin_shared::PhaseMode mode, plugin_shared::CrossoverSlope slope);
    void setRecoveries(const BandRecoveries& recoveries);
    void setSolos(const BandGains& audible);
    void setWidths(const BandWidths& widths);

private:
    [[nodiscard]] bool isCentred() const;
    [[nodiscard]] bool isDeltaSettled(float target) const;
    [[nodiscard]] bool isFullBandNeutral() const;
    [[nodiscard]] bool isNeutral() const;
    [[nodiscard]] bool isRecoveryActive() const;
    [[nodiscard]] bool isRecoveryEngaged() const;
    [[nodiscard]] bool isUnsoloed() const;

    [[nodiscard]] int beginSwitchSegment(int remaining);

    void applySwitchFade(juce::AudioBuffer<float>& buffer, int channels, int start, int length, bool rising) const;
    void advanceSwitch(int length);
    void copyNeutralPartition();
    void finishPartition(bool neutralCopy);
    void mixPartition(int channels);
    void mixSettledMonoPartition(
        const BandGains& midGains,
        const BandGains& solos,
        float outputGain,
        float delta,
        bool needsSoloDry
    );
    void mixSettledStereoPartition(
        const BandGains& midGains,
        const BandGains& sideGains,
        const BandGains& recoveryGains,
        const BandPans& pans,
        const BandGains& solos,
        float outputGain,
        float delta,
        bool centred,
        bool recovering,
        bool needsSoloDry
    );
    void mixSmoothingPartition(bool stereo, bool centred, bool unsoloed, bool recovering, bool needsSoloDry);
    void processLinear(juce::AudioBuffer<float>& buffer, int channels, int start, int length);
    void processMinimum(juce::AudioBuffer<float>& buffer, int channels, int start, int length);
    void processPartition();
    void switchPath();
    void updateCorrelationPartition();
    void updateSettledCorrelationPartition(bool stereo, bool recovering);
    void updateSmoothingCorrelationPartition(bool stereo, bool recovering);

    /// Audio-thread-owned correlation history with atomically published independent readings.
    BandCorrelation correlation;

    /// The delayed input of the current partition.
    juce::AudioBuffer<float> delayedBlock;
    /// The input partition being filled by process.
    juce::AudioBuffer<float> inputBlock;
    /// The output partition being read by process.
    juce::AudioBuffer<float> outputBlock;

    /// Linear-phase crossovers of Mid and Side, with the delayed input as the reference of the bands.
    plugin_shared::LinearPhaseBank linearBank;
    /// Minimum-phase crossovers of Mid, Side, and the quadrature Side, with zero latency.
    MinimumPhaseSplit minimumSplit;
    /// Lowpassed Mid, Side, and quadrature Side of the current partition.
    plugin_shared::BandSignals bands;

    /// Last raw crossover input, accessed only by the audio thread or during stopped preparation.
    Crossovers lastCrossoverInput {};
    /// Ordered crossovers last passed to the bank, accessed only by the audio thread or during stopped preparation.
    Crossovers orderedCrossovers {};

    /// Glides of the mid gain of each band.
    std::array<plugin_shared::SmoothedGain, BAND_COUNT> midGainSmoothers;
    /// Glides of the side gain of each band.
    std::array<plugin_shared::SmoothedGain, BAND_COUNT> sideGainSmoothers;
    /// Glides of the pan of each band, from -1 for fully left to 1 for fully right.
    std::array<plugin_shared::SmoothedGain, BAND_COUNT> panSmoothers;
    /// Glides of how much of each band is heard, 1 unless the solos of other bands mute it.
    std::array<plugin_shared::SmoothedGain, BAND_COUNT> soloSmoothers;
    /// Independent Side multipliers, with unity retaining the gain-trimmed stereo image.
    std::array<plugin_shared::SmoothedGain, BAND_COUNT> widthSmoothers;
    /// Amount of narrowed Side to phase-rotate into Mid, from zero to RECOVER_MAX.
    std::array<plugin_shared::SmoothedGain, BAND_COUNT> recoverySmoothers;
    /// Glide of the full-band Mid gain applied to the band sum.
    plugin_shared::SmoothedGain fullBandMidSmoother;
    /// Glide of the full-band Side gain times the full-band Width, applied to the band sum.
    plugin_shared::SmoothedGain fullBandSideSmoother;
    /// Glide of the output gain.
    plugin_shared::SmoothedGain outputGainSmoother;
    /// Glide of the delta mix, from 0 for the processed output to 1 for the output minus the delayed input.
    plugin_shared::SmoothedGain deltaSmoother;
    /// Glide of the processed output against the dry input in minimum-phase mode, 0 while bypassed.
    plugin_shared::SmoothedGain wetSmoother;

    /// Phase mode the output currently comes from.
    plugin_shared::PhaseMode activeMode {plugin_shared::PhaseMode::linear};
    /// Phase mode last requested, which the output switches to after its fade.
    plugin_shared::PhaseMode requestedMode {plugin_shared::PhaseMode::linear};
    /// Slope of the minimum-phase crossovers the output currently comes from.
    plugin_shared::CrossoverSlope activeSlope {plugin_shared::CrossoverSlope::decibels24};
    /// Slope of the minimum-phase crossovers last requested.
    plugin_shared::CrossoverSlope requestedSlope {plugin_shared::CrossoverSlope::decibels24};
    /// Stage of a change of the phase mode or the slope.
    PhaseSwitchStage switchStage {PhaseSwitchStage::steady};

    /// Whether this processing pass computes band correlation, set only by the audio thread.
    bool correlationEnabled {false};
    /// Sample rate the imager was prepared for.
    double sampleRate {plugin_shared::REFERENCE_SAMPLE_RATE};
    /// Samples of the current partition the mixing reads and writes,
    /// PARTITION_SIZE in linear-phase mode and up to it in minimum-phase mode.
    std::size_t partitionLength {PARTITION_SIZE};
    /// Position in the current input and output partitions.
    int blockPosition {0};
    /// Samples of the switch fade already applied.
    int switchFadePosition {0};
    /// Length of each half of a switch fade, in samples.
    int switchFadeSamples {1};
    /// Number of channels the imager was prepared for, one or two.
    int channelCount {2};
};
}  // namespace esgrove::image_control
