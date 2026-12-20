/// Implements MultibandImager and its KernelDesignThread.
/// The audio callback buffers the input into partitions, delays it by the kernel half length,
/// and retains raw Mid/Side convolution history even when the neutral-copy path needs no filter outputs.
/// Active processing runs the required kernels and mixes the bands with smoothed controls.
/// New crossovers are designed into a spare kernel slot off the audio thread,
/// and the audio thread switches to that slot with a crossfade over one partition.

#include "dsp/MultibandImager.h"

#include "dsp/BandCorrelation.h"
#include "dsp/CrossoverDesign.h"
#include "dsp/PartitionedConvolver.h"
#include "Parameters.h"
#include "shared/dsp/SmoothedGain.h"
#include "shared/dsp/StereoMoments.h"

#include <algorithm>
#include <array>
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

namespace esgrove::image_control
{
namespace
{
/// How often the design thread checks for moved crossovers, in milliseconds.
constexpr int DESIGN_POLL_MILLISECONDS {20};
/// First quadrature lowpass in the shared kernel slot, after the ordinary lowpasses.
constexpr std::size_t QUADRATURE_FIRST_KERNEL {CROSSOVER_COUNT};
/// Full-band quadrature reference, after the quadrature lowpasses.
constexpr std::size_t QUADRATURE_FULL_KERNEL {CROSSOVER_COUNT * 2};

/// Reports whether any smoother in a per-band array is actively gliding.
bool anyBandSmoothing(const std::array<plugin_shared::SmoothedGain, BAND_COUNT>& smoothers)
{
    return std::ranges::any_of(smoothers, &plugin_shared::SmoothedGain::isSmoothing);
}

/// Returns whether a smoothed gain has settled at unity.
/// The bit-exact pass-through only needs the gain to have stopped gliding at its target:
/// the gain parameters snap targets near 0 dB to exactly 1, and the neutral path copies the delayed input
/// instead of multiplying by the gain, so this tolerance never reaches the output.
bool isSettledAtUnity(const plugin_shared::SmoothedGain& gain)
{
    return !gain.isSmoothing() && juce::approximatelyEqual(gain.getCurrentValue(), 1.0F);
}

/// Applies the full-band Mid and Side gains to one summed stereo sample.
/// Converting a panned sum to Mid/Side and back is not bit-exact, so callers skip it while the stage is neutral.
void applyFullBand(float& left, float& right, const float midGain, const float sideGain)
{
    const float mid = (left + right) * 0.5F * midGain;
    const float side = (left - right) * 0.5F * sideGain;
    left = mid + side;
    right = mid - side;
}

/// Compares raw crossover values without treating nearby automation as an unchanged request.
bool exactCrossovers(const Crossovers& first, const Crossovers& second)
{
    return std::ranges::equal(first, second, [](const float left, const float right) {
        return juce::exactlyEqual(left, right);
    });
}

/// Returns whether a smoothed pan has settled exactly at the centre.
/// The pan parameters snap targets near the centre to exactly 0,
/// so a settled pan is either exactly centred or deliberately off-centre.
bool isSettledAtCentre(const plugin_shared::SmoothedGain& pan)
{
    return !pan.isSmoothing() && juce::exactlyEqual(pan.getCurrentValue(), 0.0F);
}

/// Returns one band of one sample of a signal.
/// The bands are the lowest lowpass, the differences between neighbouring lowpasses,
/// and the delayed signal minus the highest lowpass.
float bandSample(
    const std::array<std::vector<float>, CROSSOVER_COUNT>& lowpassed,
    const std::size_t band,
    const std::size_t sample,
    const float delayed
)
{
    const float upper = band < CROSSOVER_COUNT ? lowpassed[band][sample] : delayed;
    const float lower = band > 0 ? lowpassed[band - 1][sample] : 0.0F;
    return upper - lower;
}

/// Sums the bands of one sample of a signal with their gains.
/// The bands are the lowest lowpass, the differences between neighbouring lowpasses,
/// and the delayed signal minus the highest lowpass.
float sumBands(
    const BandGains& gains,
    const std::array<std::vector<float>, CROSSOVER_COUNT>& lowpassed,
    const std::size_t sample,
    const float delayed
)
{
    const float low = lowpassed[0][sample];
    const float lowMid = lowpassed[1][sample];
    const float highMid = lowpassed[2][sample];
    return gains[0] * low + gains[1] * (lowMid - low) + gains[2] * (highMid - lowMid) + gains[3] * (delayed - highMid);
}

/// Returns the recovered Mid sum only when the quadrature outputs were computed for this partition.
float recoveredMidSum(
    const bool active,
    const BandGains& gains,
    const std::array<std::vector<float>, CROSSOVER_COUNT>& lowpassed,
    const std::span<const float> fullband,
    const std::size_t sample
)
{
    return active ? sumBands(gains, lowpassed, sample, fullband[sample]) : 0.0F;
}

/// Returns one recovered band's Mid contribution, without observing inactive scratch outputs.
float recoveredBandSample(
    const bool active,
    const float gain,
    const std::array<std::vector<float>, CROSSOVER_COUNT>& lowpassed,
    const std::span<const float> fullband,
    const std::size_t band,
    const std::size_t sample
)
{
    return active ? gain * bandSample(lowpassed, band, sample, fullband[sample]) : 0.0F;
}

/// Applies the audible-band Solo factors without changing the source, Width, or recovery multiplication order.
void applySoloGains(BandGains& midGains, BandGains& sideGains, BandGains& recoveryGains, const BandGains& solos)
{
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        midGains[band] *= solos[band];
        sideGains[band] *= solos[band];
        recoveryGains[band] *= solos[band];
    }
}

/// Returns the samples of one channel of a buffer.
std::span<float> channelSamples(juce::AudioBuffer<float>& buffer, const int channel)
{
    return {buffer.getWritePointer(channel), static_cast<std::size_t>(buffer.getNumSamples())};
}
}  // namespace

/// A background thread that calls its work function at a fixed interval until it is stopped.
/// The imager uses it to design new crossover kernels when the crossovers move during real-time playback.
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
    juce::Thread("ImageControl kernel design"),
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

