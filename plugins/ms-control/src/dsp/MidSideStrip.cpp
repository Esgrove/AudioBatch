/// Implements MidSideStrip: the per-sample stages of MS Control's processing,
/// their exact neutral shortcuts, the band topologies and their crossfades,
/// and the glides that make every control change click-free.

#include "dsp/MidSideStrip.h"

#include "dsp/StripControls.h"
#include "Parameters.h"
#include "shared/dsp/LinkwitzRileySplitter.h"
#include "shared/dsp/QuadratureAllpass.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <algorithm>
#include <array>
#include <cstddef>
#include <span>

namespace esgrove::ms_control
{
namespace
{
/// Index of Mid in the splitter arrays.
constexpr std::size_t MID_SIGNAL {0};
/// Index of the ordinary Side in the splitter arrays.
constexpr std::size_t SIDE_SIGNAL {1};
/// Index of the quadrature Side in the splitter arrays.
constexpr std::size_t QUADRATURE_SIGNAL {2};
/// Index of the unprocessed Mid in the splitter arrays, which also splits the unprocessed mono to mono signal.
constexpr std::size_t DRY_MID_SIGNAL {3};
/// Index of the unprocessed Side in the splitter arrays.
constexpr std::size_t DRY_SIDE_SIGNAL {4};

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

/// Returns whether recovery is engaged or gliding, so Mid and Side pass the allpass paths.
bool isRecovering(const StripValues& values)
{
    return !isZero(values.allpass) || !isZero(values.recovery);
}

/// Sums the processed bands of one topology, each with its band trims applied to the global controls
/// and scaled by how much of it the solos leave heard.
MidSideSample sumBands(
    const StripValues& values,
    const BandSamples& mids,
    const BandSamples& sides,
    const BandSamples& quadratureSides,
    const std::size_t bandCount
)
{
    MidSideSample sum;
    for (std::size_t band = 0; band < bandCount; ++band) {
        const auto processed = processBand(
            static_cast<float>(mids[band]),
            static_cast<float>(sides[band]),
            static_cast<float>(quadratureSides[band]),
            values.midGain * values.bandMidGains[band],
            values.sideGain * values.bandSideGains[band],
            values.width * values.bandWidths[band],
            values.recovery
        );
        sum.mid += values.bandLevels[band] * processed.mid;
        sum.side += values.bandLevels[band] * processed.side;
    }
    return sum;
}
}  // namespace

/// Creates a neutral single-band strip, with every glide at its target. It must be prepared before processing.
MidSideStrip::MidSideStrip()
{
    reset();
}

/// Returns whether every glide has settled at a value that leaves the input unchanged,
/// either with every stage neutral or with the strip bypassed, so processing can skip the strip.
/// Band trims and crossovers do not matter while a single band is settled.
/// A bypassed strip with two or three bands is not settled, because its crossovers must keep running,
/// so the output after the bypass is released does not depend on how the host split the blocks.
/// The full path then passes the input bit for bit through the settled bypass crossfade.
/// Mono folds the output after the bypass, so a strip with Mono on is never settled.
bool MidSideStrip::isSettledNeutral() const noexcept
{
    if (controls.isSmoothing()) {
        return false;
    }
    const auto values = controls.currentValues();
    if (!isZero(values.mono) || (!isZero(values.delta) && !isZero(values.wet))) {
        return false;
    }
    if (isZero(values.wet) && isUnity(values.topologies[0])) {
        return true;
    }
    return isZero(values.swap) && isUnity(values.leftPolarity) && isUnity(values.rightPolarity)
        && isUnity(values.midGain) && isUnity(values.sideGain) && isUnity(values.width) && isZero(values.recovery)
        && isZero(values.allpass) && isUnity(values.topologies[0]) && isZero(values.pan) && isUnity(values.outputGain)
        && isUnity(values.stereo) && isUnity(values.wet);
}

/// Sets the glide length for the sample rate, designs the quadrature allpass pair and the crossovers for it,
/// and jumps every glide to its target with cleared filters.
/// Runs before processing starts, off the audio thread and never concurrently with process.
void MidSideStrip::prepare(const double sampleRate)
{
    preparedSampleRate = sampleRate;
    controls.prepare(sampleRate);
    const auto design = plugin_shared::designQuadraturePair(sampleRate);
    referenceMid.configure(design.reference, design.referenceSections, false);
    referenceSide.configure(design.reference, design.referenceSections, false);
    dryReferenceMid.configure(design.reference, design.referenceSections, false);
    dryReferenceSide.configure(design.reference, design.referenceSections, false);
    quadratureSide.configure(design.quadrature, design.quadratureSections, true);
    reset();
}

/// Processes one block in place on the audio thread, without allocating.
/// A mono input to a stereo output is copied into the second channel first,
/// so it is processed as a stereo signal with identical channels.
/// A single channel is mono to mono, where only the left polarity, the Mid gain and band Mid trims,
/// Listen, Output, and bypass act.
/// A block that leaves any filter history non-finite clears the filters, so the next block starts without it.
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
    } else if (buffer.getNumChannels() == 1) {
        processMono({buffer.getWritePointer(0), static_cast<std::size_t>(sampleCount)});
    } else {
        processStereo(
            {buffer.getWritePointer(0), static_cast<std::size_t>(sampleCount)},
            {buffer.getWritePointer(1), static_cast<std::size_t>(sampleCount)}
        );
    }
    if (!hasFiniteFilters()) {
        clearFilters();
    }
}

