/// Implements LinearPhaseStrip: the partition adapter around the shared linear-phase bank,
/// the delayed dry signal for bypass and Delta, the band topologies formed from the bank's lowpasses,
/// the bands of the dry signal that the solos mute, and the per-sample controls applied to the aligned output.

#include "dsp/LinearPhaseStrip.h"

#include "dsp/StripControls.h"
#include "Parameters.h"
#include "plugin-shared/dsp/CrossoverDesign.h"
#include "plugin-shared/dsp/LinearPhaseBank.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <algorithm>
#include <array>
#include <cstddef>
#include <span>

namespace esgrove::ms_control
{
namespace
{
/// Samples per partition, as an index.
constexpr auto PARTITION_SAMPLES {static_cast<std::size_t>(plugin_shared::PARTITION_SIZE)};
/// Number of channels of the input stage buffers, one per value of the stage.
constexpr int STAGE_VALUE_COUNT {3};
/// Channel of the input stage buffers with the swap weight.
constexpr int STAGE_SWAP {0};
/// Channel of the input stage buffers with the left polarity.
constexpr int STAGE_LEFT_POLARITY {1};
/// Channel of the input stage buffers with the right polarity.
constexpr int STAGE_RIGHT_POLARITY {2};

/// Band signals of one output sample, from the lowest band to the highest.
using BandSplit = std::array<float, MAX_BANDS>;

/// The band signals of one sample of Mid, Side, and quadrature Side in one topology.
struct TopologySplit final {
    /// Mid of each band.
    BandSplit mids {};
    /// Side of each band.
    BandSplit sides {};
    /// Quadrature Side of each band.
    BandSplit quadratures {};
    /// Rotated Mid of each band before routing.
    BandSplit quadratureMids {};
};

/// Returns the samples of one channel of a buffer.
std::span<float> channelSamples(juce::AudioBuffer<float>& buffer, const int channel)
{
    return {buffer.getWritePointer(channel), static_cast<std::size_t>(buffer.getNumSamples())};
}

/// Splits one sample of a signal into bands from the lowpasses of the first crossovers:
/// the lowest lowpass, the differences of neighbouring lowpasses, and the signal minus the highest lowpass,
/// so the bands sum to the signal.
BandSplit splitSample(
    const float signal,
    const plugin_shared::LowpassSignals& lowpasses,
    const std::size_t index,
    const std::size_t bandCount
)
{
    BandSplit bands {};
    float below {0.0F};
    for (std::size_t band = 0; band + 1 < bandCount; ++band) {
        const float lowpassed = lowpasses[band][index];
        bands[band] = lowpassed - below;
        below = lowpassed;
    }
    bands[bandCount - 1] = signal - below;
    return bands;
}

/// Returns the number of bands whose trims the audible topologies apply:
/// the bands of the widest audible split, or 0 while only the single band sounds.
std::size_t trimmedBands(const StripValues& values)
{
    for (std::size_t topology = TOPOLOGY_COUNT - 1; topology > 0; --topology) {
        if (!isZero(values.topologies[topology])) {
            return topology + 1;
        }
    }
    return 0;
}

/// Returns whether any band trim of the audible topologies differs from unity, or the solos mute any of their bands.
/// Unity trims with every band heard make every topology the delayed input,
/// so the single band gives the same result exactly.
/// A mono signal has no Side, so only the Mid trims matter.
bool usesBands(const StripValues& values, const bool stereo)
{
    const std::size_t bands = trimmedBands(values);
    if (mutesBands(values, bands)) {
        return true;
    }
    for (std::size_t band = 0; band < bands; ++band) {
        if (!isUnity(values.bandMidGains[band])) {
            return true;
        }
        if (stereo
            && (!values.routing[band].neutral() || !isUnity(values.bandSideGains[band])
                || !isUnity(values.bandWidths[band])))
        {
            return true;
        }
    }
    return false;
}

/// Checks the current glide positions across every audible topology, including a fading wider split.
bool needsQuadratureMid(const StripValues& values)
{
    const auto bands = trimmedBands(values);
    for (std::size_t band = 0; band < bands; ++band) {
        if (values.routing[band].mixesMidIntoSide() && values.width * values.bandWidths[band] < 1.0F) {
            return true;
        }
    }
    return false;
}

/// Sums the processed bands of one topology, each with its band trims applied to the global controls
/// and scaled by how much of it the solos leave heard.
MidSideSample sumBands(const StripValues& values, const TopologySplit& split, const std::size_t bandCount)
{
    MidSideSample sum;
    for (std::size_t band = 0; band < bandCount; ++band) {
        const auto routed = values.routing[band].apply(
            split.mids[band], split.sides[band], split.quadratureMids[band], split.quadratures[band]
        );
        const auto processed = processBand(
            routed.mid,
            routed.side,
            routed.quadratureSide,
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

/// Delays one partition of every channel by the length of its ring:
/// each sample trades places with the ring's oldest one, starting at the given ring position.
/// Returns the ring position after the partition, which is the same for every channel.
std::size_t delayPartition(
    juce::AudioBuffer<float>& ring,
    juce::AudioBuffer<float>& partition,
    juce::AudioBuffer<float>& delayed,
    const std::size_t start
)
{
    const auto ringMask = static_cast<std::size_t>(ring.getNumSamples() - 1);
    std::size_t ringPosition = start;
    for (int channel = 0; channel < ring.getNumChannels(); ++channel) {
        const auto history = channelSamples(ring, channel);
        const auto entering = channelSamples(partition, channel);
        const auto leaving = channelSamples(delayed, channel);
        ringPosition = start;
        for (std::size_t sample = 0; sample < entering.size(); ++sample) {
            leaving[sample] = history[ringPosition];
            history[ringPosition] = entering[sample];
            ringPosition = (ringPosition + 1) & ringMask;
        }
    }
    return ringPosition;
}
}  // namespace

/// Returns the crossovers of the kernels the bank currently uses.
/// Reads processing state, so call it from the processing thread or while processing is stopped.
plugin_shared::BankCrossovers LinearPhaseStrip::getActiveCrossovers() const
{
    return bank.getActiveCrossovers();
}

/// Returns the post-ringing beyond the latency-compensated output: the bank's kernel half length.
double LinearPhaseStrip::getTailLengthSeconds() const noexcept
{
    return static_cast<double>(bank.getHalfLength()) / sampleRate;
}

/// Returns the latency in samples: the bank's kernel half length and one partition.
/// Reads only what preparation sets, so the message thread may call it while processing runs.
int LinearPhaseStrip::getLatencySamples() const noexcept
{
    return bank.getLatencySamples();
}

/// Hands the requested crossovers to the bank while the strip is idle at a partition boundary,
/// such as while the minimum-phase path plays, so the bank designs their kernels in advance
/// and a switch to linear-phase mode starts with them rather than crossfading from stale ones.
/// The idle bank adopts finished kernels at once, so it never holds an older request while a newer one waits.
/// It does nothing partway through a partition, where the next boundary hands them over instead.
void LinearPhaseStrip::followCrossovers()
{
    if (position != 0) {
        return;
    }
    bank.adoptPendingKernels();
    bank.setCrossovers(requestedCrossovers, offline);
}

/// Allocates every buffer for a sample rate and a mono or stereo channel count,
/// designs the kernels of the requested crossovers, starts the bank's design thread,
/// and jumps every glide to its target with cleared history.
/// Runs before processing starts, off the audio thread and never concurrently with process.
void LinearPhaseStrip::prepare(const double newSampleRate, const int channels)
{
    sampleRate = newSampleRate > 0.0 ? newSampleRate : plugin_shared::REFERENCE_SAMPLE_RATE;
    channelCount = std::clamp(channels, 1, 2);
    controls.prepare(sampleRate);
    bank.prepare(sampleRate, channelCount, requestedCrossovers);
    for (auto* buffer : {&inputPartition, &rawPartition, &delayedPartition, &dryPartition}) {
        buffer->setSize(channelCount, plugin_shared::PARTITION_SIZE);
    }
    dryRing.setSize(channelCount, bank.getHalfLength());
    for (auto* buffer : {&stagePartition, &delayedStagePartition}) {
        buffer->setSize(STAGE_VALUE_COUNT, plugin_shared::PARTITION_SIZE);
    }
    stageRing.setSize(STAGE_VALUE_COUNT, bank.getHalfLength());
    for (auto* lowpasses :
         {&signals.midLowpassed, &signals.sideLowpassed, &signals.quadratureLowpassed, &signals.quadratureMidLowpassed})
    {
        for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
            (*lowpasses)[crossover].assign(PARTITION_SAMPLES, 0.0F);
        }
    }
    signals.quadratureMidFull.assign(PARTITION_SAMPLES, 0.0F);
    signals.quadratureFull.assign(PARTITION_SAMPLES, 0.0F);
    offline = false;
    reset();
}

/// Processes one block in place on the audio thread.
/// A mono input to a stereo output is copied into the second channel first,
/// so it is processed as a stereo signal with identical channels.
/// A single channel is mono to mono, where only the left polarity, the Mid gain, the band Mid trims and solos,
/// Output, Delta, Listen, and bypass act.
/// Before preparation and after release the partitions are not usable, so the block is cleared instead,
/// as ImageControl's imager does for a host that processes out of order.
void LinearPhaseStrip::process(juce::AudioBuffer<float>& buffer, const int inputChannels)
{
    if (!bank.isPrepared()) {
        buffer.clear();
        return;
    }
    const int sampleCount = buffer.getNumSamples();
    if (inputChannels == 1 && buffer.getNumChannels() > 1) {
        buffer.copyFrom(1, 0, buffer, 0, 0, sampleCount);
    }
    if (sampleCount == 0) {
        return;
    }
    if (channelCount == 1 || buffer.getNumChannels() == 1) {
        processMono(channelSamples(buffer, 0));
        return;
    }
    processStereo(channelSamples(buffer, 0), channelSamples(buffer, 1));
}

/// Stops the bank's design thread. Processing clears its blocks until the next prepare.
void LinearPhaseStrip::release()
{
    bank.release();
}

/// Jumps every glide to its target and clears the delayed audio and the filter history,
/// so processing continues without a glide or old history, such as after a host reset.
/// The cleared history filters to silence, so the band signals of the partition being read out are zero and ready.
/// The delayed input stage values start at the settled swap and polarities,
/// so the filters' rise before the latency already turns back through the stage that the audio passes.
void LinearPhaseStrip::reset() noexcept
{
    controls.jumpToTargets();
    bank.reset();
    for (auto* buffer : {&inputPartition, &rawPartition, &delayedPartition, &dryPartition, &dryRing}) {
        buffer->clear();
    }
    const auto values = controls.currentValues();
    for (auto* buffer : {&stagePartition, &delayedStagePartition, &stageRing}) {
        std::ranges::fill(channelSamples(*buffer, STAGE_SWAP), values.swap);
        std::ranges::fill(channelSamples(*buffer, STAGE_LEFT_POLARITY), values.leftPolarity);
        std::ranges::fill(channelSamples(*buffer, STAGE_RIGHT_POLARITY), values.rightPolarity);
    }
    for (auto* lowpasses :
         {&signals.midLowpassed, &signals.sideLowpassed, &signals.quadratureLowpassed, &signals.quadratureMidLowpassed})
    {
        for (auto& lowpassed : *lowpasses) {
            std::ranges::fill(lowpassed, 0.0F);
        }
    }
    std::ranges::fill(signals.quadratureMidFull, 0.0F);
    std::ranges::fill(signals.quadratureFull, 0.0F);
    lowpassesReady = true;
    quadratureMidReady = true;
    quadratureReady = true;
    dryPosition = 0;
    position = 0;
}

/// Selects whether the host renders offline, so the bank designs crossover kernels on the audio thread
/// and the output does not depend on the timing of the design thread.
void LinearPhaseStrip::setNonRealtime(const bool nonRealtime) noexcept
{
    offline = nonRealtime;
}

/// Starts gliding every control to its new target from the next processed sample,
/// and requests the crossovers, which the bank receives at the next partition boundary.
void LinearPhaseStrip::setTargets(const StripTargets& targets) noexcept
{
    controls.setTargets(targets);
    requestedCrossovers = targets.crossovers;
}

/// Applies the gains, Width, recovery, and band trims of every audible topology to one sample:
/// the single band, and the two, three, and four bands that the lowest crossovers split.
MidSideSample LinearPhaseStrip::processBands(
    const StripValues& values,
    const float mid,
    const float side,
    const float quadratureSide,
    const std::size_t index
) const noexcept
{
    MidSideSample result;
    const auto add = [&result](const float weight, const MidSideSample& sample) {
        result.mid += weight * sample.mid;
        result.side += weight * sample.side;
    };
    if (!isZero(values.topologies[0])) {
        add(values.topologies[0],
            processBand(mid, side, quadratureSide, values.midGain, values.sideGain, values.width, values.recovery));
    }
    const bool recovering = !isZero(values.recovery);
    for (std::size_t topology = 1; topology < TOPOLOGY_COUNT; ++topology) {
        if (isZero(values.topologies[topology])) {
            continue;
        }
        const std::size_t bandCount = topology + 1;
        TopologySplit split {
            .mids = splitSample(mid, signals.midLowpassed, index, bandCount),
            .sides = splitSample(side, signals.sideLowpassed, index, bandCount),
        };
        if (recovering && quadratureMidReady) {
            split.quadratureMids
                = splitSample(signals.quadratureMidFull[index], signals.quadratureMidLowpassed, index, bandCount);
        }
        if (recovering) {
            split.quadratures = splitSample(quadratureSide, signals.quadratureLowpassed, index, bandCount);
        }
        add(values.topologies[topology], sumBands(values, split, bandCount));
    }
    return result;
}

/// Returns Mid and Side of the bands that the solos mute, from the delayed input after the input stage,
/// weighted by the audible topologies. The single band has nothing muted.
/// Delta subtracts the unprocessed input without these bands, so it plays only what changed in the heard ones.
MidSideSample LinearPhaseStrip::mutedBands(
    const StripValues& values,
    const float mid,
    const float side,
    const std::size_t index
) const noexcept
{
    MidSideSample muted;
    for (std::size_t topology = 1; topology < TOPOLOGY_COUNT; ++topology) {
        if (isZero(values.topologies[topology])) {
            continue;
        }
        const std::size_t bandCount = topology + 1;
        const auto mids = splitSample(mid, signals.midLowpassed, index, bandCount);
        const auto sides = splitSample(side, signals.sideLowpassed, index, bandCount);
        for (std::size_t band = 0; band < bandCount; ++band) {
            const float share = values.topologies[topology] * (1.0F - values.bandLevels[band]);
            muted.mid += share * mids[band];
            muted.side += share * sides[band];
        }
    }
    return muted;
}

/// Applies the Mid gain and the band Mid trims and solos of every audible topology to one mono to mono sample.
float LinearPhaseStrip::processMonoBands(
    const StripValues& values,
    const float mid,
    const std::size_t index
) const noexcept
{
    float result = values.topologies[0] * mid * values.midGain;
    for (std::size_t topology = 1; topology < TOPOLOGY_COUNT; ++topology) {
        if (isZero(values.topologies[topology])) {
            continue;
        }
        const std::size_t bandCount = topology + 1;
        const auto bands = splitSample(mid, signals.midLowpassed, index, bandCount);
        float sum {0.0F};
        for (std::size_t band = 0; band < bandCount; ++band) {
            sum += values.bandLevels[band] * (bands[band] * (values.midGain * values.bandMidGains[band]));
        }
        result += values.topologies[topology] * sum;
    }
    return result;
}

/// Hands the filled input partition to the bank, which delays it and keeps its history,
/// delays the unprocessed input and the input stage values by the same half length,
/// and starts reading the new partition out.
/// The bank receives the requested crossovers first, after completing the previous partition's kernel switch,
/// so offline kernel design never replaces kernels that a partition still crossfades to.
void LinearPhaseStrip::advancePartition()
{
    bank.completePartition();
    bank.setCrossovers(requestedCrossovers, offline);
    bank.pushPartition(inputPartition, delayedPartition);
    const auto ringStart = static_cast<std::size_t>(dryPosition);
    delayPartition(stageRing, stagePartition, delayedStagePartition, ringStart);
    dryPosition = static_cast<int>(delayPartition(dryRing, rawPartition, dryPartition, ringStart));
    lowpassesReady = false;
    quadratureMidReady = false;
    quadratureReady = false;
}

/// Computes the band filters of the partition being read out once the controls of one sample need them:
/// the lowpasses while a band trim of an audible topology differs from unity or the solos mute a band,
/// and the quadrature outputs while recovery is engaged.
/// The bank computes them from its retained history, so computing them late gives the same samples as early.
/// Returns whether the sample uses the band split, so processing and filter requests share the same decision.
bool LinearPhaseStrip::prepareSignals(const StripValues& values, const bool stereo)
{
    const bool bands = usesBands(values, stereo);
    const bool lowpasses = bands && !lowpassesReady;
    const bool recovering = stereo && !isZero(values.recovery);
    const bool quadrature = recovering && !quadratureReady;
    const bool quadratureMid = recovering && bands && !quadratureMidReady && needsQuadratureMid(values);
    if (lowpasses || quadrature || quadratureMid) {
        bank.computeSignals(
            {.lowpasses = lowpasses, .quadrature = quadrature, .quadratureMid = quadratureMid}, signals
        );
        lowpassesReady = lowpassesReady || lowpasses;
        quadratureReady = quadratureReady || quadrature;
        quadratureMidReady = quadratureMidReady || quadratureMid;
    }
    return bands;
}

/// Processes a mono to mono block. A mono signal is its own Mid and has no Side,
/// so only the left polarity, the Mid gain, the band Mid trims and solos, the output gain, Delta, Listen,
/// and bypass act on it.
/// While the solos mute bands, Delta subtracts the unprocessed input without them:
/// the muted bands of the delayed input, turned back by the polarity they entered with.
void LinearPhaseStrip::processMono(const std::span<float> samples)
{
    const auto raw = channelSamples(rawPartition, 0);
    const auto input = channelSamples(inputPartition, 0);
    const auto delayed = channelSamples(delayedPartition, 0);
    const auto dry = channelSamples(dryPartition, 0);
    const auto enteringPolarity = channelSamples(stagePartition, STAGE_LEFT_POLARITY);
    const auto delayedPolarity = channelSamples(delayedStagePartition, STAGE_LEFT_POLARITY);
    const bool smoothing = controls.isSmoothing();
    auto values = controls.currentValues();
    for (auto& sample : samples) {
        if (smoothing) {
            values = controls.nextValues();
        }
        const auto index = static_cast<std::size_t>(position);
        raw[index] = sample;
        input[index] = isUnity(values.leftPolarity) ? sample : sample * values.leftPolarity;
        enteringPolarity[index] = values.leftPolarity;
        const bool bands = prepareSignals(values, false);
        float processed = delayed[index];
        float reference = dry[index];
        if (!isZero(values.delta) && mutesBands(values, trimmedBands(values))) {
            reference -= delayedPolarity[index] * mutedBands(values, processed, 0.0F, index).mid;
        }
        if (bands) {
            processed = processMonoBands(values, processed, index);
        } else if (!isUnity(values.midGain)) {
            processed *= values.midGain;
        }
        if (!isUnity(values.outputGain)) {
            processed *= values.outputGain;
        }
        const float changed = deltaSample(values, processed, reference);
        sample = bypassSample(values.wet, listenSample(values, changed, changed, 0.0F), dry[index]);
        if (++position == plugin_shared::PARTITION_SIZE) {
            advancePartition();
            position = 0;
        }
    }
}

/// Processes a stereo block: the swap and polarities enter the bank,
/// and the Mid/Side stage with recovery and bands, Pan, the output gain, Delta, Listen,
/// the bypass crossfade, and the Mono fold act on the delayed output, in that order.
/// Converting to Mid/Side and back is not bit-exact,
/// so the output keeps the delayed channels while the stage would leave them unchanged.
/// While the solos mute bands, Delta subtracts the unprocessed input without them:
/// the muted bands of the delayed input, turned back through the swap and polarities they entered with.
/// Those values are exact once settled and close during their glides.
void LinearPhaseStrip::processStereo(const std::span<float> left, const std::span<float> right)
{
    const auto rawLeft = channelSamples(rawPartition, 0);
    const auto rawRight = channelSamples(rawPartition, 1);
    const auto inputLeft = channelSamples(inputPartition, 0);
    const auto inputRight = channelSamples(inputPartition, 1);
    const auto delayedLeft = channelSamples(delayedPartition, 0);
    const auto delayedRight = channelSamples(delayedPartition, 1);
    const auto dryLeft = channelSamples(dryPartition, 0);
    const auto dryRight = channelSamples(dryPartition, 1);
    const auto enteringSwap = channelSamples(stagePartition, STAGE_SWAP);
    const auto enteringLeftPolarity = channelSamples(stagePartition, STAGE_LEFT_POLARITY);
    const auto enteringRightPolarity = channelSamples(stagePartition, STAGE_RIGHT_POLARITY);
    const auto delayedSwap = channelSamples(delayedStagePartition, STAGE_SWAP);
    const auto delayedLeftPolarity = channelSamples(delayedStagePartition, STAGE_LEFT_POLARITY);
    const auto delayedRightPolarity = channelSamples(delayedStagePartition, STAGE_RIGHT_POLARITY);
    const bool smoothing = controls.isSmoothing();
    auto values = controls.currentValues();
    for (std::size_t sample = 0; sample < left.size(); ++sample) {
        if (smoothing) {
            values = controls.nextValues();
        }
        const auto index = static_cast<std::size_t>(position);
        rawLeft[index] = left[sample];
        rawRight[index] = right[sample];
        float enteringLeft = left[sample];
        float enteringRight = right[sample];
        applySwap(values, enteringLeft, enteringRight);
        applyPolarities(values, enteringLeft, enteringRight);
        inputLeft[index] = enteringLeft;
        inputRight[index] = enteringRight;
        enteringSwap[index] = values.swap;
        enteringLeftPolarity[index] = values.leftPolarity;
        enteringRightPolarity[index] = values.rightPolarity;

        const bool bands = prepareSignals(values, true);
        const bool recovering = !isZero(values.recovery);
        float processedLeft = delayedLeft[index];
        float processedRight = delayedRight[index];
        float referenceLeft = dryLeft[index];
        float referenceRight = dryRight[index];
        if (!isZero(values.delta) && mutesBands(values, trimmedBands(values))) {
            const auto muted = mutedBands(
                values, (processedLeft + processedRight) * 0.5F, (processedLeft - processedRight) * 0.5F, index
            );
            float mutedLeft = muted.mid + muted.side;
            float mutedRight = muted.mid - muted.side;
            const StripValues stage {
                .swap = delayedSwap[index],
                .leftPolarity = delayedLeftPolarity[index],
                .rightPolarity = delayedRightPolarity[index],
            };
            applyPolarities(stage, mutedLeft, mutedRight);
            applySwap(stage, mutedLeft, mutedRight);
            referenceLeft -= mutedLeft;
            referenceRight -= mutedRight;
        }
        if (bands || recovering || !isUnity(values.midGain) || !isUnity(values.sideGain) || !isUnity(values.width)) {
            const float mid = (processedLeft + processedRight) * 0.5F;
            const float side = (processedLeft - processedRight) * 0.5F;
            const float quadrature = recovering ? signals.quadratureFull[index] : 0.0F;
            const auto midSide = bands
                ? processBands(values, mid, side, quadrature, index)
                : processBand(mid, side, quadrature, values.midGain, values.sideGain, values.width, values.recovery);
            processedLeft = midSide.mid + midSide.side;
            processedRight = midSide.mid - midSide.side;
        }
        applyPan(values, processedLeft, processedRight);
        if (!isUnity(values.outputGain)) {
            processedLeft *= values.outputGain;
            processedRight *= values.outputGain;
        }
        const float changedLeft = deltaSample(values, processedLeft, referenceLeft);
        const float changedRight = deltaSample(values, processedRight, referenceRight);
        const float mid = (changedLeft + changedRight) * 0.5F;
        const float side = (changedLeft - changedRight) * 0.5F;
        float outputLeft = bypassSample(values.wet, listenSample(values, changedLeft, mid, side), dryLeft[index]);
        float outputRight = bypassSample(values.wet, listenSample(values, changedRight, mid, side), dryRight[index]);
        applyMono(values, outputLeft, outputRight);
        left[sample] = outputLeft;
        right[sample] = outputRight;
        if (++position == plugin_shared::PARTITION_SIZE) {
            advancePartition();
            position = 0;
        }
    }
}
}  // namespace esgrove::ms_control