/// Creates an imager with every gain at unity, every pan at the centre, and every band heard. It must be prepared
/// before processing.
MultibandImager::MultibandImager()
{
    for (auto& gain : midGainSmoothers) {
        gain.setCurrentAndTargetValue(1.0F);
    }
    for (auto& gain : sideGainSmoothers) {
        gain.setCurrentAndTargetValue(1.0F);
    }
    for (auto& pan : panSmoothers) {
        pan.setCurrentAndTargetValue(0.0F);
    }
    for (auto& solo : soloSmoothers) {
        solo.setCurrentAndTargetValue(1.0F);
    }
    for (auto& width : widthSmoothers) {
        width.setCurrentAndTargetValue(1.0F);
    }
    for (auto& recovery : recoverySmoothers) {
        recovery.setCurrentAndTargetValue(0.0F);
    }
    fullBandMidSmoother.setCurrentAndTargetValue(1.0F);
    fullBandSideSmoother.setCurrentAndTargetValue(1.0F);
    outputGainSmoother.setCurrentAndTargetValue(1.0F);
    deltaSmoother.setCurrentAndTargetValue(0.0F);
}

/// Stops the design thread before the kernels it writes are destroyed.
MultibandImager::~MultibandImager()
{
    release();
}

/// Returns independent published meter readings, without reading the audio-thread accumulators.
BandCorrelations MultibandImager::getBandCorrelations() const noexcept
{
    return correlation.readings();
}

/// Returns the full-band correlation and width after the full-band stage,
/// without reading the audio-thread accumulators.
plugin_shared::StereoReading MultibandImager::getFullBandReading() const noexcept
{
    return correlation.fullBandReading();
}

/// Returns independent published width readings, without reading the audio-thread accumulators.
MeasuredWidths MultibandImager::getMeasuredWidths() const noexcept
{
    return correlation.widthReadings();
}

/// Returns the maximum post-ringing after compensating for the plugin latency.
double MultibandImager::getTailLengthSeconds() const noexcept
{
    return static_cast<double>(halfLength) / sampleRate;
}

/// Returns the crossovers of the kernels the audio thread currently uses.
/// Reads audio thread state, so call it from the audio thread or while processing is stopped.
Crossovers MultibandImager::getActiveCrossovers() const
{
    return slotCrossovers.at(static_cast<std::size_t>(activeSlot));
}

/// Returns the latency of the processing in samples: the kernel half length and one partition.
int MultibandImager::getLatencySamples() const
{
    return halfLength + PARTITION_SIZE;
}

/// Allocates every buffer for a sample rate and a mono or stereo channel count,
/// designs the kernels of the crossovers synchronously, clears the signal history,
/// and starts the design thread.
/// Gains, Width, Recover, pans, and solos jump to their current targets, so processing starts without a glide.
void MultibandImager::prepare(const double newSampleRate, const int newChannelCount, const Crossovers& crossovers)
{
    release();

    sampleRate = std::isfinite(newSampleRate) && newSampleRate > 0.0 ? newSampleRate : REFERENCE_SAMPLE_RATE;
    channelCount = std::clamp(newChannelCount, 1, 2);
    halfLength = kernelHalfLength(sampleRate);
    crossoverDesigner.prepare(sampleRate, halfLength);

    const Crossovers ordered = orderCrossovers(crossovers);
    lastCrossoverInput = crossovers;
    crossoverRequest = ordered;
    lastOfflineRendering = false;
    offlineRendering.store(false, std::memory_order_release);
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        requestedCrossovers.at(crossover).store(ordered.at(crossover), std::memory_order_relaxed);
    }
    const auto initialKernels = crossoverDesigner.designKernelSet(ordered);
    kernelSlots[0] = KernelSpectra(initialKernels, PARTITION_SIZE);
    kernelSlots[1] = {};
    slotCrossovers[0] = ordered;
    slotCrossovers[1] = {};
    activeSlot = 0;
    publishedActiveSlot.store(0);
    switchPending.store(false);

    const std::size_t partitions = kernelSlots[0].getPartitionCount();
    midConvolver.prepare(PARTITION_SIZE, partitions);
    sideConvolver.prepare(PARTITION_SIZE, partitions);

    delayLine.setSize(channelCount, halfLength);
    delayedBlock.setSize(channelCount, PARTITION_SIZE);
    inputBlock.setSize(channelCount, PARTITION_SIZE);
    outputBlock.setSize(channelCount, PARTITION_SIZE);
    delayLine.clear();
    delayedBlock.clear();
    inputBlock.clear();
    outputBlock.clear();

    const auto partitionSamples = static_cast<std::size_t>(PARTITION_SIZE);
    for (auto& lowpassed : midLowpassed) {
        lowpassed.assign(partitionSamples, 0.0F);
    }
    for (auto& lowpassed : sideLowpassed) {
        lowpassed.assign(partitionSamples, 0.0F);
    }
    for (auto& lowpassed : quadratureLowpassed) {
        lowpassed.assign(partitionSamples, 0.0F);
    }
    quadratureFull.assign(partitionSamples, 0.0F);
    midInput.assign(partitionSamples, 0.0F);
    sideInput.assign(partitionSamples, 0.0F);
    fadeScratch.assign(partitionSamples, 0.0F);

    for (auto& gain : midGainSmoothers) {
        gain.reset(sampleRate, GAIN_SMOOTHING_SECONDS);
        gain.setCurrentAndTargetValue(gain.getTargetValue());
    }
    for (auto& gain : sideGainSmoothers) {
        gain.reset(sampleRate, GAIN_SMOOTHING_SECONDS);
        gain.setCurrentAndTargetValue(gain.getTargetValue());
    }
    for (auto& pan : panSmoothers) {
        pan.reset(sampleRate, GAIN_SMOOTHING_SECONDS);
        pan.setCurrentAndTargetValue(pan.getTargetValue());
    }
    for (auto& solo : soloSmoothers) {
        solo.reset(sampleRate, GAIN_SMOOTHING_SECONDS);
        solo.setCurrentAndTargetValue(solo.getTargetValue());
    }
    for (auto& width : widthSmoothers) {
        width.reset(sampleRate, GAIN_SMOOTHING_SECONDS);
        width.setCurrentAndTargetValue(width.getTargetValue());
    }
    for (auto& recovery : recoverySmoothers) {
        recovery.reset(sampleRate, GAIN_SMOOTHING_SECONDS);
        recovery.setCurrentAndTargetValue(recovery.getTargetValue());
    }
    for (auto* fullBand : {&fullBandMidSmoother, &fullBandSideSmoother}) {
        fullBand->reset(sampleRate, GAIN_SMOOTHING_SECONDS);
        fullBand->setCurrentAndTargetValue(fullBand->getTargetValue());
    }
    outputGainSmoother.reset(sampleRate, GAIN_SMOOTHING_SECONDS);
    outputGainSmoother.setCurrentAndTargetValue(outputGainSmoother.getTargetValue());
    deltaSmoother.reset(sampleRate, GAIN_SMOOTHING_SECONDS);
    deltaSmoother.setCurrentAndTargetValue(deltaSmoother.getTargetValue());

    correlation.prepare(sampleRate);
    reset();
    prepared = true;

    designThread = std::make_unique<KernelDesignThread>([this] { designRequestedKernels(true); });
    designThread->startThread(juce::Thread::Priority::low);
}

