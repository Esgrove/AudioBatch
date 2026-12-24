/// Declares LinearPhaseBank, the linear-phase crossover filter bank that both plugins share,
/// the BandSignals it writes for each partition, and the KernelDesignThread it owns.
/// The bank delays the input by the kernel half length and convolves its Mid and Side with the lowpass
/// and quadrature kernels of two or three crossovers, so the caller can form bands that telescope to the delayed input.

#pragma once

#include "plugin-shared/dsp/CrossoverDesign.h"
#include "plugin-shared/dsp/PartitionedConvolver.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <mutex>
#include <span>
#include <vector>

namespace esgrove::plugin_shared
{
/// Samples per convolution partition.
/// The bank processes whole partitions, so this adds to the latency.
constexpr int PARTITION_SIZE {256};
/// Most crossovers one bank splits at.
constexpr std::size_t MAX_BANK_CROSSOVERS {3};

/// Ordered crossover frequencies of a bank, of which the first crossover count are used.
using BankCrossovers = std::array<float, MAX_BANK_CROSSOVERS>;
/// One filtered signal for each crossover of one partition.
using LowpassSignals = std::array<std::vector<float>, MAX_BANK_CROSSOVERS>;

/// The filtered signals of one partition from which a plugin forms its bands.
/// Band 0 is the lowest lowpass, each middle band the difference of neighbouring lowpasses,
/// and the highest band the reference signal minus the highest lowpass,
/// so the bands of any signal sum to its reference.
/// The linear-phase bank's reference is the delayed input, and its quadrature reference the fullband quadrature Side.
struct BandSignals final {
    /// Lowpasses of Mid for each crossover.
    LowpassSignals midLowpassed;
    /// Lowpasses of Side for each crossover.
    LowpassSignals sideLowpassed;
    /// Quadrature Mid lowpasses for a band whose polarity switches mix Mid into Side.
    LowpassSignals quadratureMidLowpassed;
    /// Fullband quadrature Mid for the highest band.
    std::vector<float> quadratureMidFull;
    /// Quadrature lowpasses of Side for each crossover, sharing the ordinary crossover delay.
    LowpassSignals quadratureLowpassed;
    /// Fullband quadrature Side, the reference of the quadrature bands.
    std::vector<float> quadratureFull;
};

/// Which outputs of one partition the caller needs. The raw signal history advances either way.
/// The lowpasses are the ordinary Mid and Side lowpasses,
/// and the quadrature outputs the quadrature lowpasses and fullband outputs of Mid and Side.
struct BankRequest final {
    /// Whether the ordinary Mid and Side lowpasses are computed.
    bool lowpasses {true};
    /// Whether to compute the quadrature Side lowpasses and fullband signal.
    bool quadrature {false};
    /// Whether routing also needs the quadrature Mid lowpasses and fullband signal.
    bool quadratureMid {false};
};

/// The background thread that designs kernels while the crossovers move during real-time playback.
/// Defined in LinearPhaseBank.cpp, its only user.
class KernelDesignThread;

/// Linear-phase crossovers of a mono or stereo signal with two or three crossovers.
/// Each crossover has a symmetric lowpass kernel and an antisymmetric quadrature partner,
/// both designed by CrossoverDesigner, and the raw input is delayed by the kernel half length to line up with them.
/// The latency is the half length plus one partition.
///
/// A caller either processes whole partitions with processPartition,
/// or pushes each partition and computes its outputs only once it needs them, before the next push.
///
/// New crossovers are designed into a spare kernel slot off the audio thread,
/// and the audio thread switches to that slot with a crossfade over one partition.
/// During non-real-time rendering the audio thread designs kernels itself and the design thread stands by,
/// so the output never depends on thread timing.
/// Preparation, release, and destruction require stopped callbacks and may run on host lifecycle threads.
/// Crossover changes and processing run on the audio thread and never allocate during real-time playback.
class LinearPhaseBank
{
public:
    LinearPhaseBank();

    ~LinearPhaseBank();

    LinearPhaseBank(const LinearPhaseBank&) = delete;
    LinearPhaseBank(LinearPhaseBank&&) = delete;
    LinearPhaseBank& operator=(const LinearPhaseBank&) = delete;
    LinearPhaseBank& operator=(LinearPhaseBank&&) = delete;

    [[nodiscard]] BankCrossovers getActiveCrossovers() const;

    [[nodiscard]] bool isPrepared() const noexcept;

    [[nodiscard]] int getHalfLength() const noexcept;
    [[nodiscard]] int getLatencySamples() const noexcept;

