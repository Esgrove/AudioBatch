/// Implements MidSideStrip: the per-sample stages of MS Control's single-band processing,
/// their exact neutral shortcuts, and the glides that make every control change click-free.

#include "dsp/MidSideStrip.h"

#include "dsp/QuadratureAllpass.h"
#include "Parameters.h"
#include "shared/dsp/SmoothedGain.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <algorithm>
#include <array>
#include <cstddef>
#include <functional>
#include <span>
#include <utility>

namespace esgrove::ms_control
{
namespace
{
/// Returns whether a value is exactly one, which lets a stage skip a multiplication and stay bit-exact.
bool isUnity(const float value)
{
    return juce::exactlyEqual(value, 1.0F);
}

/// Returns whether a value is exactly zero.
bool isZero(const float value)
{
    return juce::exactlyEqual(value, 0.0F);
}

/// Returns the glide target of a switch, 1 while it is on and 0 while it is off.
float switchWeight(const bool enabled)
{
    return enabled ? 1.0F : 0.0F;
}

/// Returns the glide target of a polarity, -1 while it is inverted and 1 otherwise.
float polarity(const bool inverted)
{
    return inverted ? -1.0F : 1.0F;
}

/// Trades the channels by the swap weight. A settled swap moves the samples, so it stays bit-exact.
void applySwap(const StripValues& values, float& left, float& right)
{
    if (isZero(values.swap)) {
        return;
    }
    if (isUnity(values.swap)) {
        std::swap(left, right);
        return;
    }
    const float keep = 1.0F - values.swap;
    const float swappedLeft = keep * left + values.swap * right;
    right = keep * right + values.swap * left;
    left = swappedLeft;
}

/// Applies the polarity of each channel after the swap. A polarity of exactly 1 leaves its channel untouched.
void applyPolarities(const StripValues& values, float& left, float& right)
{
    if (!isUnity(values.leftPolarity)) {
        left *= values.leftPolarity;
    }
    if (!isUnity(values.rightPolarity)) {
        right *= values.rightPolarity;
    }
}

/// Returns the weighted blend of an unfiltered and a filtered sample. A settled weight returns either exactly.
float blendFiltered(const float weight, const float unfiltered, const float filtered)
{
    if (isUnity(weight)) {
        return filtered;
    }
    if (isZero(weight)) {
        return unfiltered;
    }
    return (1.0F - weight) * unfiltered + weight * filtered;
}

/// Applies the Mid and Side gains, Width, and recovery to one sample and joins it back into left and right.
/// Recovery adds the quadrature Side, scaled by the recovery amount and the Side that Width below 1 removes,
/// to Mid, while Mid and the ordinary Side pass through the reference paths with the same phase response.
/// Converting to Mid/Side and back is not bit-exact,
/// so it is skipped while the gains and Width are exactly at unity and recovery is disengaged.
void applyMidSide(const StripValues& values, const FilteredSample& filtered, float& left, float& right)
{
    const bool recovering = !isZero(values.allpass) || !isZero(values.recovery);
    if (!recovering && isUnity(values.midGain) && isUnity(values.sideGain) && isUnity(values.width)) {
        return;
    }
    const float sourceMid = blendFiltered(values.allpass, filtered.mid, filtered.referenceMid);
    const float sourceSide = blendFiltered(values.allpass, filtered.side, filtered.referenceSide);
    float mid = sourceMid * values.midGain;
    if (recovering) {
        mid += values.recovery * std::max(0.0F, 1.0F - values.width) * values.sideGain * filtered.quadratureSide;
    }
    const float side = sourceSide * (values.sideGain * values.width);
    left = mid + side;
    right = mid - side;
}

/// Pans one sample. The channel away from the pan direction is attenuated by the pan amount,
/// and the transferring law adds what it removed to the receiving channel, as ImageControl does.
/// The Balance law only attenuates, and the transfer weight crossfades between the two laws.
void applyPan(const StripValues& values, float& left, float& right)
{
    if (values.pan > 0.0F) {
        const float moved = values.pan * left;
        left *= 1.0F - values.pan;
        right += values.transfer * moved;
    } else if (values.pan < 0.0F) {
        const float amount = -values.pan;
        const float moved = amount * right;
        right *= 1.0F - amount;
        left += values.transfer * moved;
    }
}

/// Mixes the Listen selection of one output channel from the processed channel,
/// the processed Mid and Side, and the processed signal minus the input.
/// Listen Stereo, settled, passes the processed channel through unchanged.
float listenSample(const StripValues& values, const float processed, const float mid, const float side, const float dry)
{
    if (isUnity(values.stereo)) {
        return processed;
    }
    return values.stereo * processed + values.mid * mid + values.side * side + values.delta * (processed - dry);
}

/// Crossfades between the processed output and the unprocessed input. A settled crossfade is exact at both ends,
/// and so is a gliding one while the processing leaves the sample unchanged,
/// since rounding would otherwise make a neutral strip's bypass glide differ from its input.
float bypassSample(const float wet, const float processed, const float dry)
{
    if (isUnity(wet)) {
        return processed;
    }
    if (isZero(wet) || juce::exactlyEqual(processed, dry)) {
        return dry;
    }
    return wet * processed + (1.0F - wet) * dry;
}
}  // namespace

/// Creates a neutral strip, with every glide at its target. It must be prepared before processing.
MidSideStrip::MidSideStrip()
{
    reset();
}

/// Returns whether every glide has settled at a value that leaves the input unchanged,
/// either with every stage neutral or with the strip bypassed, so processing can skip the strip.
bool MidSideStrip::isSettledNeutral() const noexcept
{
    if (isSmoothing()) {
        return false;
    }
    const auto values = currentValues();
    if (isZero(values.wet)) {
        return true;
    }
    return isZero(values.swap) && isUnity(values.leftPolarity) && isUnity(values.rightPolarity)
        && isUnity(values.midGain) && isUnity(values.sideGain) && isUnity(values.width) && isZero(values.recovery)
        && isZero(values.allpass) && isZero(values.pan) && isUnity(values.outputGain) && isUnity(values.stereo)
        && isUnity(values.wet);
}

/// Sets the glide length for the sample rate, designs the quadrature allpass pair for it,
/// and jumps every glide to its target with cleared filters.
/// Runs before processing starts, off the audio thread and never concurrently with process.
void MidSideStrip::prepare(const double sampleRate)
{
    for (const auto& smoother : smoothers()) {
        smoother.get().reset(sampleRate, SMOOTHING_SECONDS);
    }
    const auto design = designQuadraturePair(sampleRate);
    referenceMid.configure(design.reference, design.referenceSections, false);
    referenceSide.configure(design.reference, design.referenceSections, false);
    quadratureSide.configure(design.quadrature, design.quadratureSections, true);
    reset();
}

/// Processes one block in place on the audio thread, without allocating.
/// A mono input to a stereo output is copied into the second channel first,
/// so it is processed as a stereo signal with identical channels.
/// A single channel is mono to mono, where only the left polarity, the Mid gain, Listen, Output, and bypass act.
void MidSideStrip::process(juce::AudioBuffer<float>& buffer, const int inputChannels) noexcept
{
    const int sampleCount = buffer.getNumSamples();
    if (inputChannels == 1 && buffer.getNumChannels() > 1) {
        buffer.copyFrom(1, 0, buffer, 0, 0, sampleCount);
    }
    if (sampleCount == 0) {
        return;
    }
    if (isSettledNeutral()) {
        if (buffer.getNumChannels() > 1) {
            advanceFilters(
                {buffer.getReadPointer(0), static_cast<std::size_t>(sampleCount)},
                {buffer.getReadPointer(1), static_cast<std::size_t>(sampleCount)}
            );
        }
        return;
    }
    if (buffer.getNumChannels() == 1) {
        processMono({buffer.getWritePointer(0), static_cast<std::size_t>(sampleCount)});
        return;
    }
    processStereo(
        {buffer.getWritePointer(0), static_cast<std::size_t>(sampleCount)},
        {buffer.getWritePointer(1), static_cast<std::size_t>(sampleCount)}
    );
}

/// Jumps every glide to its target and clears the filters,
/// so processing continues without a glide or old filter history, such as after a host reset.
void MidSideStrip::reset() noexcept
{
    for (const auto& smoother : smoothers()) {
        smoother.get().setCurrentAndTargetValue(smoother.get().getTargetValue());
    }
    referenceMid.reset();
    referenceSide.reset();
    quadratureSide.reset();
}

/// Starts gliding every control to its new target from the next processed sample.
/// An unchanged target keeps its glide running, so repeating targets every block never restarts a glide.
void MidSideStrip::setTargets(const StripTargets& targets) noexcept
{
    swapSmoother.setTargetValue(switchWeight(targets.swap));
    leftPolaritySmoother.setTargetValue(polarity(targets.invertLeft));
    rightPolaritySmoother.setTargetValue(polarity(targets.invertRight));
    midGainSmoother.setTargetValue(targets.midGain);
    sideGainSmoother.setTargetValue(targets.sideGain);
    widthSmoother.setTargetValue(targets.width);
    recoverySmoother.setTargetValue(targets.recovery);
    allpassSmoother.setTargetValue(switchWeight(targets.recovery > 0.0F));
    panSmoother.setTargetValue(targets.pan);
    transferSmoother.setTargetValue(switchWeight(targets.panLaw == PanLaw::transfer));
    outputGainSmoother.setTargetValue(targets.outputGain);
    stereoSmoother.setTargetValue(switchWeight(targets.listen == Listen::stereo));
    midListenSmoother.setTargetValue(switchWeight(targets.listen == Listen::mid));
    sideListenSmoother.setTargetValue(switchWeight(targets.listen == Listen::side));
    deltaSmoother.setTargetValue(switchWeight(targets.listen == Listen::delta));
    wetSmoother.setTargetValue(switchWeight(!targets.bypassed));
}

/// Splits one stereo sample after the input stage into Mid and Side and runs them through the allpass paths.
/// The paths run on every stereo sample, so their history is ready when recovery engages.
FilteredSample MidSideStrip::filter(const float left, const float right) noexcept
{
    const float mid = (left + right) * 0.5F;
    const float side = (left - right) * 0.5F;
    return {
        .mid = mid,
        .side = side,
        .referenceMid = static_cast<float>(referenceMid.process(mid)),
        .referenceSide = static_cast<float>(referenceSide.process(side)),
        .quadratureSide = static_cast<float>(quadratureSide.process(side)),
    };
}

/// Returns the current value of every glide without advancing.
StripValues MidSideStrip::currentValues() const noexcept
{
    return {
        .swap = swapSmoother.getCurrentValue(),
        .leftPolarity = leftPolaritySmoother.getCurrentValue(),
        .rightPolarity = rightPolaritySmoother.getCurrentValue(),
        .midGain = midGainSmoother.getCurrentValue(),
        .sideGain = sideGainSmoother.getCurrentValue(),
        .width = widthSmoother.getCurrentValue(),
        .recovery = recoverySmoother.getCurrentValue(),
        .allpass = allpassSmoother.getCurrentValue(),
        .pan = panSmoother.getCurrentValue(),
        .transfer = transferSmoother.getCurrentValue(),
        .outputGain = outputGainSmoother.getCurrentValue(),
        .stereo = stereoSmoother.getCurrentValue(),
        .mid = midListenSmoother.getCurrentValue(),
        .side = sideListenSmoother.getCurrentValue(),
        .delta = deltaSmoother.getCurrentValue(),
        .wet = wetSmoother.getCurrentValue(),
    };
}

/// Advances every glide by one sample and returns the new values.
StripValues MidSideStrip::nextValues() noexcept
{
    return {
        .swap = swapSmoother.getNextValue(),
        .leftPolarity = leftPolaritySmoother.getNextValue(),
        .rightPolarity = rightPolaritySmoother.getNextValue(),
        .midGain = midGainSmoother.getNextValue(),
        .sideGain = sideGainSmoother.getNextValue(),
        .width = widthSmoother.getNextValue(),
        .recovery = recoverySmoother.getNextValue(),
        .allpass = allpassSmoother.getNextValue(),
        .pan = panSmoother.getNextValue(),
        .transfer = transferSmoother.getNextValue(),
        .outputGain = outputGainSmoother.getNextValue(),
        .stereo = stereoSmoother.getNextValue(),
        .mid = midListenSmoother.getNextValue(),
        .side = sideListenSmoother.getNextValue(),
        .delta = deltaSmoother.getNextValue(),
        .wet = wetSmoother.getNextValue(),
    };
}

/// Returns every glide, so preparation and reset treat them alike.
std::array<std::reference_wrapper<plugin_shared::SmoothedGain>, SMOOTHER_COUNT> MidSideStrip::smoothers() noexcept
{
    return {
        swapSmoother,
        leftPolaritySmoother,
        rightPolaritySmoother,
        midGainSmoother,
        sideGainSmoother,
        widthSmoother,
        recoverySmoother,
        allpassSmoother,
        panSmoother,
        transferSmoother,
        outputGainSmoother,
        stereoSmoother,
        midListenSmoother,
        sideListenSmoother,
        deltaSmoother,
        wetSmoother,
    };
}

/// Returns whether any glide is still moving toward its target.
bool MidSideStrip::isSmoothing() const noexcept
{
    return swapSmoother.isSmoothing() || leftPolaritySmoother.isSmoothing() || rightPolaritySmoother.isSmoothing()
        || midGainSmoother.isSmoothing() || sideGainSmoother.isSmoothing() || widthSmoother.isSmoothing()
        || recoverySmoother.isSmoothing() || allpassSmoother.isSmoothing() || panSmoother.isSmoothing()
        || transferSmoother.isSmoothing() || outputGainSmoother.isSmoothing() || stereoSmoother.isSmoothing()
        || midListenSmoother.isSmoothing() || sideListenSmoother.isSmoothing() || deltaSmoother.isSmoothing()
        || wetSmoother.isSmoothing();
}

/// Processes a mono to mono block. A mono signal is its own Mid and has no Side,
/// so only the left polarity, the Mid gain, the output gain, Listen, and bypass act on it.
/// The settled values are read once, and the glides advance per sample only while one is moving.
void MidSideStrip::processMono(const std::span<float> samples) noexcept
{
    const bool smoothing = isSmoothing();
    auto values = currentValues();
    for (auto& sample : samples) {
        if (smoothing) {
            values = nextValues();
        }
        const float dry = sample;
        float processed = dry;
        if (!isUnity(values.leftPolarity)) {
            processed *= values.leftPolarity;
        }
        if (!isUnity(values.midGain)) {
            processed *= values.midGain;
        }
        if (!isUnity(values.outputGain)) {
            processed *= values.outputGain;
        }
        sample = bypassSample(values.wet, listenSample(values, processed, processed, 0.0F, dry), dry);
    }
}

/// Runs the allpass paths over a block that the settled strip passes through unchanged,
/// so their history stays current for recovery.
void MidSideStrip::advanceFilters(const std::span<const float> left, const std::span<const float> right) noexcept
{
    const auto values = currentValues();
    for (std::size_t index = 0; index < left.size(); ++index) {
        float inputLeft = left[index];
        float inputRight = right[index];
        applySwap(values, inputLeft, inputRight);
        applyPolarities(values, inputLeft, inputRight);
        [[maybe_unused]] const auto filtered = filter(inputLeft, inputRight);
    }
}

/// Processes a stereo block through the swap, the polarities, the Mid/Side stage with recovery, Pan,
/// the output gain, Listen, and the bypass crossfade, in that order.
/// The settled values are read once, and the glides advance per sample only while one is moving,
/// so a block split during a glide gives the same samples as the whole block.
void MidSideStrip::processStereo(const std::span<float> left, const std::span<float> right) noexcept
{
    const bool smoothing = isSmoothing();
    auto values = currentValues();
    for (std::size_t index = 0; index < left.size(); ++index) {
        if (smoothing) {
            values = nextValues();
        }
        const float dryLeft = left[index];
        const float dryRight = right[index];
        float processedLeft = dryLeft;
        float processedRight = dryRight;
        applySwap(values, processedLeft, processedRight);
        applyPolarities(values, processedLeft, processedRight);
        applyMidSide(values, filter(processedLeft, processedRight), processedLeft, processedRight);
        applyPan(values, processedLeft, processedRight);
        if (!isUnity(values.outputGain)) {
            processedLeft *= values.outputGain;
            processedRight *= values.outputGain;
        }
        const float mid = (processedLeft + processedRight) * 0.5F;
        const float side = (processedLeft - processedRight) * 0.5F;
        left[index] = bypassSample(values.wet, listenSample(values, processedLeft, mid, side, dryLeft), dryLeft);
        right[index] = bypassSample(values.wet, listenSample(values, processedRight, mid, side, dryRight), dryRight);
    }
}
}  // namespace esgrove::ms_control