/// Stops the design thread. Processing must not run again before the next prepare.
void MultibandImager::release()
{
    if (designThread != nullptr) {
        designThread->stopThread();
        designThread.reset();
    }
    prepared = false;
}

/// Clears delayed audio and convolution history without changing parameters, kernels, or allocating.
/// Call on the processing thread or while callbacks are stopped. The design thread never accesses these buffers.
void MultibandImager::reset() noexcept
{
    delayLine.clear();
    delayedBlock.clear();
    inputBlock.clear();
    outputBlock.clear();
    midConvolver.reset();
    sideConvolver.reset();
    for (auto& lowpassed : quadratureLowpassed) {
        std::ranges::fill(lowpassed, 0.0F);
    }
    std::ranges::fill(quadratureFull, 0.0F);
    for (auto& width : widthSmoothers) {
        width.setCurrentAndTargetValue(width.getTargetValue());
    }
    for (auto& recovery : recoverySmoothers) {
        recovery.setCurrentAndTargetValue(recovery.getTargetValue());
    }
    blockPosition = 0;
    delayPosition = 0;
    correlation.reset();
    for (auto& gain : midGainSmoothers) {
        gain.setCurrentAndTargetValue(gain.getTargetValue());
    }
    for (auto& gain : sideGainSmoothers) {
        gain.setCurrentAndTargetValue(gain.getTargetValue());
    }
    for (auto& pan : panSmoothers) {
        pan.setCurrentAndTargetValue(pan.getTargetValue());
    }
    for (auto& solo : soloSmoothers) {
        solo.setCurrentAndTargetValue(solo.getTargetValue());
    }
    fullBandMidSmoother.setCurrentAndTargetValue(fullBandMidSmoother.getTargetValue());
    fullBandSideSmoother.setCurrentAndTargetValue(fullBandSideSmoother.getTargetValue());
    outputGainSmoother.setCurrentAndTargetValue(outputGainSmoother.getTargetValue());
    deltaSmoother.setCurrentAndTargetValue(deltaSmoother.getTargetValue());
}

/// Enables metering on the audio thread. Re-enabling starts with fresh moments rather than stale audio.
void MultibandImager::setCorrelationEnabled(const bool enabled) noexcept
{
    if (enabled != correlationEnabled) {
        correlation.reset();
        correlationEnabled = enabled;
    }
}

/// Orders crossover frequencies only when the raw input changes and publishes only a changed ordered request.
/// During real-time playback the design thread picks the request up,
/// and the audio thread crossfades to the new kernels when they are ready.
/// During offline rendering the calling audio thread designs the kernels itself and the design thread stands by,
/// so the output does not depend on thread timing.
/// The three values are published as one snapshot, so the design thread never mixes two requests.
void MultibandImager::setCrossovers(const Crossovers& crossovers, const bool offline)
{
    const bool modeChanged = offline != lastOfflineRendering;
    if (modeChanged) {
        offlineRendering.store(offline, std::memory_order_release);
        lastOfflineRendering = offline;
    }
    bool requestChanged = false;
    if (!exactCrossovers(crossovers, lastCrossoverInput)) {
        lastCrossoverInput = crossovers;
        const Crossovers ordered = orderCrossovers(crossovers);
        requestChanged = !exactCrossovers(ordered, crossoverRequest);
        if (requestChanged) {
            crossoverRequest = ordered;
            const std::uint32_t sequence = requestSequence.load(std::memory_order_relaxed);
            requestSequence.store(sequence + 1, std::memory_order_relaxed);
            std::atomic_thread_fence(std::memory_order_release);
            for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
                requestedCrossovers[crossover].store(ordered[crossover], std::memory_order_relaxed);
            }
            requestSequence.store(sequence + 2, std::memory_order_release);
        }
    }
    // Offline ownership joins an in-flight designer and supersedes any stale pending slot before processing.
    // This also handles a return to the active kernels, where no replacement should be heard.
    if (offline && prepared && (modeChanged || requestChanged)) {
        designRequestedKernels(false);
    }
}

/// Turns delta mode on or off: with it on, the output is the processed output minus the delayed input,
/// so it carries only what the processing changed.
/// The change glides over GAIN_SMOOTHING_SECONDS, so toggling it does not click.
void MultibandImager::setDelta(const bool delta)
{
    deltaSmoother.setTargetValueAfter(delta ? 1.0F : 0.0F, blockPosition);
}

/// Sets the linear full-band Mid gain, Side gain, and Width that act on the band sum before output gain and Delta.
/// Side and Width both scale the summed Side, so they glide as one product over GAIN_SMOOTHING_SECONDS.
/// Non-finite values fall back to unity, and Width is clamped to its parameter range.
void MultibandImager::setFullBand(const float midGain, const float sideGain, const float width)
{
    const float clampedWidth = std::isfinite(width) ? std::clamp(width, 0.0F, WIDTH_MAX) : 1.0F;
    const float sideTarget = (std::isfinite(sideGain) ? sideGain : 1.0F) * clampedWidth;
    fullBandMidSmoother.setTargetValueAfter(std::isfinite(midGain) ? midGain : 1.0F, blockPosition);
    fullBandSideSmoother.setTargetValueAfter(sideTarget, blockPosition);
}