    void adoptPendingKernels() noexcept;
    void completePartition() noexcept;
    void computeSignals(const BankRequest& request, BandSignals& signals);
    void prepare(double newSampleRate, int newChannelCount, std::span<const float> crossovers);
    void processPartition(
        const juce::AudioBuffer<float>& input,
        juce::AudioBuffer<float>& delayed,
        const BankRequest& request,
        BandSignals& signals
    );
    void pushPartition(const juce::AudioBuffer<float>& input, juce::AudioBuffer<float>& delayed);
    void release();
    void reset() noexcept;
    void setCrossovers(std::span<const float> crossovers, bool offline);

private:
    [[nodiscard]] BankCrossovers readRequestedCrossovers() const;

    void convolveSignal(PartitionedConvolver& convolver, std::size_t kernel, std::span<float> output, bool crossfade);
    void designRequestedKernels(bool fromDesignThread);
    void lowpassSignal(
        PartitionedConvolver& convolver,
        std::span<std::vector<float>> outputs,
        bool crossfade,
        std::size_t firstKernel = 0
    );

    /// Ring buffer per channel that delays the raw input by the kernel half length.
    juce::AudioBuffer<float> delayLine;

    /// Convolver of the Mid signal.
    PartitionedConvolver midConvolver;
    /// Convolver of the Side signal.
    PartitionedConvolver sideConvolver;
    /// Reuses the design FFT, window, and fullband quadrature kernel under designMutex or stopped prepare.
    CrossoverDesigner crossoverDesigner;

    /// Designs kernels during real-time playback. Created in prepare and stopped in release.
    std::unique_ptr<KernelDesignThread> designThread;

    /// The active kernels and the spare slot new kernels are designed into.
    std::array<KernelSpectra, 2> kernelSlots;
    /// Crossovers each kernel slot was designed for.
    std::array<BankCrossovers, 2> slotCrossovers {};
    /// Crossovers last requested, read by the design thread as one snapshot through requestSequence.
    std::array<std::atomic<float>, MAX_BANK_CROSSOVERS> requestedCrossovers {};
    /// Request owned by the audio thread, distinct from a pending or active kernel slot.
    BankCrossovers crossoverRequest {};

    /// The Mid signal of the current input partition.
    std::vector<float> midInput;
    /// The Side signal of the current input partition.
    std::vector<float> sideInput;
    /// The output of the new kernels during a crossfade.
    std::vector<float> fadeScratch;

    /// Serializes kernel design between the design thread and non-real-time rendering.
    std::mutex designMutex;

    /// Latency of the prepared bank in samples, which the message thread reads while another thread may prepare.
    std::atomic<int> latencySamples {REFERENCE_HALF_LENGTH + PARTITION_SIZE};
    /// Kernel slot the audio thread uses, published for the design thread.
    std::atomic<int> publishedActiveSlot {0};
    /// Even while requestedCrossovers holds a complete request, and odd while the audio thread writes one.
    std::atomic<std::uint32_t> requestSequence {0};
    /// Whether the host renders offline, so the design thread leaves kernel design to the audio thread.
    std::atomic<bool> offlineRendering {false};
    /// Set by a designer when the spare slot holds new kernels, and cleared by the audio thread after switching.
    std::atomic<bool> switchPending {false};

    /// Number of crossovers, two or three.
    std::size_t crossoverCount {MAX_BANK_CROSSOVERS};
    /// Last rendering mode supplied by the audio thread, avoiding unchanged atomic publications.
    bool lastOfflineRendering {false};
    /// Whether the latest pushed partition's lowpasses are computed.
    bool lowpassesComputed {false};
    /// Whether the latest pushed partition crossfades to the spare kernel slot, captured when it was pushed.
    bool partitionCrossfades {false};
    /// Whether buffers and initial kernels have been prepared and remain valid for processing.
    bool prepared {false};
    /// Whether the latest pushed partition's quadrature Mid outputs are computed.
    bool quadratureMidComputed {false};
    /// Whether the latest pushed partition's quadrature Side outputs are computed.
    bool quadratureComputed {false};
    /// Sample rate the bank was prepared for.
    double sampleRate {REFERENCE_SAMPLE_RATE};
    /// Kernel slot the audio thread uses.
    int activeSlot {0};
    /// Number of channels the bank was prepared for, one or two.
    int channelCount {2};
    /// Position of the next sample in the delay line.
    int delayPosition {0};
    /// Kernel half length, which is also the delay of the kernels, in samples.
    int halfLength {REFERENCE_HALF_LENGTH};
};
}  // namespace esgrove::plugin_shared
