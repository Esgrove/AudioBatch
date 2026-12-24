/// Implements the MultibandImager lifecycle, its control setters, and its audio callback.
/// The audio callback buffers the input into partitions for the shared linear-phase bank,
/// which delays it by the kernel half length and retains raw Mid/Side convolution history even
/// when the neutral-copy path needs no filter outputs.
/// Active processing requests the required filter outputs, and MultibandImagerPartition.cpp mixes the bands.

#include "dsp/MultibandImager.h"

#include "dsp/BandCorrelation.h"
#include "Parameters.h"
#include "plugin-shared/dsp/BandRouting.h"
#include "plugin-shared/dsp/CrossoverDesign.h"
#include "plugin-shared/dsp/LinearPhaseBank.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/dsp/SmoothedGain.h"
#include "plugin-shared/dsp/StereoMoments.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <span>
#include <vector>

namespace esgrove::image_control
{
namespace
{
/// Returns whether a smoothed gain has settled at unity.
/// The bit-exact pass-through only needs the gain to have stopped gliding at its target:
/// the gain parameters snap targets near 0 dB to exactly 1, and the neutral path copies the delayed input
/// instead of multiplying by the gain, so this tolerance never reaches the output.
bool isSettledAtUnity(const plugin_shared::SmoothedGain& gain)
{
    return !gain.isSmoothing() && juce::approximatelyEqual(gain.getCurrentValue(), 1.0F);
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

}  // namespace

/// Creates an imager with every gain at unity, every pan at the centre, every band heard, and bypass off.
/// It must be prepared before processing.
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
    wetSmoother.setCurrentAndTargetValue(1.0F);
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

/// Returns the phase mode the output currently comes from.
/// Call it from the audio thread or while processing is stopped.
plugin_shared::PhaseMode MultibandImager::getPhaseMode() const noexcept
{
    return phaseSwitch.getActiveMode();
}

/// Returns the tail of the requested phase mode. Call it from the audio thread or while processing is stopped.
double MultibandImager::getTailLengthSeconds() const noexcept
{
    return getTailLengthSeconds(phaseSwitch.getRequestedMode());
}

/// Returns the maximum post-ringing of a phase mode after compensating for the plugin latency:
/// the kernel half length in linear-phase mode, and none in minimum-phase mode,
/// which reports zero latency and no tail like the other zero-latency IIR stages hosts expect.
/// Reads only what preparation sets, so the message thread may call it while processing runs.
double MultibandImager::getTailLengthSeconds(const plugin_shared::PhaseMode mode) const noexcept
{
    switch (mode) {
        case plugin_shared::PhaseMode::linear:
            return static_cast<double>(linearBank.getHalfLength()) / sampleRate;
        case plugin_shared::PhaseMode::minimum:
            return 0.0;
    }
    return 0.0;
}

/// Returns the crossovers of the kernels the audio thread currently uses.
/// Reads audio thread state, so call it from the audio thread or while processing is stopped.
Crossovers MultibandImager::getActiveCrossovers() const
{
    return linearBank.getActiveCrossovers();
}

/// Returns the latency of the requested phase mode in samples.
/// Call it from the audio thread or while processing is stopped.
int MultibandImager::getLatencySamples() const
{
    return getLatencySamples(phaseSwitch.getRequestedMode());
}

/// Returns the latency of a phase mode in samples for the prepared sample rate:
/// the kernel half length and one partition in linear-phase mode, and zero in minimum-phase mode.
/// Reads only what preparation sets, so the message thread may call it while processing runs.
int MultibandImager::getLatencySamples(const plugin_shared::PhaseMode mode) const
{
    switch (mode) {
        case plugin_shared::PhaseMode::linear:
            return linearBank.getLatencySamples();
        case plugin_shared::PhaseMode::minimum:
            return 0;
    }
    return linearBank.getLatencySamples();
}

/// Allocates every buffer for a sample rate and a mono or stereo channel count,
/// designs the kernels of the crossovers synchronously, prepares the minimum-phase split,
/// clears the signal history, and starts the bank's design thread.
/// Processing starts in the given phase mode and slope without a switch fade.
/// Gains, Width, Recover, pans, and solos jump to their current targets, so processing starts without a glide.
void MultibandImager::prepare(
    const double newSampleRate,
    const int newChannelCount,
    const Crossovers& crossovers,
    const plugin_shared::PhaseMode mode,
    const plugin_shared::CrossoverSlope slope
)
{
    release();

    sampleRate
        = std::isfinite(newSampleRate) && newSampleRate > 0.0 ? newSampleRate : plugin_shared::REFERENCE_SAMPLE_RATE;
    channelCount = std::clamp(newChannelCount, 1, 2);
    lastCrossoverInput = crossovers;
    orderedCrossovers = orderCrossovers(crossovers);
    linearBank.prepare(sampleRate, channelCount, orderedCrossovers);
    minimumSplit.prepare(sampleRate, orderedCrossovers, slope);
    phaseSwitch.prepare(sampleRate, mode, slope);

    delayedBlock.setSize(channelCount, PARTITION_SIZE);
    inputBlock.setSize(channelCount, PARTITION_SIZE);
    outputBlock.setSize(channelCount, PARTITION_SIZE);

    const auto partitionSamples = static_cast<std::size_t>(PARTITION_SIZE);
    for (auto* lowpasses :
         {&bands.midLowpassed, &bands.sideLowpassed, &bands.quadratureLowpassed, &bands.quadratureMidLowpassed})
    {
        for (auto& lowpassed : *lowpasses) {
            lowpassed.assign(partitionSamples, 0.0F);
        }
    }
    for (auto& routing : routingGlides) {
        for (auto* glide : {&routing.swap, &routing.invertLeft, &routing.invertRight}) {
            glide->reset(sampleRate, GAIN_SMOOTHING_SECONDS);
        }
    }
    bands.quadratureMidFull.assign(partitionSamples, 0.0F);
    bands.quadratureFull.assign(partitionSamples, 0.0F);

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
    wetSmoother.reset(sampleRate, GAIN_SMOOTHING_SECONDS);
    wetSmoother.setCurrentAndTargetValue(wetSmoother.getTargetValue());

    correlation.prepare(sampleRate);
    reset();
}

/// Stops the bank's design thread. Processing must not run again before the next prepare.
void MultibandImager::release()
{
    linearBank.release();
}

/// Clears delayed audio and filter history without changing parameters, kernels, or allocating,
/// and completes a pending change of the phase mode or the slope without a fade.
/// Call on the processing thread or while callbacks are stopped. The design thread never accesses these buffers.
void MultibandImager::reset() noexcept
{
    phaseSwitch.settle();
    minimumSplit.setSlope(phaseSwitch.getActiveSlope());
    linearBank.reset();
    delayedBlock.clear();
    inputBlock.clear();
    outputBlock.clear();
    for (auto& lowpassed : bands.quadratureMidLowpassed) {
        std::ranges::fill(lowpassed, 0.0F);
    }
    for (auto& lowpassed : bands.quadratureLowpassed) {
        std::ranges::fill(lowpassed, 0.0F);
    }
    for (auto& routing : routingGlides) {
        for (auto* glide : {&routing.swap, &routing.invertLeft, &routing.invertRight}) {
            glide->setCurrentAndTargetValue(glide->getTargetValue());
        }
    }
    std::ranges::fill(bands.quadratureMidFull, 0.0F);
    std::ranges::fill(bands.quadratureFull, 0.0F);
    for (auto& width : widthSmoothers) {
        width.setCurrentAndTargetValue(width.getTargetValue());
    }
    for (auto& recovery : recoverySmoothers) {
        recovery.setCurrentAndTargetValue(recovery.getTargetValue());
    }
    // The settled Recover targets engage the reference allpass at once, so the split starts settled,
    // as processing would leave it, whether the targets were set before preparation or since the last block.
    minimumSplit.setRecovering(channelCount == 2 && isRecoveryEngaged());
    minimumSplit.reset();
    blockPosition = 0;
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
    wetSmoother.setCurrentAndTargetValue(wetSmoother.getTargetValue());
}

/// Sets whether the minimum-phase output crossfades to the dry input.
/// Bypass in linear-phase mode glides every control to neutral instead,
/// which gives the delayed input bit for bit, so the crossfade jumps to its target there.
void MultibandImager::setBypassed(const bool bypassed)
{
    const float target = bypassed ? 0.0F : 1.0F;
    if (phaseSwitch.getActiveMode() == plugin_shared::PhaseMode::linear) {
        wetSmoother.setCurrentAndTargetValue(target);
        return;
    }
    wetSmoother.setTargetValue(target);
}

/// Enables metering on the audio thread. Re-enabling starts with fresh moments rather than stale audio.
void MultibandImager::setCorrelationEnabled(const bool enabled) noexcept
{
    if (enabled != correlationEnabled) {
        correlation.reset();
        correlationEnabled = enabled;
    }
}

/// Orders crossover frequencies only when the raw input changes and passes the ordered request to the bank.
/// During real-time playback the bank's design thread designs the new kernels,
/// and the audio thread crossfades to them when they are ready.
/// During offline rendering the calling audio thread designs the kernels itself,
/// so the output does not depend on thread timing.
void MultibandImager::setCrossovers(const Crossovers& crossovers, const bool offline)
{
    if (!exactCrossovers(crossovers, lastCrossoverInput)) {
        lastCrossoverInput = crossovers;
        orderedCrossovers = orderCrossovers(crossovers);
    }
    linearBank.setCrossovers(orderedCrossovers, offline);
    minimumSplit.setCrossovers(orderedCrossovers);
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

/// Requests a phase mode and a minimum-phase crossover slope.
/// The output switches to them with a fade at its next processed sample.
/// A slope change in linear-phase mode only takes effect
/// when minimum-phase mode is selected, so it needs no fade.
void MultibandImager::setPhase(const plugin_shared::PhaseMode mode, const plugin_shared::CrossoverSlope slope)
{
    phaseSwitch.request(mode, slope);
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

/// Aligns stereo switches with the start of the incoming host block within the buffered partition.
void MultibandImager::setRouting(const std::array<plugin_shared::BandRouting, BAND_COUNT>& routing)
{
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        routingGlides[band].set(routing[band], blockPosition);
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

/// Processes a block in place in the active phase mode.
/// A requested change of the phase mode, or of the slope in minimum-phase mode, fades the output out,
/// switches to the requested path with cleared history, and fades the input of that path in,
/// because the two paths are not time-aligned and the two slopes do not share filter states.
/// Channels beyond the prepared channel count are cleared.
void MultibandImager::process(juce::AudioBuffer<float>& buffer)
{
    if (!linearBank.isPrepared() || inputBlock.getNumSamples() < PARTITION_SIZE) {
        buffer.clear();
        return;
    }
    const int channels = std::min(buffer.getNumChannels(), channelCount);
    const int samples = buffer.getNumSamples();
    minimumSplit.setRecovering(channelCount == 2 && isRecoveryEngaged());
    if (phaseSwitch.getActiveMode() == plugin_shared::PhaseMode::minimum) {
        // The idle bank adopts finished kernels, so a switch to linear phase starts with the newest crossovers.
        linearBank.adoptPendingKernels();
    }
    int done = 0;
    while (done < samples) {
        const int length = phaseSwitch.beginSegment(samples - done);
        phaseSwitch.fadeInput(buffer, channels, done, length);
        if (phaseSwitch.getActiveMode() == plugin_shared::PhaseMode::minimum) {
            processMinimum(buffer, channels, done, length);
        } else {
            processLinear(buffer, channels, done, length);
        }
        phaseSwitch.fadeOutput(buffer, channels, done, length);
        done += length;
        if (phaseSwitch.advance(length)) {
            switchPath();
        }
    }
    for (int channel = channels; channel < buffer.getNumChannels(); ++channel) {
        buffer.clear(channel, 0, samples);
    }
}

/// Processes part of a block through the linear-phase bank.
/// The input goes into the current partition and the output comes from the previous one,
/// so any block size works, and a whole partition is processed whenever one fills up.
void MultibandImager::processLinear(
    juce::AudioBuffer<float>& buffer,
    const int channels,
    const int start,
    const int length
)
{
    int done = 0;
    while (done < length) {
        const int chunk = std::min(length - done, PARTITION_SIZE - blockPosition);
        for (int channel = 0; channel < channels; ++channel) {
            inputBlock.copyFrom(channel, blockPosition, buffer, channel, start + done, chunk);
            buffer.copyFrom(channel, start + done, outputBlock, channel, blockPosition, chunk);
        }
        blockPosition += chunk;
        done += chunk;
        if (blockPosition == PARTITION_SIZE) {
            processPartition();
            blockPosition = 0;
        }
    }
}

/// Processes part of a block through the minimum-phase split with zero latency, in chunks of at most one partition.
/// The split runs on every sample, so its filters stay current even while the mixing copies its reference.
/// The output crossfades to the dry input while bypassed, and a settled crossfade is exact at both ends.
void MultibandImager::processMinimum(
    juce::AudioBuffer<float>& buffer,
    const int channels,
    const int start,
    const int length
)
{
    int done = 0;
    while (done < length) {
        const int chunk = std::min(length - done, PARTITION_SIZE);
        for (int channel = 0; channel < channels; ++channel) {
            inputBlock.copyFrom(channel, 0, buffer, channel, start + done, chunk);
        }
        partitionLength = static_cast<std::size_t>(chunk);
        minimumSplit.process(inputBlock, channelCount, partitionLength, bands, delayedBlock);
        finishPartition(isNeutral() && (isDeltaSettled(0.0F) || isDeltaSettled(1.0F)));
        const bool wetSettled = !wetSmoother.isSmoothing();
        const float wet = wetSmoother.getCurrentValue();
        if (wetSettled && juce::exactlyEqual(wet, 1.0F)) {
            for (int channel = 0; channel < channels; ++channel) {
                buffer.copyFrom(channel, start + done, outputBlock, channel, 0, chunk);
            }
        } else if (!wetSettled) {
            for (int sample = 0; sample < chunk; ++sample) {
                const float weight = wetSmoother.getNextValue();
                for (int channel = 0; channel < channels; ++channel) {
                    const float dry = inputBlock.getSample(channel, sample);
                    const float processed = outputBlock.getSample(channel, sample);
                    buffer.setSample(channel, start + done + sample, weight * processed + (1.0F - weight) * dry);
                }
            }
        }
        done += chunk;
    }
    partitionLength = PARTITION_SIZE;
}

/// Switches the output to the requested phase mode and slope while it is silent between the switch fades.
/// Clears the history of both paths, so the new path starts from the faded-in input,
/// and starts a new linear-phase partition, so the control glides of the new path start without delay.
void MultibandImager::switchPath()
{
    minimumSplit.setSlope(phaseSwitch.getActiveSlope());
    minimumSplit.reset();
    linearBank.reset();
    delayedBlock.clear();
    inputBlock.clear();
    outputBlock.clear();
    blockPosition = 0;
    wetSmoother.setCurrentAndTargetValue(wetSmoother.getTargetValue());
    correlation.reset();
}

/// Returns whether every pan has settled exactly at the centre, so the bands need no panning.
bool MultibandImager::isCentred() const
{
    return std::ranges::all_of(panSmoothers, isSettledAtCentre);
}

/// A pending switch needs the split signals even if it starts midway through a partition.
bool MultibandImager::isRoutingActive() const
{
    return channelCount == 2 && std::ranges::any_of(routingGlides, [](const auto& routing) {
               return routing.moving() || !routing.current().neutral();
           });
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
        && isUnsoloed() && isFullBandNeutral() && !isRoutingActive()
        && (channelCount == 1
            || (std::ranges::all_of(sideGainSmoothers, isSettledAtUnity)
                && std::ranges::all_of(widthSmoothers, isSettledAtUnity) && isCentred()));
}

/// Reports whether any band's current or target Recover is above zero,
/// so the minimum-phase split passes Mid and Side through the reference allpass that recovery needs.
bool MultibandImager::isRecoveryEngaged() const
{
    return std::ranges::any_of(recoverySmoothers, [](const plugin_shared::SmoothedGain& recovery) {
        return recovery.getCurrentValue() > 0.0F || recovery.getTargetValue() > 0.0F;
    });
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
}  // namespace esgrove::image_control