/// Sets the linear target gains of the mid and side of each band and of the output.
/// The gains glide to their targets over GAIN_SMOOTHING_SECONDS.
void MultibandImager::setGains(const BandGains& midGains, const BandGains& sideGains, const float outputGain)
{
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        midGainSmoothers[band].setTargetValueAfter(midGains[band], blockPosition);
        sideGainSmoothers[band].setTargetValueAfter(sideGains[band], blockPosition);
    }
    outputGainSmoother.setTargetValueAfter(outputGain, blockPosition);
}

/// Sets the target pan of each band, from -1 for fully left through 0 for the centre to 1 for fully right.
/// The pans glide to their targets over GAIN_SMOOTHING_SECONDS.
void MultibandImager::setPans(const BandPans& pans)
{
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        panSmoothers[band].setTargetValueAfter(pans[band], blockPosition);
    }
}

/// Sets independent Width targets without changing either source gain. Zero removes stereo Side.
void MultibandImager::setWidths(const BandWidths& widths)
{
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        const float width = std::isfinite(widths[band]) ? std::clamp(widths[band], 0.0F, WIDTH_MAX) : 1.0F;
        widthSmoothers[band].setTargetValueAfter(width, blockPosition);
    }
}

/// Sets the linear amount of removed Side waveform to recover into Mid, effective only below unity Width.
void MultibandImager::setRecoveries(const BandRecoveries& recoveries)
{
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        const float recovery = std::isfinite(recoveries[band]) ? std::clamp(recoveries[band], 0.0F, RECOVER_MAX) : 0.0F;
        recoverySmoothers[band].setTargetValueAfter(recovery, blockPosition);
    }
}

/// Sets how much of each band is heard, from 0 for a band muted by the solos of other bands to 1 for a heard band,
/// as soloGains returns them. The changes glide over GAIN_SMOOTHING_SECONDS, so soloing a band does not click.
void MultibandImager::setSolos(const BandGains& audible)
{
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        soloSmoothers[band].setTargetValueAfter(audible[band], blockPosition);
    }
}

/// Processes a block in place.
/// The input goes into the current partition and the output comes from the previous one,
/// so any block size works, and a whole partition is processed whenever one fills up.
/// Channels beyond the prepared channel count are cleared.
void MultibandImager::process(juce::AudioBuffer<float>& buffer)
{
    if (!prepared || inputBlock.getNumSamples() < PARTITION_SIZE) {
        buffer.clear();
        return;
    }
    const int channels = std::min(buffer.getNumChannels(), channelCount);
    const int samples = buffer.getNumSamples();
    int done = 0;
    while (done < samples) {
        const int chunk = std::min(samples - done, PARTITION_SIZE - blockPosition);
        for (int channel = 0; channel < channels; ++channel) {
            inputBlock.copyFrom(channel, blockPosition, buffer, channel, done, chunk);
            buffer.copyFrom(channel, done, outputBlock, channel, blockPosition, chunk);
        }
        blockPosition += chunk;
        done += chunk;
        if (blockPosition == PARTITION_SIZE) {
            processPartition();
            blockPosition = 0;
        }
    }
    for (int channel = channels; channel < buffer.getNumChannels(); ++channel) {
        buffer.clear(channel, 0, samples);
    }
}

/// Returns the requested crossovers as one consistent snapshot.
/// The audio thread is the only writer and marks a write in progress with an odd sequence,
/// so a reader retries until it read all three values between the same two even sequence values.
Crossovers MultibandImager::readRequestedCrossovers() const
{
    Crossovers requested {};
    while (true) {
        const std::uint32_t before = requestSequence.load(std::memory_order_acquire);
        if ((before & 1U) != 0) {
            continue;
        }
        for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
            requested[crossover] = requestedCrossovers[crossover].load(std::memory_order_relaxed);
        }
        std::atomic_thread_fence(std::memory_order_acquire);
        if (requestSequence.load(std::memory_order_relaxed) == before) {
            return requested;
        }
    }
}

/// Returns whether every pan has settled exactly at the centre, so the bands need no panning.
bool MultibandImager::isCentred() const
{
    return std::ranges::all_of(panSmoothers, isSettledAtCentre);
}

/// Returns whether every band is heard in full, so no solo mutes or fades any band.
bool MultibandImager::isUnsoloed() const
{
    return std::ranges::all_of(soloSmoothers, isSettledAtUnity);
}

/// Returns whether the delta mix has settled exactly at a target, 0 for off or 1 for on.
bool MultibandImager::isDeltaSettled(const float target) const
{
    return !deltaSmoother.isSmoothing() && juce::exactlyEqual(deltaSmoother.getCurrentValue(), target);
}

/// Returns whether the full-band stage has settled at unity, ignoring its Side for mono input.
bool MultibandImager::isFullBandNeutral() const
{
    return isSettledAtUnity(fullBandMidSmoother) && (channelCount == 1 || isSettledAtUnity(fullBandSideSmoother));
}

/// Returns whether every audible control is neutral, ignoring Side, Width, Recover, and Pan for mono input.
/// Recover has no contribution at settled unity Width, so its amount does not prevent exact stereo pass-through.
bool MultibandImager::isNeutral() const
{
    return std::ranges::all_of(midGainSmoothers, isSettledAtUnity) && isSettledAtUnity(outputGainSmoother)
        && isUnsoloed() && isFullBandNeutral()
        && (channelCount == 1
            || (std::ranges::all_of(sideGainSmoothers, isSettledAtUnity)
                && std::ranges::all_of(widthSmoothers, isSettledAtUnity) && isCentred()));
}

