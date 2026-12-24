/// Implements StripControls, the glides of MS Control's controls,
/// and the per-sample stages that both processing paths apply in the same order.

#include "dsp/StripControls.h"

#include "Parameters.h"
#include "plugin-shared/dsp/BandRouting.h"
#include "plugin-shared/dsp/SmoothedGain.h"

#include <juce_core/juce_core.h>

#include <algorithm>
#include <cstddef>
#include <functional>
#include <span>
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

/// Returns the number of bands in use, the band count within its limits.
std::size_t usedBands(const StripTargets& targets)
{
    return static_cast<std::size_t>(
        std::clamp(targets.bandCount, static_cast<int>(MIN_BANDS), static_cast<int>(MAX_BANDS))
    );
}

/// Returns how much of each band is heard from the solos of the bands in use:
/// every band while none or all of them are soloed, and otherwise only the soloed ones.
/// The solos of bands above the count do not act.
BandValues heardBands(const StripTargets& targets)
{
    const auto used = std::span(targets.bandSolos).first(usedBands(targets));
    BandValues levels {UNITY_BANDS};
    if (std::ranges::any_of(used, std::identity {})) {
        for (std::size_t band = 0; band < used.size(); ++band) {
            levels[band] = switchWeight(used[band]);
        }
    }
    return levels;
}

/// Returns the index of the topology that targets play.
/// While every trim of the bands in use is neutral and the solos leave every band heard,
/// the bands would sum to the signal behind the phase shift of their crossovers,
/// so the single band plays it without them, which keeps a neutral strip bit-exact.
/// Any other targets play the split into their band count.
std::size_t playedTopology(const StripTargets& targets, const BandValues& levels)
{
    const std::size_t bands = usedBands(targets);
    for (std::size_t band = 0; band < bands; ++band) {
        if (targets.routing[band] != plugin_shared::BandRouting {} || !isUnity(targets.bandMidGains[band])
            || !isUnity(targets.bandSideGains[band]) || !isUnity(targets.bandWidths[band]) || !isUnity(levels[band]))
        {
            return bands - 1;
        }
    }
    return 0;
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
             &monoSmoother,
         })
    {
        function(*smoother);
    }
    for (auto* group :
         {&bandMidSmoothers, &bandSideSmoothers, &bandWidthSmoothers, &bandLevelSmoothers, &topologySmoothers})
    {
        for (auto& smoother : *group) {
            function(smoother);
        }
    }
    for (auto& routing : routingGlides) {
        function(routing.swap);
        function(routing.invertLeft);
        function(routing.invertRight);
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
        .mono = monoSmoother.getCurrentValue(),
    };
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        values.bandMidGains[band] = bandMidSmoothers[band].getCurrentValue();
        values.bandSideGains[band] = bandSideSmoothers[band].getCurrentValue();
        values.bandWidths[band] = bandWidthSmoothers[band].getCurrentValue();
        values.bandLevels[band] = bandLevelSmoothers[band].getCurrentValue();
        values.routing[band] = routingGlides[band].current();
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
        .mono = monoSmoother.getNextValue(),
    };
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        values.bandMidGains[band] = bandMidSmoothers[band].getNextValue();
        values.bandSideGains[band] = bandSideSmoothers[band].getNextValue();
        values.bandWidths[band] = bandWidthSmoothers[band].getNextValue();
        values.bandLevels[band] = bandLevelSmoothers[band].getNextValue();
        values.routing[band] = routingGlides[band].next();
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
    return std::ranges::any_of(routingGlides, &plugin_shared::RoutingGlides::moving) || swapSmoother.isSmoothing()
        || leftPolaritySmoother.isSmoothing() || rightPolaritySmoother.isSmoothing() || midGainSmoother.isSmoothing()
        || sideGainSmoother.isSmoothing() || widthSmoother.isSmoothing() || recoverySmoother.isSmoothing()
        || allpassSmoother.isSmoothing() || panSmoother.isSmoothing() || transferSmoother.isSmoothing()
        || outputGainSmoother.isSmoothing() || stereoSmoother.isSmoothing() || midListenSmoother.isSmoothing()
        || sideListenSmoother.isSmoothing() || deltaSmoother.isSmoothing() || wetSmoother.isSmoothing()
        || monoSmoother.isSmoothing() || moving(bandMidSmoothers) || moving(bandSideSmoothers)
        || moving(bandWidthSmoothers) || moving(bandLevelSmoothers) || moving(topologySmoothers)
        || moving(crossoverSmoothers);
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
/// The Delta choice of Listen is the stereo signal with Delta on.
/// The band topologies crossfade like every other control,
/// so the crossovers fade in when a band trim or solo first leaves neutral and out when the last returns.
void StripControls::setTargets(const StripTargets& targets) noexcept
{
    const bool listenDelta = targets.listen == Listen::delta;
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
    stereoSmoother.setTargetValue(switchWeight(targets.listen == Listen::stereo || listenDelta));
    midListenSmoother.setTargetValue(switchWeight(targets.listen == Listen::mid));
    sideListenSmoother.setTargetValue(switchWeight(targets.listen == Listen::side));
    deltaSmoother.setTargetValue(switchWeight(targets.delta || listenDelta));
    wetSmoother.setTargetValue(switchWeight(!targets.bypassed));
    monoSmoother.setTargetValue(switchWeight(targets.mono));
    const auto levels = heardBands(targets);
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        bandMidSmoothers[band].setTargetValue(targets.bandMidGains[band]);
        bandSideSmoothers[band].setTargetValue(targets.bandSideGains[band]);
        bandWidthSmoothers[band].setTargetValue(targets.bandWidths[band]);
        routingGlides[band].set(targets.routing[band]);
        bandLevelSmoothers[band].setTargetValue(levels[band]);
    }
    const std::size_t played = playedTopology(targets, levels);
    for (std::size_t topology = 0; topology < TOPOLOGY_COUNT; ++topology) {
        topologySmoothers[topology].setTargetValue(switchWeight(topology == played));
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

/// Returns whether the solos mute or fade any of the first bands, so their levels differ from the whole signal.
bool mutesBands(const StripValues& values, const std::size_t bandCount)
{
    return !std::ranges::all_of(std::span(values.bandLevels).first(bandCount), isUnity);
}

/// Subtracts the Delta share of the input reference from one processed channel.
/// Delta off, settled, passes the processed channel through unchanged,
/// and Delta on leaves exactly what the processing changes.
float deltaSample(const StripValues& values, const float processed, const float reference)
{
    if (isZero(values.delta)) {
        return processed;
    }
    return isUnity(values.delta) ? processed - reference : processed - values.delta * reference;
}

/// Mixes the Listen selection of one output channel from the channel after Delta and its Mid and Side.
/// Listen Stereo, settled, passes the channel through unchanged.
float listenSample(const StripValues& values, const float signal, const float mid, const float side)
{
    if (isUnity(values.stereo)) {
        return signal;
    }
    return values.stereo * signal + values.mid * mid + values.side * side;
}

/// Folds the final output equally into both channels by the Mono weight, after Listen and the bypass crossfade,
/// so Mono also checks the bypassed signal. Mono off, settled, leaves both channels untouched.
void applyMono(const StripValues& values, float& left, float& right)
{
    if (isZero(values.mono)) {
        return;
    }
    const float folded = (left + right) * 0.5F;
    if (isUnity(values.mono)) {
        left = folded;
        right = folded;
        return;
    }
    const float keep = 1.0F - values.mono;
    left = keep * left + values.mono * folded;
    right = keep * right + values.mono * folded;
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
