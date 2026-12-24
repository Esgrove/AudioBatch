/// Implements LinearPhaseBank and its KernelDesignThread.
/// Each partition delays the raw input by the kernel half length and retains the raw Mid/Side convolution history,
/// even when the caller needs no filter outputs, so outputs can resume at any partition.
/// New crossovers are designed into a spare kernel slot off the audio thread,
/// and the audio thread switches to that slot with a crossfade over one partition.

#include "plugin-shared/dsp/LinearPhaseBank.h"

#include "plugin-shared/dsp/CrossoverDesign.h"
#include "plugin-shared/dsp/PartitionedConvolver.h"

#include <juce_audio_basics/juce_audio_basics.h>
#include <juce_core/juce_core.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <span>
#include <utility>
#include <vector>

namespace esgrove::plugin_shared
{
namespace
{
/// How often the design thread checks for moved crossovers, in milliseconds.
constexpr int DESIGN_POLL_MILLISECONDS {20};

/// Compares crossover values exactly, so nearby automation is not treated as an unchanged request.
bool exactCrossovers(const BankCrossovers& first, const BankCrossovers& second)
{
    return std::ranges::equal(first, second, [](const float left, const float right) {
        return juce::exactlyEqual(left, right);
    });
}

/// Copies the used crossovers of a request into a bank crossover array, leaving the unused ones at zero.
BankCrossovers toBankCrossovers(const std::span<const float> crossovers, const std::size_t count)
{
    BankCrossovers result {};
    std::ranges::copy(crossovers.first(std::min(count, crossovers.size())), result.begin());
    return result;
}

/// Returns the samples of one channel of a buffer.
std::span<float> channelSamples(juce::AudioBuffer<float>& buffer, const int channel)
{
    return {buffer.getWritePointer(channel), static_cast<std::size_t>(buffer.getNumSamples())};
}

/// Returns the samples of one channel of a read-only buffer.
std::span<const float> channelSamples(const juce::AudioBuffer<float>& buffer, const int channel)
{
    return {buffer.getReadPointer(channel), static_cast<std::size_t>(buffer.getNumSamples())};
}
}  // namespace

/// A background thread that calls its work function at a fixed interval until it is stopped.
/// The bank uses it to design new crossover kernels when the crossovers move during real-time playback.
class KernelDesignThread final : public juce::Thread
{
public:
    explicit KernelDesignThread(std::function<void()> task);