/// Reports whether any current or target ramp can inject recovered Side during this partition.
/// Side input history is retained even while these extra convolution outputs are not needed.
bool MultibandImager::isRecoveryActive() const
{
    if (channelCount != 2) {
        return false;
    }
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        const auto& width = widthSmoothers[band];
        const auto& recovery = recoverySmoothers[band];
        if (std::min(width.getCurrentValue(), width.getTargetValue()) < 1.0F
            && std::max(recovery.getCurrentValue(), recovery.getTargetValue()) > 0.0F)
        {
            return true;
        }
    }
    return false;
}

/// Designs a requested replacement into the spare slot, retaining an unconsumed publication during real-time playback.
/// Offline processing owns the same mutex and supersedes stale publications before its next partition.
/// The offline caller may allocate and destroy spare kernels. Real-time callbacks never call this function.
void MultibandImager::designRequestedKernels(const bool fromDesignThread)
{
    const std::scoped_lock lock(designMutex);
    if (fromDesignThread && offlineRendering.load(std::memory_order_acquire)) {
        return;
    }
    const bool pending = switchPending.load(std::memory_order_acquire);
    if (fromDesignThread && pending) {
        return;
    }

    const Crossovers requested = readRequestedCrossovers();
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
    const auto replacementKernels = crossoverDesigner.designKernelSet(requested);
    kernelSlots.at(spare) = KernelSpectra(replacementKernels, PARTITION_SIZE);
    slotCrossovers.at(spare) = requested;
    switchPending.store(true, std::memory_order_release);
}

/// Convolves one ordinary or quadrature output, crossfading both coherent slots before publication.
void MultibandImager::convolveSignal(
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

/// Runs a set of ordinary or quadrature lowpasses from the same raw input history.
void MultibandImager::lowpassSignal(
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

/// Mixes bands with source trims, independent Width, optional quadrature recovery, Pan, and Solo.
/// Recovery uses the pre-Width Side source gain, so Side off also silences its recovered contribution.
/// A stereo signal is joined back from its mid and side, and a mono signal is its mid, which has no pan.
/// While every pan is centred, the mid and side bands are summed first and joined once,
/// and otherwise each band is joined into its own left and right and panned before the bands are summed.
/// While solos mute some bands, the gains of each band are scaled by how much of it is heard,
/// and delta subtracts only the heard bands of the delayed input,
/// so it carries what the processing changed in the soloed bands.
/// Without solos the delayed input itself is subtracted, which keeps delta at neutral settings exactly silent.
void MultibandImager::mixPartition(const int channels)
{
    const bool stereo = channels == 2;
    const bool centred = isCentred();
    const bool unsoloed = isUnsoloed();
    const bool recovering = isRecoveryActive();
    const bool needsSoloDry = !unsoloed && !isDeltaSettled(0.0F);
    if (!recovering) {
        for (auto& recovery : recoverySmoothers) {
            recovery.skip(PARTITION_SIZE);
        }
    }
    const bool anySmoothing = anyBandSmoothing(midGainSmoothers) || anyBandSmoothing(sideGainSmoothers)
        || anyBandSmoothing(widthSmoothers) || (recovering && anyBandSmoothing(recoverySmoothers))
        || anyBandSmoothing(panSmoothers) || anyBandSmoothing(soloSmoothers) || fullBandMidSmoother.isSmoothing()
        || fullBandSideSmoother.isSmoothing() || outputGainSmoother.isSmoothing() || deltaSmoother.isSmoothing();
    if (anySmoothing) {
        mixSmoothingPartition(stereo, centred, unsoloed, recovering, needsSoloDry);
        return;
    }

    BandGains midGains {};
    BandGains sideGains {};
    BandGains recoveryGains {};
    BandGains solos {};
    BandPans pans {};
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        midGains[band] = midGainSmoothers[band].getCurrentValue();
        const float sourceSideGain = sideGainSmoothers[band].getCurrentValue();
        const float width = widthSmoothers[band].getCurrentValue();
        const float recovery = recovering ? recoverySmoothers[band].getCurrentValue() : 0.0F;
        sideGains[band] = sourceSideGain * width;
        recoveryGains[band] = sourceSideGain * recovery * std::max(0.0F, 1.0F - width);
        pans[band] = panSmoothers[band].getCurrentValue();
        solos[band] = soloSmoothers[band].getCurrentValue();
    }
    if (!unsoloed) {
        applySoloGains(midGains, sideGains, recoveryGains, solos);
    }
    const float outputGain = outputGainSmoother.getCurrentValue();
    const float delta = deltaSmoother.getCurrentValue();
    if (stereo) {
        mixSettledStereoPartition(
            midGains, sideGains, recoveryGains, pans, solos, outputGain, delta, centred, recovering, needsSoloDry
        );
        return;
    }
    mixSettledMonoPartition(midGains, solos, outputGain, delta, needsSoloDry);
}

/// Mixes a mono partition when every gain, solo, and delta glide has settled at its target.
void MultibandImager::mixSettledMonoPartition(
    const BandGains& midGains,
    const BandGains& solos,
    const float outputGain,
    const float delta,
    const bool needsSoloDry
)
{
    const auto delayedLeft = channelSamples(delayedBlock, 0);
    const auto outputLeft = channelSamples(outputBlock, 0);
    // Mono input has no Side, so only the full-band Mid acts. Multiplying by its unity value is exact.
    const float fullBandMid = fullBandMidSmoother.getCurrentValue();
    for (std::size_t sample = 0; sample < outputLeft.size(); ++sample) {
        const float dry
            = needsSoloDry ? sumBands(solos, midLowpassed, sample, delayedLeft[sample]) : delayedLeft[sample];
        outputLeft[sample]
            = sumBands(midGains, midLowpassed, sample, delayedLeft[sample]) * fullBandMid * outputGain - delta * dry;
    }
}

/// Mixes a stereo partition when every gain, Width, Recover, Pan, Solo, and Delta glide has settled.
void MultibandImager::mixSettledStereoPartition(
    const BandGains& midGains,
    const BandGains& sideGains,
    const BandGains& recoveryGains,
    const BandPans& pans,
    const BandGains& solos,
    const float outputGain,
    const float delta,
    const bool centred,
    const bool recovering,
    const bool needsSoloDry
)
{
    const auto delayedLeft = channelSamples(delayedBlock, 0);
    const auto delayedRight = channelSamples(delayedBlock, 1);
    const auto outputLeft = channelSamples(outputBlock, 0);
    const auto outputRight = channelSamples(outputBlock, 1);
    const float fullBandMid = fullBandMidSmoother.getCurrentValue();
    const float fullBandSide = fullBandSideSmoother.getCurrentValue();
    const bool fullBandActive = !isFullBandNeutral();
    if (centred) {
        for (std::size_t sample = 0; sample < outputLeft.size(); ++sample) {
            const float delayedMid = (delayedLeft[sample] + delayedRight[sample]) * 0.5F;
            const float delayedSide = (delayedLeft[sample] - delayedRight[sample]) * 0.5F;
            float dryLeft = delayedLeft[sample];
            float dryRight = delayedRight[sample];
            if (needsSoloDry) {
                const float dryMid = sumBands(solos, midLowpassed, sample, delayedMid);
                const float drySide = sumBands(solos, sideLowpassed, sample, delayedSide);
                dryLeft = dryMid + drySide;
                dryRight = dryMid - drySide;
            }
            const float recoveredMid
                = recoveredMidSum(recovering, recoveryGains, quadratureLowpassed, quadratureFull, sample);
            // The centred sum is already Mid and Side, and multiplying by unity full-band gains is exact.
            const float mid = (sumBands(midGains, midLowpassed, sample, delayedMid) + recoveredMid) * fullBandMid;
            const float side = sumBands(sideGains, sideLowpassed, sample, delayedSide) * fullBandSide;
            outputLeft[sample] = (mid + side) * outputGain - delta * dryLeft;
            outputRight[sample] = (mid - side) * outputGain - delta * dryRight;
        }
        return;
    }

    for (std::size_t sample = 0; sample < outputLeft.size(); ++sample) {
        const float delayedMid = (delayedLeft[sample] + delayedRight[sample]) * 0.5F;
        const float delayedSide = (delayedLeft[sample] - delayedRight[sample]) * 0.5F;
        float dryLeft = delayedLeft[sample];
        float dryRight = delayedRight[sample];
        if (needsSoloDry) {
            const float dryMid = sumBands(solos, midLowpassed, sample, delayedMid);
            const float drySide = sumBands(solos, sideLowpassed, sample, delayedSide);
            dryLeft = dryMid + drySide;
            dryRight = dryMid - drySide;
        }
        float left = 0.0F;
        float right = 0.0F;
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            const float recoveredMid = recoveredBandSample(
                recovering, recoveryGains[band], quadratureLowpassed, quadratureFull, band, sample
            );
            const float mid = midGains[band] * bandSample(midLowpassed, band, sample, delayedMid) + recoveredMid;
            const float side = sideGains[band] * bandSample(sideLowpassed, band, sample, delayedSide);
            const float bandLeft = mid + side;
            const float bandRight = mid - side;
            const float toRight = std::max(pans[band], 0.0F);
            const float toLeft = std::max(-pans[band], 0.0F);
            left += bandLeft * (1.0F - toRight) + bandRight * toLeft;
            right += bandRight * (1.0F - toLeft) + bandLeft * toRight;
        }
        if (fullBandActive) {
            applyFullBand(left, right, fullBandMid, fullBandSide);
        }
        outputLeft[sample] = left * outputGain - delta * dryLeft;
        outputRight[sample] = right * outputGain - delta * dryRight;
    }
}

