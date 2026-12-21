/// Implements StripControls, the glides of MS Control's controls,
/// and the per-sample stages that both processing paths apply in the same order.

#include "dsp/StripControls.h"

#include "Parameters.h"
#include "shared/dsp/SmoothedGain.h"

#include <juce_core/juce_core.h>

#include <algorithm>
#include <cstddef>
#include <utility>

namespace esgrove::ms_control
{
namespace
{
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

/// Returns the topology weights of a band count: 1 for its topology and 0 for the others.
float topologyWeight(const int bandCount, const std::size_t topology)
{
    return switchWeight(std::clamp(bandCount, 1, static_cast<int>(TOPOLOGY_COUNT)) == static_cast<int>(topology) + 1);
}
}  // namespace

/// Calls a function on every glide, so preparation and reset treat them alike.
template<typename Function>
void StripControls::forEachSmoother(const Function& function)
{
    for (auto* smoother :
         {
             &swapSmoother,
             &leftPolaritySmoother,
             &rightPolaritySmoother,
             &midGainSmoother,
             &sideGainSmoother,
             &widthSmoother,
             &recoverySmoother,
             &allpassSmoother,
             &panSmoother,
             &transferSmoother,
             &outputGainSmoother,
             &stereoSmoother,
             &midListenSmoother,
             &sideListenSmoother,
             &deltaSmoother,
             &wetSmoother,
         })
    {
        function(*smoother);
    }
    for (auto* group : {&bandMidSmoothers, &bandSideSmoothers, &bandWidthSmoothers, &topologySmoothers}) {
        for (auto& smoother : *group) {
            function(smoother);
        }
    }
    for (auto& smoother : crossoverSmoothers) {
        function(smoother);
    }
}

/// Creates neutral single-band controls, with every glide at its target.
StripControls::StripControls()
{
    setTargets({});
    jumpToTargets();
}

/// Returns the current value of every glide without advancing.
StripValues StripControls::currentValues() const noexcept
{
    StripValues values {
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
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        values.bandMidGains[band] = bandMidSmoothers[band].getCurrentValue();
        values.bandSideGains[band] = bandSideSmoothers[band].getCurrentValue();
        values.bandWidths[band] = bandWidthSmoothers[band].getCurrentValue();
    }
    for (std::size_t topology = 0; topology < TOPOLOGY_COUNT; ++topology) {
        values.topologies[topology] = topologySmoothers[topology].getCurrentValue();
    }
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        values.crossovers[crossover] = crossoverSmoothers[crossover].getCurrentValue();
    }
    return values;
}

/// Advances every glide by one sample and returns the new values.
StripValues StripControls::nextValues() noexcept
{
    StripValues values {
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
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        values.bandMidGains[band] = bandMidSmoothers[band].getNextValue();
        values.bandSideGains[band] = bandSideSmoothers[band].getNextValue();
        values.bandWidths[band] = bandWidthSmoothers[band].getNextValue();
    }
    for (std::size_t topology = 0; topology < TOPOLOGY_COUNT; ++topology) {
        values.topologies[topology] = topologySmoothers[topology].getNextValue();
    }
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        values.crossovers[crossover] = crossoverSmoothers[crossover].getNextValue();
    }
    return values;
}

/// Returns whether any glide is still moving toward its target.
bool StripControls::isSmoothing() const noexcept
{
    const auto moving = [](const auto& group) {
        return std::ranges::any_of(group, [](const plugin_shared::SmoothedGain& smoother) {
            return smoother.isSmoothing();
        });
    };
    return swapSmoother.isSmoothing() || leftPolaritySmoother.isSmoothing() || rightPolaritySmoother.isSmoothing()
        || midGainSmoother.isSmoothing() || sideGainSmoother.isSmoothing() || widthSmoother.isSmoothing()
        || recoverySmoother.isSmoothing() || allpassSmoother.isSmoothing() || panSmoother.isSmoothing()
        || transferSmoother.isSmoothing() || outputGainSmoother.isSmoothing() || stereoSmoother.isSmoothing()
        || midListenSmoother.isSmoothing() || sideListenSmoother.isSmoothing() || deltaSmoother.isSmoothing()
        || wetSmoother.isSmoothing() || moving(bandMidSmoothers) || moving(bandSideSmoothers)
        || moving(bandWidthSmoothers) || moving(topologySmoothers) || moving(crossoverSmoothers);
}

/// Jumps every glide to its target, so processing continues without a glide.
void StripControls::jumpToTargets() noexcept
{
    forEachSmoother([](plugin_shared::SmoothedGain& smoother) {
        smoother.setCurrentAndTargetValue(smoother.getTargetValue());
    });
}

/// Sets the glide length for the sample rate and jumps every glide to its target.
/// Runs before processing starts, off the audio thread and never concurrently with processing.
void StripControls::prepare(const double sampleRate)
{
    forEachSmoother([sampleRate](plugin_shared::SmoothedGain& smoother) {
        smoother.reset(sampleRate, SMOOTHING_SECONDS);
    });
    jumpToTargets();
}

/// Starts gliding every control to its new target from the next processed sample.
/// An unchanged target keeps its glide running, so repeating targets every block never restarts a glide.
void StripControls::setTargets(const StripTargets& targets) noexcept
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
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        bandMidSmoothers[band].setTargetValue(targets.bandMidGains[band]);
        bandSideSmoothers[band].setTargetValue(targets.bandSideGains[band]);
        bandWidthSmoothers[band].setTargetValue(targets.bandWidths[band]);
    }
    for (std::size_t topology = 0; topology < TOPOLOGY_COUNT; ++topology) {
        topologySmoothers[topology].setTargetValue(topologyWeight(targets.bandCount, topology));
    }
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        crossoverSmoothers[crossover].setTargetValue(targets.crossovers[crossover]);
    }
}

/// Applies the gains, Width, and recovery to one band of Mid, Side, and quadrature Side.
/// Recovery adds the quadrature Side, scaled by the recovery amount and the Side that Width below 1 removes, to Mid.
/// Recovery uses the Side gain before Width, so Side off also silences the recovered Side.
MidSideSample processBand(
    const float mid,
    const float side,
    const float quadratureSide,
    const float midGain,
    const float sideGain,
    const float width,
    const float recovery
)
{
    float processedMid = mid * midGain;
    if (!isZero(recovery)) {
        processedMid += recovery * std::max(0.0F, 1.0F - width) * sideGain * quadratureSide;
    }
    return {.mid = processedMid, .side = side * (sideGain * width)};
}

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
}  // namespace esgrove::ms_control