    void run() override;

private:
    /// The function called at every poll.
    std::function<void()> work;
};

/// Creates a design thread that calls the work function every DESIGN_POLL_MILLISECONDS once started.
KernelDesignThread::KernelDesignThread(std::function<void()> task) :
    juce::Thread("Crossover kernel design"),
    work(std::move(task))
{}

/// Calls the work function at a fixed interval until the thread is asked to exit.
void KernelDesignThread::run()
{
    while (!threadShouldExit()) {
        work();
        wait(DESIGN_POLL_MILLISECONDS);
    }
}

/// Creates an unprepared bank. It must be prepared before processing.
LinearPhaseBank::LinearPhaseBank() = default;

/// Stops the design thread before the kernels it writes are destroyed.
LinearPhaseBank::~LinearPhaseBank()
{
    release();
}

/// Returns the crossovers of the kernels the audio thread currently uses.
/// Reads audio thread state, so call it from the audio thread or while processing is stopped.
BankCrossovers LinearPhaseBank::getActiveCrossovers() const
{
    return slotCrossovers.at(static_cast<std::size_t>(activeSlot));
}

/// Returns whether the buffers and initial kernels are prepared for processing.
bool LinearPhaseBank::isPrepared() const noexcept
{
    return prepared;
}

/// Returns the kernel half length, which is the delay of the kernels and the post-ringing after compensation.
int LinearPhaseBank::getHalfLength() const noexcept
{
    return halfLength;
}

/// Returns the latency of the bank in samples: the kernel half length and one partition.
/// The message thread reports it to hosts, which may prepare on another thread, so it reads an atomic copy.
int LinearPhaseBank::getLatencySamples() const noexcept
{
    return latencySamples.load(std::memory_order_relaxed);
}

/// Switches at once to the kernels the design thread finished for an earlier request, without a crossfade,
/// while the bank is idle and nothing of its output is heard, such as while a minimum-phase path plays.
/// A pending switch otherwise completes only when a partition is pushed,
/// and the design thread ignores newer requests until then, so an idle bank would keep the first request.
/// Adopting the replacement frees the spare slot for the newest request.
/// Runs on the processing thread, which owns the active slot, without allocating or locking.
void LinearPhaseBank::adoptPendingKernels() noexcept
{
    completePartition();
    if (!switchPending.load(std::memory_order_acquire)) {
        return;
    }
    activeSlot = 1 - activeSlot;
    publishedActiveSlot.store(activeSlot, std::memory_order_release);
    switchPending.store(false, std::memory_order_release);
}

/// Completes the kernel switch of the latest partition, if it crossfaded to the spare slot,
/// so the next partition uses the new kernels and the design thread may fill the other slot again.
/// pushPartition calls it first, so a caller that computes its outputs late needs it only before setCrossovers.
void LinearPhaseBank::completePartition() noexcept
{
    if (!partitionCrossfades) {
        return;
    }
    partitionCrossfades = false;
    activeSlot = 1 - activeSlot;
    publishedActiveSlot.store(activeSlot, std::memory_order_release);
    switchPending.store(false, std::memory_order_release);
}

/// Computes requested filter outputs of the latest pushed partition that are not yet computed.
/// The outputs only read the retained history, so a caller may compute them any time before the next push,
/// such as when a control that needs them changes partway through reading the partition.
/// The lowpasses are the ordinary Mid and Side lowpasses,
/// and the quadrature outputs the quadrature lowpasses and fullband outputs of Mid and Side, for stereo only.
/// Every output of one partition uses the same kernels, with the crossfade captured when it was pushed.
void LinearPhaseBank::computeSignals(const BankRequest& request, BandSignals& signals)
{
    const bool stereo = channelCount == 2;
    if (request.lowpasses && !lowpassesComputed) {
        lowpassSignal(midConvolver, std::span(signals.midLowpassed).first(crossoverCount), partitionCrossfades);
        if (stereo) {
            lowpassSignal(sideConvolver, std::span(signals.sideLowpassed).first(crossoverCount), partitionCrossfades);
        }
        lowpassesComputed = true;
    }
    if (request.quadratureMid && stereo && !quadratureMidComputed) {
        lowpassSignal(
            midConvolver,
            std::span(signals.quadratureMidLowpassed).first(crossoverCount),
            partitionCrossfades,
            crossoverCount
        );
        convolveSignal(midConvolver, crossoverCount * 2, signals.quadratureMidFull, partitionCrossfades);
        quadratureMidComputed = true;
    }
    if (request.quadrature && stereo && !quadratureComputed) {
        lowpassSignal(
            sideConvolver,
            std::span(signals.quadratureLowpassed).first(crossoverCount),
            partitionCrossfades,
            crossoverCount
        );
        convolveSignal(sideConvolver, crossoverCount * 2, signals.quadratureFull, partitionCrossfades);
        quadratureComputed = true;
    }
}

/// Allocates every buffer for a sample rate, a mono or stereo channel count, and two or three ordered crossovers,
/// designs their kernels synchronously, clears the signal history, and starts the design thread.
void LinearPhaseBank::prepare(
    const double newSampleRate,
    const int newChannelCount,
    const std::span<const float> crossovers
)
{
    release();

    sampleRate = std::isfinite(newSampleRate) && newSampleRate > 0.0 ? newSampleRate : REFERENCE_SAMPLE_RATE;
    channelCount = std::clamp(newChannelCount, 1, 2);
    crossoverCount = std::clamp<std::size_t>(crossovers.size(), 1, MAX_BANK_CROSSOVERS);
    halfLength = kernelHalfLength(sampleRate);
    latencySamples.store(halfLength + PARTITION_SIZE, std::memory_order_relaxed);
    crossoverDesigner.prepare(sampleRate, halfLength);

    const BankCrossovers ordered = toBankCrossovers(crossovers, crossoverCount);
    crossoverRequest = ordered;
    lastOfflineRendering = false;
    offlineRendering.store(false, std::memory_order_release);
    for (std::size_t crossover = 0; crossover < MAX_BANK_CROSSOVERS; ++crossover) {
        requestedCrossovers.at(crossover).store(ordered.at(crossover), std::memory_order_relaxed);
    }
    const auto initialKernels = crossoverDesigner.designKernelSet(std::span(ordered).first(crossoverCount));
    kernelSlots[0] = KernelSpectra(initialKernels, PARTITION_SIZE);
    kernelSlots[1] = {};
    slotCrossovers[0] = ordered;
    slotCrossovers[1] = {};
    activeSlot = 0;
    publishedActiveSlot.store(0);
    switchPending.store(false);
    partitionCrossfades = false;

    const std::size_t partitions = kernelSlots[0].getPartitionCount();
    midConvolver.prepare(PARTITION_SIZE, partitions);
    sideConvolver.prepare(PARTITION_SIZE, partitions);

    delayLine.setSize(channelCount, halfLength);
    const auto partitionSamples = static_cast<std::size_t>(PARTITION_SIZE);
    midInput.assign(partitionSamples, 0.0F);
    sideInput.assign(partitionSamples, 0.0F);
    fadeScratch.assign(partitionSamples, 0.0F);
    reset();
    prepared = true;

    designThread = std::make_unique<KernelDesignThread>([this] { designRequestedKernels(true); });
    designThread->startThread(juce::Thread::Priority::low);
}

/// Advances the bank by one partition of the input, which must hold PARTITION_SIZE samples of every prepared channel.
/// Writes the input delayed by the kernel half length and the requested filter outputs.
/// The raw histories always advance, and a pending kernel switch always completes with its crossfade,
/// so skipped outputs resume with the current history and kernels.
/// The quadrature outputs are computed only together with the lowpasses.
void LinearPhaseBank::processPartition(
    const juce::AudioBuffer<float>& input,
    juce::AudioBuffer<float>& delayed,
    const BankRequest& request,
    BandSignals& signals
)
{
    pushPartition(input, delayed);
    if (request.lowpasses) {
        computeSignals(request, signals);
    }
    completePartition();
}

/// Completes the previous partition, delays one partition of the input by the kernel half length into delayed,
/// and pushes its Mid and Side into the convolution history without computing any filter output.
/// The input must hold PARTITION_SIZE samples of every prepared channel.
/// Captures whether this partition crossfades to new kernels, so every output computed for it agrees.
void LinearPhaseBank::pushPartition(const juce::AudioBuffer<float>& input, juce::AudioBuffer<float>& delayed)
{
    completePartition();
    const auto ringMask = static_cast<std::size_t>(halfLength - 1);
    std::size_t position = 0;
    for (int channel = 0; channel < channelCount; ++channel) {
        const auto ring = channelSamples(delayLine, channel);
        const auto samples = channelSamples(input, channel);
        const auto output = channelSamples(delayed, channel);
        position = static_cast<std::size_t>(delayPosition);
        for (std::size_t sample = 0; sample < samples.size(); ++sample) {
            output[sample] = ring[position];
            ring[position] = samples[sample];
            position = (position + 1) & ringMask;
        }
    }
    delayPosition = static_cast<int>(position);

    const bool stereo = channelCount == 2;
    const auto left = channelSamples(input, 0);
    if (stereo) {
        const auto right = channelSamples(input, 1);
        for (std::size_t sample = 0; sample < left.size(); ++sample) {
            midInput[sample] = (left[sample] + right[sample]) * 0.5F;
            sideInput[sample] = (left[sample] - right[sample]) * 0.5F;
        }
    } else {
        std::ranges::copy(left, midInput.begin());
    }
    midConvolver.pushInput(midInput);
    if (stereo) {
        sideConvolver.pushInput(sideInput);
    }
    partitionCrossfades = switchPending.load(std::memory_order_acquire);
    lowpassesComputed = false;
    quadratureMidComputed = false;
    quadratureComputed = false;
}

/// Stops the design thread. Processing must not run again before the next prepare.
void LinearPhaseBank::release()
{
    if (designThread != nullptr) {
        designThread->stopThread();
        designThread.reset();
    }
    prepared = false;
}

/// Clears the delayed audio and the convolution history without changing kernels or allocating.
/// Call on the processing thread or while callbacks are stopped. The design thread never accesses these buffers.
void LinearPhaseBank::reset() noexcept
{
    delayLine.clear();
    midConvolver.reset();
    sideConvolver.reset();
    delayPosition = 0;
}

/// Publishes a changed request of ordered crossovers.
/// During real-time playback the design thread picks the request up,
/// and the audio thread crossfades to the new kernels when they are ready.
/// During offline rendering the calling audio thread designs the kernels itself and the design thread stands by,
/// so the output does not depend on thread timing.
/// The values are published as one snapshot, so the design thread never mixes two requests.
/// A caller that computes outputs after pushing calls it only between completePartition and the next push,
/// so offline design never replaces kernels that a partition still crossfades to.
void LinearPhaseBank::setCrossovers(const std::span<const float> crossovers, const bool offline)
{
    const bool modeChanged = offline != lastOfflineRendering;
    if (modeChanged) {
        offlineRendering.store(offline, std::memory_order_release);
        lastOfflineRendering = offline;
    }
    const BankCrossovers ordered = toBankCrossovers(crossovers, crossoverCount);
    const bool requestChanged = !exactCrossovers(ordered, crossoverRequest);
    if (requestChanged) {
        crossoverRequest = ordered;
        const std::uint32_t sequence = requestSequence.load(std::memory_order_relaxed);
        requestSequence.store(sequence + 1, std::memory_order_relaxed);
        std::atomic_thread_fence(std::memory_order_release);
        for (std::size_t crossover = 0; crossover < MAX_BANK_CROSSOVERS; ++crossover) {
            requestedCrossovers[crossover].store(ordered[crossover], std::memory_order_relaxed);
        }
        requestSequence.store(sequence + 2, std::memory_order_release);
    }
    // Offline ownership joins an in-flight designer and supersedes any stale pending slot before processing.
    // This also handles a return to the active kernels, where no replacement should be heard.
    if (offline && prepared && (modeChanged || requestChanged)) {
        designRequestedKernels(false);
    }
}

/// Returns the requested crossovers as one consistent snapshot.
/// The audio thread is the only writer and marks a write in progress with an odd sequence,
/// so a reader retries until it read every value between the same two even sequence values.
BankCrossovers LinearPhaseBank::readRequestedCrossovers() const
{
    BankCrossovers requested {};
    while (true) {
        const std::uint32_t before = requestSequence.load(std::memory_order_acquire);
        if ((before & 1U) != 0) {
            continue;
        }
        for (std::size_t crossover = 0; crossover < MAX_BANK_CROSSOVERS; ++crossover) {
            requested[crossover] = requestedCrossovers[crossover].load(std::memory_order_relaxed);
        }
        std::atomic_thread_fence(std::memory_order_acquire);
        if (requestSequence.load(std::memory_order_relaxed) == before) {
            return requested;
        }
    }
}

/// Convolves one ordinary or quadrature output, crossfading both coherent slots before publication.
void LinearPhaseBank::convolveSignal(
    PartitionedConvolver& convolver,
    const std::size_t kernel,
    const std::span<float> output,
    const bool crossfade
)
{
    convolver.convolve(kernelSlots[static_cast<std::size_t>(activeSlot)], kernel, output);
    if (crossfade) {
        convolver.convolve(kernelSlots[static_cast<std::size_t>(1 - activeSlot)], kernel, fadeScratch);
        constexpr float fadeStep {1.0F / static_cast<float>(PARTITION_SIZE)};
        for (std::size_t sample = 0; sample < output.size(); ++sample) {
            const float fade = static_cast<float>(sample + 1) * fadeStep;
            output[sample] += (fadeScratch[sample] - output[sample]) * fade;
        }
    }
}

/// Designs a requested replacement into the spare slot, retaining an unconsumed publication during real-time playback.
/// Offline processing owns the same mutex and supersedes stale publications before its next partition.
/// The offline caller may allocate and destroy spare kernels. Real-time callbacks never call this function.
void LinearPhaseBank::designRequestedKernels(const bool fromDesignThread)
{
    const std::scoped_lock lock(designMutex);
    if (fromDesignThread && offlineRendering.load(std::memory_order_acquire)) {
        return;
    }
    const bool pending = switchPending.load(std::memory_order_acquire);
    if (fromDesignThread && pending) {
        return;
    }

    const BankCrossovers requested = readRequestedCrossovers();
    const auto active = static_cast<std::size_t>(publishedActiveSlot.load(std::memory_order_acquire));
    if (exactCrossovers(requested, slotCrossovers.at(active))) {
        if (!fromDesignThread) {
            // Only the processing owner can consume the slot, and the mutex excludes an in-flight designer.
            // Keep its allocation in place until a later design or stopped lifecycle can replace it.
            switchPending.store(false, std::memory_order_release);
        }
        return;
    }

    const std::size_t spare = 1 - active;
    if (pending && exactCrossovers(requested, slotCrossovers.at(spare))) {
        return;
    }
    const auto replacementKernels = crossoverDesigner.designKernelSet(std::span(requested).first(crossoverCount));
    kernelSlots.at(spare) = KernelSpectra(replacementKernels, PARTITION_SIZE);
    slotCrossovers.at(spare) = requested;
    switchPending.store(true, std::memory_order_release);
}

/// Runs a set of ordinary or quadrature lowpasses from the same raw input history.
void LinearPhaseBank::lowpassSignal(
    PartitionedConvolver& convolver,
    const std::span<std::vector<float>> outputs,
    const bool crossfade,
    const std::size_t firstKernel
)
{
    for (std::size_t kernel = 0; kernel < outputs.size(); ++kernel) {
        convolveSignal(convolver, firstKernel + kernel, outputs[kernel], crossfade);
    }
}
}  // namespace esgrove::plugin_shared