/// Jumps every glide to its target and clears the filters,
/// so processing continues without a glide or old filter history, such as after a host reset.
void MidSideStrip::reset() noexcept
{
    controls.jumpToTargets();
    clearFilters();
    const auto values = controls.currentValues();
    designCrossovers(values.crossovers);
    for (std::size_t topology = 0; topology < TOPOLOGY_COUNT; ++topology) {
        audibleTopologies[topology] = !isZero(values.topologies[topology]);
    }
}

/// Selects the slope of the crossovers, redesigns them, and clears the splitters,
/// because the slopes do not share filter states.
/// The caller changes the slope only while the output is silent, between the fades of a switch.
void MidSideStrip::setSlope(const plugin_shared::CrossoverSlope newSlope) noexcept
{
    slope = newSlope;
    for (auto* splitters : {&twoBandSplitters, &threeBandSplitters}) {
        for (auto& splitter : *splitters) {
            splitter.reset();
        }
    }
    designCrossovers(designedCrossovers);
}

/// Starts gliding every control to its new target from the next processed sample.
/// An unchanged target keeps its glide running, so repeating targets every block never restarts a glide.
void MidSideStrip::setTargets(const StripTargets& targets) noexcept
{
    controls.setTargets(targets);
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

/// Passes the unprocessed Mid and Side through the reference allpass paths.
/// The paths run on every stereo sample, like the processed ones, so Delta needs no warmup when recovery engages.
FilteredSample MidSideStrip::filterDry(const float left, const float right) noexcept
{
    const float mid = (left + right) * 0.5F;
    const float side = (left - right) * 0.5F;
    return {
        .mid = mid,
        .side = side,
        .referenceMid = static_cast<float>(dryReferenceMid.process(mid)),
        .referenceSide = static_cast<float>(dryReferenceSide.process(side)),
    };
}

/// Passes the unprocessed input through the same phase networks as the processed signal:
/// the reference allpass paths while recovery is engaged, and every audible band split summed without trims.
/// Neutral bands sum to an allpass, so Delta, which subtracts the result,
/// plays only what the processing changes and not the phase shift of the networks.
/// The solos scale the bands as they scale the processed ones, so Delta subtracts only the heard bands.
/// A settled single band without recovery returns the input unchanged, so a neutral Delta stays exactly silent.
DrySample MidSideStrip::alignDry(
    const StripValues& values,
    const FilteredSample& dry,
    const float left,
    const float right
) noexcept
{
    if (isUnity(values.topologies[0]) && isZero(values.allpass)) {
        return {.left = left, .right = right};
    }
    const float sourceMid = blendFiltered(values.allpass, dry.mid, dry.referenceMid);
    const float sourceSide = blendFiltered(values.allpass, dry.side, dry.referenceSide);
    float mid = values.topologies[0] * sourceMid;
    float side = values.topologies[0] * sourceSide;
    const auto addBands = [&](const float weight, auto& splitters, const auto& coefficients, const std::size_t bands) {
        const auto mids = splitters[DRY_MID_SIGNAL].process(sourceMid, coefficients);
        const auto sides = splitters[DRY_SIDE_SIGNAL].process(sourceSide, coefficients);
        for (std::size_t band = 0; band < bands; ++band) {
            mid += weight * (values.bandLevels[band] * static_cast<float>(mids[band]));
            side += weight * (values.bandLevels[band] * static_cast<float>(sides[band]));
        }
    };
    if (!isZero(values.topologies[1])) {
        addBands(values.topologies[1], twoBandSplitters, twoBandCoefficients, 2);
    }
    if (!isZero(values.topologies[2])) {
        addBands(values.topologies[2], threeBandSplitters, threeBandCoefficients, MAX_BANDS);
    }
    return {.left = mid + side, .right = mid - side};
}

/// Returns whether every allpass path and splitter holds a finite history.
/// A non-finite input sample would stay in the recursive filter state,
/// so process checks this once per block instead of per sample.
bool MidSideStrip::hasFiniteFilters() const noexcept
{
    const auto finiteSplitters = [](const auto& splitters) {
        return std::ranges::all_of(splitters, &plugin_shared::LinkwitzRileySplitter::hasFiniteState);
    };
    return referenceMid.hasFiniteState() && referenceSide.hasFiniteState() && quadratureSide.hasFiniteState()
        && dryReferenceMid.hasFiniteState() && dryReferenceSide.hasFiniteState() && finiteSplitters(twoBandSplitters)
        && finiteSplitters(threeBandSplitters);
}

/// Passes the unprocessed mono input through every audible band split summed without trims,
/// so a mono to mono Delta plays only what the band trims change.
/// The solos scale the bands as they scale the processed ones, so Delta subtracts only the heard bands.
/// A settled single band returns the input unchanged.
float MidSideStrip::alignMonoDry(const StripValues& values, const float sample) noexcept
{
    if (isUnity(values.topologies[0])) {
        return sample;
    }
    float result = values.topologies[0] * sample;
    const auto addBands = [&](const float weight, auto& splitter, const auto& coefficients, const std::size_t bands) {
        const auto split = splitter.process(sample, coefficients);
        for (std::size_t band = 0; band < bands; ++band) {
            result += weight * (values.bandLevels[band] * static_cast<float>(split[band]));
        }
    };
    if (!isZero(values.topologies[1])) {
        addBands(values.topologies[1], twoBandSplitters[DRY_MID_SIGNAL], twoBandCoefficients, 2);
    }
    if (!isZero(values.topologies[2])) {
        addBands(values.topologies[2], threeBandSplitters[DRY_MID_SIGNAL], threeBandCoefficients, MAX_BANDS);
    }
    return result;
}

/// Applies the gains, Width, recovery, and band trims to one stereo sample's Mid and Side.
/// While recovery is engaged, Mid and the ordinary Side come from the reference paths.
/// The single band uses no crossovers, and the two- and three-band topologies split Mid, Side,
/// and the quadrature Side and apply each band's trims, with the topology weights crossfading between them.
/// A topology that becomes audible again starts from cleared filters.
MidSideSample MidSideStrip::processBands(const StripValues& values, const FilteredSample& filtered) noexcept
{
    const float sourceMid = blendFiltered(values.allpass, filtered.mid, filtered.referenceMid);
    const float sourceSide = blendFiltered(values.allpass, filtered.side, filtered.referenceSide);
    const float recovery = isRecovering(values) ? values.recovery : 0.0F;
    MidSideSample result;
    if (!isZero(values.topologies[0])) {
        const auto single = processBand(
            sourceMid, sourceSide, filtered.quadratureSide, values.midGain, values.sideGain, values.width, recovery
        );
        if (isUnity(values.topologies[0])) {
            return single;
        }
        result.mid += values.topologies[0] * single.mid;
        result.side += values.topologies[0] * single.side;
    }
    auto bandValues = values;
    bandValues.recovery = recovery;
    if (!isZero(values.topologies[1])) {
        const auto sum = sumBands(
            bandValues,
            twoBandSplitters[MID_SIGNAL].process(sourceMid, twoBandCoefficients),
            twoBandSplitters[SIDE_SIGNAL].process(sourceSide, twoBandCoefficients),
            twoBandSplitters[QUADRATURE_SIGNAL].process(filtered.quadratureSide, twoBandCoefficients),
            2
        );
        result.mid += values.topologies[1] * sum.mid;
        result.side += values.topologies[1] * sum.side;
    }
    if (!isZero(values.topologies[2])) {
        const auto sum = sumBands(
            bandValues,
            threeBandSplitters[MID_SIGNAL].process(sourceMid, threeBandCoefficients),
            threeBandSplitters[SIDE_SIGNAL].process(sourceSide, threeBandCoefficients),
            threeBandSplitters[QUADRATURE_SIGNAL].process(filtered.quadratureSide, threeBandCoefficients),
            MAX_BANDS
        );
        result.mid += values.topologies[2] * sum.mid;
        result.side += values.topologies[2] * sum.side;
    }
    return result;
}

/// Applies the Mid gain and, with more than one band, the band Mid trims to one mono to mono sample.
/// A mono signal is its own Mid, so it splits through the Mid splitter.
float MidSideStrip::processMonoBands(const StripValues& values, const float sample) noexcept
{
    float result {0.0F};
    if (!isZero(values.topologies[0])) {
        const float single = isUnity(values.midGain) ? sample : sample * values.midGain;
        if (isUnity(values.topologies[0])) {
            return single;
        }
        result += values.topologies[0] * single;
    }
    if (!isZero(values.topologies[1])) {
        const auto bands = twoBandSplitters[MID_SIGNAL].process(sample, twoBandCoefficients);
        float sum {0.0F};
        for (std::size_t band = 0; band < 2; ++band) {
            sum += values.bandLevels[band]
                * (static_cast<float>(bands[band]) * (values.midGain * values.bandMidGains[band]));
        }
        result += values.topologies[1] * sum;
    }
    if (!isZero(values.topologies[2])) {
        const auto bands = threeBandSplitters[MID_SIGNAL].process(sample, threeBandCoefficients);
        float sum {0.0F};
        for (std::size_t band = 0; band < MAX_BANDS; ++band) {
            sum += values.bandLevels[band]
                * (static_cast<float>(bands[band]) * (values.midGain * values.bandMidGains[band]));
        }
        result += values.topologies[2] * sum;
    }
    return result;
}

/// Runs the allpass paths over a block that the settled strip passes through unchanged,
/// so their history stays current for recovery.
void MidSideStrip::advanceFilters(const std::span<const float> left, const std::span<const float> right) noexcept
{
    const auto values = controls.currentValues();
    for (std::size_t index = 0; index < left.size(); ++index) {
        float inputLeft = left[index];
        float inputRight = right[index];
        applySwap(values, inputLeft, inputRight);
        [[maybe_unused]] const auto dry = filterDry(left[index], right[index]);
        applyPolarities(values, inputLeft, inputRight);
        [[maybe_unused]] const auto filtered = filter(inputLeft, inputRight);
    }
}

/// Clears the history of every allpass path and splitter without changing the coefficients or the glides.
void MidSideStrip::clearFilters() noexcept
{
    referenceMid.reset();
    referenceSide.reset();
    quadratureSide.reset();
    dryReferenceMid.reset();
    dryReferenceSide.reset();
    for (auto* splitters : {&twoBandSplitters, &threeBandSplitters}) {
        for (auto& splitter : *splitters) {
            splitter.reset();
        }
    }
}

/// Designs the coefficients of both band topologies for crossover frequencies, once for every splitter.
void MidSideStrip::designCrossovers(const CrossoverValues& crossovers) noexcept
{
    designedCrossovers = crossovers;
    twoBandCoefficients = plugin_shared::designSplit(std::span(crossovers).first(1), preparedSampleRate, slope);
    threeBandCoefficients = plugin_shared::designSplit(crossovers, preparedSampleRate, slope);
}

/// Keeps the splitters ready for one sample: it redesigns the crossovers when their glides moved them,
/// and clears the filters of a topology that becomes audible again, so it starts without stale history.
void MidSideStrip::prepareBands(const StripValues& values) noexcept
{
    if (!std::ranges::equal(
            values.crossovers,
            designedCrossovers,
            [](const float first, const float second) { return juce::exactlyEqual(first, second); }
        ))
    {
        designCrossovers(values.crossovers);
    }
    for (std::size_t topology = 1; topology < TOPOLOGY_COUNT; ++topology) {
        const bool audible = !isZero(values.topologies[topology]);
        if (audible && !audibleTopologies[topology]) {
            for (auto& splitter : topology == 1 ? twoBandSplitters : threeBandSplitters) {
                splitter.reset();
            }
        }
        audibleTopologies[topology] = audible;
    }
}

/// Processes a mono to mono block. A mono signal is its own Mid and has no Side,
/// so only the left polarity, the Mid gain, the band Mid trims and solos, the output gain, Delta, Listen,
/// and bypass act on it.
/// The settled values are read once, and the glides advance per sample only while one is moving.
void MidSideStrip::processMono(const std::span<float> samples) noexcept
{
    const bool smoothing = controls.isSmoothing();
    auto values = controls.currentValues();
    for (auto& sample : samples) {
        if (smoothing) {
            values = controls.nextValues();
        }
        prepareBands(values);
        const float dry = sample;
        float processed = dry;
        if (!isUnity(values.leftPolarity)) {
            processed *= values.leftPolarity;
        }
        processed = processMonoBands(values, processed);
        if (!isUnity(values.outputGain)) {
            processed *= values.outputGain;
        }
        const float changed = deltaSample(values, processed, alignMonoDry(values, dry));
        sample = bypassSample(values.wet, listenSample(values, changed, changed, 0.0F), dry);
    }
}

/// Processes a stereo block through the swap, the polarities, the Mid/Side stage with recovery and bands, Pan,
/// the output gain, Delta, Listen, the bypass crossfade, and the Mono fold, in that order.
/// Converting to Mid/Side and back is not bit-exact, so the single settled band skips it
/// while the gains and Width are exactly at unity and recovery is disengaged.
/// The settled values are read once, and the glides advance per sample only while one is moving,
/// so a block split during a glide gives the same samples as the whole block.
void MidSideStrip::processStereo(const std::span<float> left, const std::span<float> right) noexcept
{
    const bool smoothing = controls.isSmoothing();
    auto values = controls.currentValues();
    for (std::size_t index = 0; index < left.size(); ++index) {
        if (smoothing) {
            values = controls.nextValues();
        }
        prepareBands(values);
        const float dryLeft = left[index];
        const float dryRight = right[index];
        float processedLeft = dryLeft;
        float processedRight = dryRight;
        applySwap(values, processedLeft, processedRight);
        applyPolarities(values, processedLeft, processedRight);
        const auto filtered = filter(processedLeft, processedRight);
        const auto reference = alignDry(values, filterDry(dryLeft, dryRight), dryLeft, dryRight);
        const bool unchanged = isUnity(values.topologies[0]) && !isRecovering(values) && isUnity(values.midGain)
            && isUnity(values.sideGain) && isUnity(values.width);
        if (!unchanged) {
            const auto midSide = processBands(values, filtered);
            processedLeft = midSide.mid + midSide.side;
            processedRight = midSide.mid - midSide.side;
        }
        applyPan(values, processedLeft, processedRight);
        if (!isUnity(values.outputGain)) {
            processedLeft *= values.outputGain;
            processedRight *= values.outputGain;
        }
        const float changedLeft = deltaSample(values, processedLeft, reference.left);
        const float changedRight = deltaSample(values, processedRight, reference.right);
        const float mid = (changedLeft + changedRight) * 0.5F;
        const float side = (changedLeft - changedRight) * 0.5F;
        float outputLeft = bypassSample(values.wet, listenSample(values, changedLeft, mid, side), dryLeft);
        float outputRight = bypassSample(values.wet, listenSample(values, changedRight, mid, side), dryRight);
        applyMono(values, outputLeft, outputRight);
        left[index] = outputLeft;
        right[index] = outputRight;
    }
}
}  // namespace esgrove::ms_control