/// Mixes a partition sample by sample while one or more control glides are in progress.
void MultibandImager::mixSmoothingPartition(
    const bool stereo,
    const bool centred,
    const bool unsoloed,
    const bool recovering,
    const bool needsSoloDry
)
{
    const auto delayedLeft = channelSamples(delayedBlock, 0);
    const auto outputLeft = channelSamples(outputBlock, 0);
    const auto delayedRight = channelSamples(delayedBlock, stereo ? 1 : 0);
    const auto outputRight = channelSamples(outputBlock, stereo ? 1 : 0);
    BandGains midGains {};
    BandGains sideGains {};
    BandGains recoveryGains {};
    BandGains solos {};
    BandPans pans {};
    // A panned sum skips the full-band conversion only while the stage stays at unity for the whole partition.
    const bool fullBandActive = !isFullBandNeutral();
    for (std::size_t sample = 0; sample < outputLeft.size(); ++sample) {
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            midGains[band] = midGainSmoothers[band].getNextValue();
            const float sourceSideGain = sideGainSmoothers[band].getNextValue();
            const float width = widthSmoothers[band].getNextValue();
            const float recovery = recovering ? recoverySmoothers[band].getNextValue() : 0.0F;
            sideGains[band] = sourceSideGain * width;
            recoveryGains[band] = sourceSideGain * recovery * std::max(0.0F, 1.0F - width);
            pans[band] = panSmoothers[band].getNextValue();
            solos[band] = soloSmoothers[band].getNextValue();
        }
        if (!unsoloed) {
            applySoloGains(midGains, sideGains, recoveryGains, solos);
        }
        const float fullBandMid = fullBandMidSmoother.getNextValue();
        const float fullBandSide = fullBandSideSmoother.getNextValue();
        const float outputGain = outputGainSmoother.getNextValue();
        const float delta = deltaSmoother.getNextValue();
        if (!stereo) {
            const float dry
                = needsSoloDry ? sumBands(solos, midLowpassed, sample, delayedLeft[sample]) : delayedLeft[sample];
            outputLeft[sample]
                = sumBands(midGains, midLowpassed, sample, delayedLeft[sample]) * fullBandMid * outputGain
                - delta * dry;
            continue;
        }
        const float delayedMid = (delayedLeft[sample] + delayedRight[sample]) * 0.5F;
        const float delayedSide = (delayedLeft[sample] - delayedRight[sample]) * 0.5F;
        // What delta subtracts: the delayed input, or with solos only its heard bands.
        float dryLeft = delayedLeft[sample];
        float dryRight = delayedRight[sample];
        if (needsSoloDry) {
            const float dryMid = sumBands(solos, midLowpassed, sample, delayedMid);
            const float drySide = sumBands(solos, sideLowpassed, sample, delayedSide);
            dryLeft = dryMid + drySide;
            dryRight = dryMid - drySide;
        }
        if (centred) {
            const float recoveredMid
                = recoveredMidSum(recovering, recoveryGains, quadratureLowpassed, quadratureFull, sample);
            // The centred sum is already Mid and Side, and multiplying by unity full-band gains is exact.
            const float mid = (sumBands(midGains, midLowpassed, sample, delayedMid) + recoveredMid) * fullBandMid;
            const float side = sumBands(sideGains, sideLowpassed, sample, delayedSide) * fullBandSide;
            outputLeft[sample] = (mid + side) * outputGain - delta * dryLeft;
            outputRight[sample] = (mid - side) * outputGain - delta * dryRight;
            continue;
        }
        float left = 0.0F;
        float right = 0.0F;
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            const float recoveredMid = recoveredBandSample(
                recovering, recoveryGains[band], quadratureLowpassed, quadratureFull, band, sample
            );
            const float mid = midGains[band] * bandSample(midLowpassed, band, sample, delayedMid) + recoveredMid;
            const float side = sideGains[band] * bandSample(sideLowpassed, band, sample, delayedSide);
            const float bandLeft = mid + side;
            const float bandRight = mid - side;
            // Panning right by p keeps 1 - p of the left in the left and moves p of it to the right,
            // and panning left mirrors that, so only one of the two amounts is ever nonzero.
            const float toRight = std::max(pans[band], 0.0F);
            const float toLeft = std::max(-pans[band], 0.0F);
            left += bandLeft * (1.0F - toRight) + bandRight * toLeft;
            right += bandRight * (1.0F - toLeft) + bandLeft * toRight;
        }
        if (fullBandActive) {
            applyFullBand(left, right, fullBandMid, fullBandSide);
        }
        outputLeft[sample] = left * outputGain - delta * dryLeft;
        outputRight[sample] = right * outputGain - delta * dryRight;
    }
}

