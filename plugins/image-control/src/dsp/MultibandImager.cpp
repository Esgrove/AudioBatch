/// Implements MultibandImager.
/// The audio callback buffers the input into partitions for the shared linear-phase bank,
/// which delays it by the kernel half length and retains raw Mid/Side convolution history even
/// when the neutral-copy path needs no filter outputs.
/// Active processing requests the required filter outputs and mixes the bands with smoothed controls.

#include "dsp/MultibandImager.h"

#include "dsp/BandCorrelation.h"
#include "Parameters.h"
#include "shared/dsp/CrossoverDesign.h"
#include "shared/dsp/LinearPhaseBank.h"
#include "shared/dsp/LinkwitzRileySplitter.h"
#include "shared/dsp/SmoothedGain.h"
#include "shared/dsp/StereoMoments.h"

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
    const plugin_shared::LowpassSignals& lowpassed,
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
    const plugin_shared::LowpassSignals& lowpassed,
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
    const plugin_shared::LowpassSignals& lowpassed,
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
    const plugin_shared::LowpassSignals& lowpassed,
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
    return activeMode;
}

/// Returns the tail of the requested phase mode. Call it from the audio thread or while processing is stopped.
double MultibandImager::getTailLengthSeconds() const noexcept
{
    return getTailLengthSeconds(requestedMode);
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
    return getLatencySamples(requestedMode);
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
    activeMode = mode;
    requestedMode = mode;
    activeSlope = slope;
    requestedSlope = slope;
    switchFadeSamples = std::max(1, static_cast<int>(std::lround(sampleRate * PHASE_SWITCH_FADE_SECONDS)));

    delayedBlock.setSize(channelCount, PARTITION_SIZE);
    inputBlock.setSize(channelCount, PARTITION_SIZE);
    outputBlock.setSize(channelCount, PARTITION_SIZE);

    const auto partitionSamples = static_cast<std::size_t>(PARTITION_SIZE);
    for (auto* lowpasses : {&bands.midLowpassed, &bands.sideLowpassed, &bands.quadratureLowpassed}) {
        for (auto& lowpassed : *lowpasses) {
            lowpassed.assign(partitionSamples, 0.0F);
        }
    }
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
    activeMode = requestedMode;
    activeSlope = requestedSlope;
    switchStage = PhaseSwitchStage::steady;
    switchFadePosition = 0;
    minimumSplit.setSlope(activeSlope);
    minimumSplit.reset();
    linearBank.reset();
    delayedBlock.clear();
    inputBlock.clear();
    outputBlock.clear();
    for (auto& lowpassed : bands.quadratureLowpassed) {
        std::ranges::fill(lowpassed, 0.0F);
    }
    std::ranges::fill(bands.quadratureFull, 0.0F);
    for (auto& width : widthSmoothers) {
        width.setCurrentAndTargetValue(width.getTargetValue());
    }
    for (auto& recovery : recoverySmoothers) {
        recovery.setCurrentAndTargetValue(recovery.getTargetValue());
    }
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
    if (activeMode == plugin_shared::PhaseMode::linear) {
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
    requestedMode = mode;
    requestedSlope = slope;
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
    int done = 0;
    while (done < samples) {
        const int length = beginSwitchSegment(samples - done);
        if (switchStage == PhaseSwitchStage::fadingIn) {
            applySwitchFade(buffer, channels, done, length, true);
        }
        if (activeMode == plugin_shared::PhaseMode::minimum) {
            processMinimum(buffer, channels, done, length);
        } else {
            processLinear(buffer, channels, done, length);
        }
        if (switchStage == PhaseSwitchStage::fadingOut) {
            applySwitchFade(buffer, channels, done, length, false);
        }
        done += length;
        advanceSwitch(length);
    }
    for (int channel = channels; channel < buffer.getNumChannels(); ++channel) {
        buffer.clear(channel, 0, samples);
    }
}

/// Starts the fade-out of a requested change of the phase mode or the slope,
/// and returns how many of the remaining samples of a block the current stage of a switch covers:
/// all of them while steady, and at most the rest of the current fade otherwise.
/// A slope change matters only in minimum-phase mode, so it starts no switch in linear-phase mode.
int MultibandImager::beginSwitchSegment(const int remaining)
{
    const bool switchRequested = requestedMode != activeMode
        || (activeMode == plugin_shared::PhaseMode::minimum && requestedSlope != activeSlope);
    if (switchStage == PhaseSwitchStage::steady && switchRequested) {
        switchStage = PhaseSwitchStage::fadingOut;
        switchFadePosition = 0;
    }
    if (switchStage == PhaseSwitchStage::steady) {
        return remaining;
    }
    return std::min(remaining, switchFadeSamples - switchFadePosition);
}

/// Advances the switch fade by the samples just processed.
/// A finished fade-out switches to the requested path and starts its fade-in,
/// and a finished fade-in ends the switch.
void MultibandImager::advanceSwitch(const int length)
{
    if (switchStage == PhaseSwitchStage::steady) {
        return;
    }
    switchFadePosition += length;
    if (switchFadePosition < switchFadeSamples) {
        return;
    }
    if (switchStage == PhaseSwitchStage::fadingOut) {
        switchPath();
        switchStage = PhaseSwitchStage::fadingIn;
    } else {
        switchStage = PhaseSwitchStage::steady;
    }
    switchFadePosition = 0;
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

/// Applies one part of the switch fade to part of a block: rising from silence or falling to it,
/// continuing from the samples of the fade already applied.
void MultibandImager::applySwitchFade(
    juce::AudioBuffer<float>& buffer,
    const int channels,
    const int start,
    const int length,
    const bool rising
) const
{
    const float step = 1.0F / static_cast<float>(switchFadeSamples);
    for (int sample = 0; sample < length; ++sample) {
        const float progress = static_cast<float>(switchFadePosition + sample + 1) * step;
        const float gain = rising ? progress : 1.0F - progress;
        for (int channel = 0; channel < channels; ++channel) {
            buffer.setSample(channel, start + sample, buffer.getSample(channel, start + sample) * gain);
        }
    }
}

/// Switches the output to the requested phase mode and slope while it is silent between the switch fades.
/// Clears the history of both paths, so the new path starts from the faded-in input,
/// and starts a new linear-phase partition, so the control glides of the new path start without delay.
void MultibandImager::switchPath()
{
    activeMode = requestedMode;
    activeSlope = requestedSlope;
    minimumSplit.setSlope(activeSlope);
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
            recovery.skip(static_cast<int>(partitionLength));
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
    const auto delayedLeft = channelSamples(delayedBlock, 0).first(partitionLength);
    const auto outputLeft = channelSamples(outputBlock, 0).first(partitionLength);
    // Mono input has no Side, so only the full-band Mid acts. Multiplying by its unity value is exact.
    const float fullBandMid = fullBandMidSmoother.getCurrentValue();
    for (std::size_t sample = 0; sample < outputLeft.size(); ++sample) {
        const float dry
            = needsSoloDry ? sumBands(solos, bands.midLowpassed, sample, delayedLeft[sample]) : delayedLeft[sample];
        outputLeft[sample]
            = sumBands(midGains, bands.midLowpassed, sample, delayedLeft[sample]) * fullBandMid * outputGain
            - delta * dry;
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
    const auto delayedLeft = channelSamples(delayedBlock, 0).first(partitionLength);
    const auto delayedRight = channelSamples(delayedBlock, 1).first(partitionLength);
    const auto outputLeft = channelSamples(outputBlock, 0).first(partitionLength);
    const auto outputRight = channelSamples(outputBlock, 1).first(partitionLength);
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
                const float dryMid = sumBands(solos, bands.midLowpassed, sample, delayedMid);
                const float drySide = sumBands(solos, bands.sideLowpassed, sample, delayedSide);
                dryLeft = dryMid + drySide;
                dryRight = dryMid - drySide;
            }
            const float recoveredMid
                = recoveredMidSum(recovering, recoveryGains, bands.quadratureLowpassed, bands.quadratureFull, sample);
            // The centred sum is already Mid and Side, and multiplying by unity full-band gains is exact.
            const float mid = (sumBands(midGains, bands.midLowpassed, sample, delayedMid) + recoveredMid) * fullBandMid;
            const float side = sumBands(sideGains, bands.sideLowpassed, sample, delayedSide) * fullBandSide;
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
            const float dryMid = sumBands(solos, bands.midLowpassed, sample, delayedMid);
            const float drySide = sumBands(solos, bands.sideLowpassed, sample, delayedSide);
            dryLeft = dryMid + drySide;
            dryRight = dryMid - drySide;
        }
        float left = 0.0F;
        float right = 0.0F;
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            const float recoveredMid = recoveredBandSample(
                recovering, recoveryGains[band], bands.quadratureLowpassed, bands.quadratureFull, band, sample
            );
            const float mid = midGains[band] * bandSample(bands.midLowpassed, band, sample, delayedMid) + recoveredMid;
            const float side = sideGains[band] * bandSample(bands.sideLowpassed, band, sample, delayedSide);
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
    const auto delayedLeft = channelSamples(delayedBlock, 0).first(partitionLength);
    const auto outputLeft = channelSamples(outputBlock, 0).first(partitionLength);
    const auto delayedRight = channelSamples(delayedBlock, stereo ? 1 : 0).first(partitionLength);
    const auto outputRight = channelSamples(outputBlock, stereo ? 1 : 0).first(partitionLength);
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
                = needsSoloDry ? sumBands(solos, bands.midLowpassed, sample, delayedLeft[sample]) : delayedLeft[sample];
            outputLeft[sample]
                = sumBands(midGains, bands.midLowpassed, sample, delayedLeft[sample]) * fullBandMid * outputGain
                - delta * dry;
            continue;
        }
        const float delayedMid = (delayedLeft[sample] + delayedRight[sample]) * 0.5F;
        const float delayedSide = (delayedLeft[sample] - delayedRight[sample]) * 0.5F;
        // What delta subtracts: the delayed input, or with solos only its heard bands.
        float dryLeft = delayedLeft[sample];
        float dryRight = delayedRight[sample];
        if (needsSoloDry) {
            const float dryMid = sumBands(solos, bands.midLowpassed, sample, delayedMid);
            const float drySide = sumBands(solos, bands.sideLowpassed, sample, delayedSide);
            dryLeft = dryMid + drySide;
            dryRight = dryMid - drySide;
        }
        if (centred) {
            const float recoveredMid
                = recoveredMidSum(recovering, recoveryGains, bands.quadratureLowpassed, bands.quadratureFull, sample);
            // The centred sum is already Mid and Side, and multiplying by unity full-band gains is exact.
            const float mid = (sumBands(midGains, bands.midLowpassed, sample, delayedMid) + recoveredMid) * fullBandMid;
            const float side = sumBands(sideGains, bands.sideLowpassed, sample, delayedSide) * fullBandSide;
            outputLeft[sample] = (mid + side) * outputGain - delta * dryLeft;
            outputRight[sample] = (mid - side) * outputGain - delta * dryRight;
            continue;
        }
        float left = 0.0F;
        float right = 0.0F;
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            const float recoveredMid = recoveredBandSample(
                recovering, recoveryGains[band], bands.quadratureLowpassed, bands.quadratureFull, band, sample
            );
            const float mid = midGains[band] * bandSample(bands.midLowpassed, band, sample, delayedMid) + recoveredMid;
            const float side = sideGains[band] * bandSample(bands.sideLowpassed, band, sample, delayedSide);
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
    const auto delayedLeft = channelSamples(delayedBlock, 0).first(partitionLength);
    const auto delayedRight = channelSamples(delayedBlock, stereo ? 1 : 0).first(partitionLength);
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
            const float mid
                = midWeights[band] * bandSample(bands.midLowpassed, band, sample, delayedMid)
                + recoveredBandSample(
                      recovering, recoveryWeights[band], bands.quadratureLowpassed, bands.quadratureFull, band, sample
                );
            const float side
                = stereo ? sideWeights[band] * bandSample(bands.sideLowpassed, band, sample, delayedSide) : 0.0F;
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
    const auto delayedLeft = channelSamples(delayedBlock, 0).first(partitionLength);
    const auto delayedRight = channelSamples(delayedBlock, stereo ? 1 : 0).first(partitionLength);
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
                = midGains[band].getNextValue() * audible * bandSample(bands.midLowpassed, band, sample, delayedMid)
                + recoveredBandSample(
                      recovering, recoveryWeight, bands.quadratureLowpassed, bands.quadratureFull, band, sample
                );
            const float pan = pans[band].getNextValue();
            const float side = stereo
                ? sideGain * width * audible * bandSample(bands.sideLowpassed, band, sample, delayedSide)
                : 0.0F;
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

/// Copies neutral delayed output or clears settled Delta, advancing every ineffective control glide.
void MultibandImager::copyNeutralPartition()
{
    if (channelCount == 1) {
        for (auto& side : sideGainSmoothers) {
            side.skip(static_cast<int>(partitionLength));
        }
        for (auto& pan : panSmoothers) {
            pan.skip(static_cast<int>(partitionLength));
        }
        fullBandSideSmoother.skip(static_cast<int>(partitionLength));
    }
    for (auto& recovery : recoverySmoothers) {
        recovery.skip(static_cast<int>(partitionLength));
    }
    for (auto& width : widthSmoothers) {
        width.skip(static_cast<int>(partitionLength));
    }
    if (isDeltaSettled(0.0F)) {
        for (int channel = 0; channel < channelCount; ++channel) {
            outputBlock.copyFrom(channel, 0, delayedBlock, channel, 0, static_cast<int>(partitionLength));
        }
        return;
    }
    outputBlock.clear();
}

/// Processes one full input partition into the output partition.
/// The bank delays the raw input by the kernel half length to line up with the kernel outputs.
/// Exact neutral copy or silent Delta can skip output convolutions,
/// but the bank still advances raw histories and coherent kernel publication.
/// Visible correlation always needs the band outputs.
void MultibandImager::processPartition()
{
    const bool neutralCopy = isNeutral() && (isDeltaSettled(0.0F) || isDeltaSettled(1.0F));
    linearBank.processPartition(
        inputBlock,
        delayedBlock,
        {.lowpasses = !neutralCopy || correlationEnabled, .quadrature = isRecoveryActive()},
        bands
    );
    finishPartition(neutralCopy);
}

/// Mixes the band signals and the reference of the current partition into the output partition,
/// and measures correlation when the meters are visible.
/// At neutral settings the processed output is the reference itself,
/// so the output is that copy, or exact silence in delta mode, and the inactive control glides advance.
void MultibandImager::finishPartition(const bool neutralCopy)
{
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
