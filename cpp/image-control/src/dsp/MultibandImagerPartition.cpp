/// Implements the partition mixing of MultibandImager.
/// Each completed partition is mixed from the requested linear-phase band outputs with smoothed controls,
/// or copied from the delayed input at neutral settings,
/// and the band and full-band correlation moments are accumulated from the mixed output.

#include "dsp/BandCorrelation.h"
#include "dsp/MultibandImager.h"
#include "Parameters.h"
#include "plugin-shared/dsp/BandRouting.h"
#include "plugin-shared/dsp/LinearPhaseBank.h"
#include "plugin-shared/dsp/SmoothedGain.h"

#include <algorithm>
#include <array>
#include <cstddef>
#include <span>

namespace esgrove::image_control
{
namespace
{
/// Reports whether any smoother in a per-band array is actively gliding.
bool anyBandSmoothing(const std::array<plugin_shared::SmoothedGain, BAND_COUNT>& smoothers)
{
    return std::ranges::any_of(smoothers, &plugin_shared::SmoothedGain::isSmoothing);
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

/// Reads one unrouted band and applies the same matrix to the ordinary and rotated signals.
/// The dry lowpasses stay untouched for soloed Delta.
plugin_shared::RoutedBand routedSample(
    const plugin_shared::BandSignals& bands,
    const plugin_shared::RoutingWeights& weights,
    const std::size_t band,
    const std::size_t sample,
    const float mid,
    const float side,
    const float recoveryGain
)
{
    const bool recovering = !juce::exactlyEqual(recoveryGain, 0.0F);
    return weights.apply(
        bandSample(bands.midLowpassed, band, sample, mid),
        bandSample(bands.sideLowpassed, band, sample, side),
        recovering && weights.mixesMidIntoSide()
            ? bandSample(bands.quadratureMidLowpassed, band, sample, bands.quadratureMidFull[sample])
            : 0.0F,
        recovering ? bandSample(bands.quadratureLowpassed, band, sample, bands.quadratureFull[sample]) : 0.0F
    );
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
    const bool routingActive = isRoutingActive();
    const bool centred = !routingActive && isCentred();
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
    if (anySmoothing || routingActive) {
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
            const auto routed = routedSample(
                bands, routingGlides[band].next(), band, sample, delayedMid, delayedSide, recoveryGains[band]
            );
            const float mid = midGains[band] * routed.mid + recoveryGains[band] * routed.quadratureSide;
            const float side = sideGains[band] * routed.side;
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
    if (anySmoothing || isRoutingActive()) {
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
    auto routing = routingGlides;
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
            const auto routed = stereo
                ? routedSample(bands, routing[band].next(), band, sample, delayedMid, delayedSide, recoveryWeight)
                : plugin_shared::RoutedBand {
                      .mid = bandSample(bands.midLowpassed, band, sample, delayedMid),
                      .side = 0.0F,
                      .quadratureSide = 0.0F,
                  };
            const float mid
                = midGains[band].getNextValue() * audible * routed.mid + recoveryWeight * routed.quadratureSide;
            const float pan = pans[band].getNextValue();
            const float side = sideGain * width * audible * routed.side;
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
    const bool recovering = isRecoveryActive();
    // A delayed retarget can hide a glide's earlier destination, so include moving controls even
    // when their current and final values would not recover this band.
    bool needsMid = false;
    if (recovering) {
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            const auto& width = widthSmoothers[band];
            const auto& recovery = recoverySmoothers[band];
            if (routingGlides[band].mayMixMidIntoSide() && (width.isSmoothing() || width.getCurrentValue() < 1.0F)
                && (recovery.isSmoothing() || recovery.getCurrentValue() > 0.0F))
            {
                needsMid = true;
                break;
            }
        }
    }
    linearBank.processPartition(
        inputBlock,
        delayedBlock,
        {.lowpasses = !neutralCopy || correlationEnabled, .quadrature = recovering, .quadratureMid = needsMid},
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