/// Measures the existing band signals with copies of the control glides, leaving audio arithmetic unchanged.
/// This runs only with visible meters and adds no filter bank, allocations, or cross-thread locks.
void MultibandImager::updateCorrelationPartition()
{
    const bool recovering = isRecoveryActive();
    const bool stereo = channelCount == 2;
    const bool anySmoothing = anyBandSmoothing(midGainSmoothers) || anyBandSmoothing(sideGainSmoothers)
        || anyBandSmoothing(widthSmoothers) || (recovering && anyBandSmoothing(recoverySmoothers))
        || anyBandSmoothing(panSmoothers) || anyBandSmoothing(soloSmoothers) || fullBandMidSmoother.isSmoothing()
        || fullBandSideSmoother.isSmoothing();
    if (anySmoothing) {
        updateSmoothingCorrelationPartition(stereo, recovering);
    } else {
        updateSettledCorrelationPartition(stereo, recovering);
    }
    correlation.publish();
}

/// Accumulates band and full-band correlation over a partition when every metered control glide has settled.
/// The full-band meter sums the panned bands and applies the full-band stage, before output gain and Delta.
void MultibandImager::updateSettledCorrelationPartition(const bool stereo, const bool recovering)
{
    const float fullBandMid = fullBandMidSmoother.getCurrentValue();
    const float fullBandSide = stereo ? fullBandSideSmoother.getCurrentValue() : 0.0F;
    const auto delayedLeft = channelSamples(delayedBlock, 0);
    const auto delayedRight = channelSamples(delayedBlock, stereo ? 1 : 0);
    BandGains midWeights {};
    BandGains sideWeights {};
    BandGains recoveryWeights {};
    BandGains toRightWeights {};
    BandGains toLeftWeights {};
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        const float audible = soloSmoothers[band].getCurrentValue();
        const float sideGain = sideGainSmoothers[band].getCurrentValue();
        const float width = widthSmoothers[band].getCurrentValue();
        const float recovery = recovering ? recoverySmoothers[band].getCurrentValue() : 0.0F;
        const float pan = panSmoothers[band].getCurrentValue();
        midWeights[band] = midGainSmoothers[band].getCurrentValue() * audible;
        sideWeights[band] = stereo ? sideGain * width * audible : 0.0F;
        recoveryWeights[band] = sideGain * audible * recovery * std::max(0.0F, 1.0F - width);
        toRightWeights[band] = stereo ? std::max(pan, 0.0F) : 0.0F;
        toLeftWeights[band] = stereo ? std::max(-pan, 0.0F) : 0.0F;
    }
    for (std::size_t sample = 0; sample < delayedLeft.size(); ++sample) {
        const float delayedMid = stereo ? (delayedLeft[sample] + delayedRight[sample]) * 0.5F : delayedLeft[sample];
        const float delayedSide = stereo ? (delayedLeft[sample] - delayedRight[sample]) * 0.5F : 0.0F;
        float sumLeft = 0.0F;
        float sumRight = 0.0F;
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            const float mid = midWeights[band] * bandSample(midLowpassed, band, sample, delayedMid)
                + recoveredBandSample(
                                  recovering, recoveryWeights[band], quadratureLowpassed, quadratureFull, band, sample
                );
            const float side = stereo ? sideWeights[band] * bandSample(sideLowpassed, band, sample, delayedSide) : 0.0F;
            const float left = mid + side;
            const float right = mid - side;
            const float toRight = toRightWeights[band];
            const float toLeft = toLeftWeights[band];
            const float pannedLeft = left * (1.0F - toRight) + right * toLeft;
            const float pannedRight = right * (1.0F - toLeft) + left * toRight;
            correlation.push(band, pannedLeft, pannedRight);
            sumLeft += pannedLeft;
            sumRight += pannedRight;
        }
        applyFullBand(sumLeft, sumRight, fullBandMid, fullBandSide);
        correlation.push(FULL_BAND_METER, sumLeft, sumRight);
    }
}

/// Accumulates band and full-band correlation with copies of the active control glides,
/// preserving audio smoother state.
void MultibandImager::updateSmoothingCorrelationPartition(const bool stereo, const bool recovering)
{
    auto fullBandMid = fullBandMidSmoother;
    auto fullBandSide = fullBandSideSmoother;
    const auto delayedLeft = channelSamples(delayedBlock, 0);
    const auto delayedRight = channelSamples(delayedBlock, stereo ? 1 : 0);
    auto midGains = midGainSmoothers;
    auto sideGains = sideGainSmoothers;
    auto widths = widthSmoothers;
    auto recoveries = recoverySmoothers;
    auto pans = panSmoothers;
    auto solos = soloSmoothers;
    for (std::size_t sample = 0; sample < delayedLeft.size(); ++sample) {
        const float delayedMid = stereo ? (delayedLeft[sample] + delayedRight[sample]) * 0.5F : delayedLeft[sample];
        const float delayedSide = stereo ? (delayedLeft[sample] - delayedRight[sample]) * 0.5F : 0.0F;
        const float fullBandMidGain = fullBandMid.getNextValue();
        const float fullBandSideGain = fullBandSide.getNextValue();
        float sumLeft = 0.0F;
        float sumRight = 0.0F;
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            const float audible = solos[band].getNextValue();
            const float sideGain = sideGains[band].getNextValue();
            const float width = widths[band].getNextValue();
            const float recovery = recovering ? recoveries[band].getNextValue() : 0.0F;
            const float recoveryWeight = sideGain * audible * recovery * std::max(0.0F, 1.0F - width);
            const float mid
                = midGains[band].getNextValue() * audible * bandSample(midLowpassed, band, sample, delayedMid)
                + recoveredBandSample(recovering, recoveryWeight, quadratureLowpassed, quadratureFull, band, sample);
            const float pan = pans[band].getNextValue();
            const float side
                = stereo ? sideGain * width * audible * bandSample(sideLowpassed, band, sample, delayedSide) : 0.0F;
            const float left = mid + side;
            const float right = mid - side;
            const float toRight = stereo ? std::max(pan, 0.0F) : 0.0F;
            const float toLeft = stereo ? std::max(-pan, 0.0F) : 0.0F;
            const float pannedLeft = left * (1.0F - toRight) + right * toLeft;
            const float pannedRight = right * (1.0F - toLeft) + left * toRight;
            correlation.push(band, pannedLeft, pannedRight);
            sumLeft += pannedLeft;
            sumRight += pannedRight;
        }
        applyFullBand(sumLeft, sumRight, fullBandMidGain, stereo ? fullBandSideGain : 0.0F);
        correlation.push(FULL_BAND_METER, sumLeft, sumRight);
    }
}

/// Computes ordinary and active recovery outputs from the current raw signal histories.
void MultibandImager::convolvePartition(const bool stereo, const bool crossfade)
{
    lowpassSignal(midConvolver, midLowpassed, crossfade);
    if (stereo) {
        lowpassSignal(sideConvolver, sideLowpassed, crossfade);
        if (isRecoveryActive()) {
            lowpassSignal(sideConvolver, quadratureLowpassed, crossfade, QUADRATURE_FIRST_KERNEL);
            convolveSignal(sideConvolver, QUADRATURE_FULL_KERNEL, quadratureFull, crossfade);
        }
    }
}

/// Copies neutral delayed output or clears settled Delta, advancing every ineffective control glide.
void MultibandImager::copyNeutralPartition()
{
    if (channelCount == 1) {
        for (auto& side : sideGainSmoothers) {
            side.skip(PARTITION_SIZE);
        }
        for (auto& pan : panSmoothers) {
            pan.skip(PARTITION_SIZE);
        }
        fullBandSideSmoother.skip(PARTITION_SIZE);
    }
    for (auto& recovery : recoverySmoothers) {
        recovery.skip(PARTITION_SIZE);
    }
    for (auto& width : widthSmoothers) {
        width.skip(PARTITION_SIZE);
    }
    if (isDeltaSettled(0.0F)) {
        for (int channel = 0; channel < channelCount; ++channel) {
            outputBlock.copyFrom(channel, 0, delayedBlock, channel, 0, PARTITION_SIZE);
        }
        return;
    }
    outputBlock.clear();
}

/// Processes one full input partition into the output partition.
/// The raw input is delayed by the kernel half length to line up with the kernel outputs.
/// Exact neutral copy or silent Delta can skip output convolutions, but still advances raw histories,
/// inactive control glides, and coherent kernel publication. Visible correlation always needs the band outputs.
void MultibandImager::processPartition()
{
    const auto ringMask = static_cast<std::size_t>(halfLength - 1);
    std::size_t position = 0;
    for (int channel = 0; channel < channelCount; ++channel) {
        const auto ring = channelSamples(delayLine, channel);
        const auto input = channelSamples(inputBlock, channel);
        const auto delayed = channelSamples(delayedBlock, channel);
        position = static_cast<std::size_t>(delayPosition);
        for (std::size_t sample = 0; sample < input.size(); ++sample) {
            delayed[sample] = ring[position];
            ring[position] = input[sample];
            position = (position + 1) & ringMask;
        }
    }
    delayPosition = static_cast<int>(position);

    const bool stereo = channelCount == 2;
    const auto left = channelSamples(inputBlock, 0);
    if (stereo) {
        const auto right = channelSamples(inputBlock, 1);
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

    const bool neutralCopy = isNeutral() && (isDeltaSettled(0.0F) || isDeltaSettled(1.0F));
    const bool crossfade = switchPending.load(std::memory_order_acquire);
    // Every partition keeps raw histories warm. Only output convolutions are optional on the neutral-copy path.
    if (!neutralCopy || correlationEnabled) {
        convolvePartition(stereo, crossfade);
    }
    if (crossfade) {
        activeSlot = 1 - activeSlot;
        publishedActiveSlot.store(activeSlot, std::memory_order_release);
        switchPending.store(false, std::memory_order_release);
    }

    // At neutral settings the processed output is the delayed input itself,
    // so the output is that copy, or exact silence in delta mode.
    if (correlationEnabled) {
        updateCorrelationPartition();
    }
    if (neutralCopy) {
        copyNeutralPartition();
        return;
    }
    mixPartition(channelCount);
}
}  // namespace esgrove::image_control
