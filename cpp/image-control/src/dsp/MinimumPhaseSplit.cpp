/// Implements MinimumPhaseSplit: the per-sample Linkwitz-Riley split of Mid, Side, and the quadrature Side,
/// the recovery allpass crossfade, the crossover glides, and the cumulative band sums the imager mixes.

#include "dsp/MinimumPhaseSplit.h"

#include "Parameters.h"
#include "plugin-shared/dsp/LinearPhaseBank.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/dsp/QuadratureAllpass.h"
#include "plugin-shared/dsp/SmoothedGain.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <algorithm>
#include <array>
#include <cstddef>
#include <span>

namespace esgrove::image_control
{
namespace
{
/// Index of Mid in the splitter array.
constexpr std::size_t MID_SIGNAL {0};
/// Index of the ordinary Side in the splitter array.
constexpr std::size_t SIDE_SIGNAL {1};
/// Index of the quadrature Side in the splitter array.
constexpr std::size_t QUADRATURE_SIGNAL {2};
/// Rotated Mid shares the crossover coefficients but keeps its own history.
constexpr std::size_t QUADRATURE_MID_SIGNAL {3};

/// Returns the weighted blend of a direct and an allpass-filtered sample. A settled weight returns either exactly.
double blendFiltered(const float weight, const double direct, const double filtered)
{
    if (juce::exactlyEqual(weight, 1.0F)) {
        return filtered;
    }
    if (juce::exactlyEqual(weight, 0.0F)) {
        return direct;
    }
    return (1.0 - static_cast<double>(weight)) * direct + static_cast<double>(weight) * filtered;
}

/// Writes the cumulative sums of one sample's bands as the lowpasses, and returns the sum of every band.
double writeCumulative(
    const std::array<double, plugin_shared::MAX_SPLIT_BANDS>& bands,
    plugin_shared::LowpassSignals& lowpassed,
    const std::size_t sample
)
{
    double sum {0.0};
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        sum += bands[crossover];
        lowpassed[crossover][sample] = static_cast<float>(sum);
    }
    return sum + bands[CROSSOVER_COUNT];
}
}  // namespace

/// Designs the quadrature allpass pair for a sample rate, jumps the crossover glides to ordered crossovers,
/// designs their coefficients, and clears every filter.
/// Runs before processing starts, off the audio thread and never concurrently with process.
void MinimumPhaseSplit::prepare(
    const double newSampleRate,
    const Crossovers& crossovers,
    const plugin_shared::CrossoverSlope newSlope
)
{
    sampleRate = newSampleRate;
    slope = newSlope;
    const auto design = plugin_shared::designQuadraturePair(sampleRate);
    referenceMid.configure(design.reference, design.referenceSections, false);
    referenceSide.configure(design.reference, design.referenceSections, false);
    quadratureMid.configure(design.quadrature, design.quadratureSections, true);
    quadratureSide.configure(design.quadrature, design.quadratureSections, true);
    allpassSmoother.reset(sampleRate, GAIN_SMOOTHING_SECONDS);
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        crossoverSmoothers[crossover].reset(sampleRate, GAIN_SMOOTHING_SECONDS);
        crossoverSmoothers[crossover].setCurrentAndTargetValue(crossovers[crossover]);
    }
    reset();
}

/// Splits the first length samples of the input's channels into the band signals and writes their reference,
/// the sum of every band, into the reference buffer. A mono input has only Mid, so its Side signals stay unwritten.
/// A non-finite input sample would stay in the recursive filter state,
/// so a block that leaves any state non-finite clears the filters, and the next block starts without that history.
/// Runs on the audio thread without allocating.
void MinimumPhaseSplit::process(
    const juce::AudioBuffer<float>& input,
    const int channels,
    const std::size_t length,
    plugin_shared::BandSignals& signals,
    juce::AudioBuffer<float>& reference
) noexcept
{
    const bool stereo = channels == 2;
    const std::span<const float> left {input.getReadPointer(0), length};
    const std::span<const float> right {input.getReadPointer(stereo ? 1 : 0), length};
    const std::span<float> referenceLeft {reference.getWritePointer(0), length};
    const std::span<float> referenceRight {reference.getWritePointer(stereo ? 1 : 0), length};
    const bool moving = std::ranges::any_of(crossoverSmoothers, &plugin_shared::SmoothedGain::isSmoothing);
    for (std::size_t sample = 0; sample < length; ++sample) {
        if (moving) {
            Crossovers crossovers {};
            for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
                crossovers[crossover] = crossoverSmoothers[crossover].getNextValue();
            }
            design(crossovers);
        }
        if (!stereo) {
            const auto bands = splitters[MID_SIGNAL].process(static_cast<double>(left[sample]), coefficients);
            referenceLeft[sample] = static_cast<float>(writeCumulative(bands, signals.midLowpassed, sample));
            continue;
        }
        const double mid = (static_cast<double>(left[sample]) + static_cast<double>(right[sample])) * 0.5;
        const double side = (static_cast<double>(left[sample]) - static_cast<double>(right[sample])) * 0.5;
        const float weight = allpassSmoother.getNextValue();
        const double sourceMid = blendFiltered(weight, mid, referenceMid.process(mid));
        const double sourceSide = blendFiltered(weight, side, referenceSide.process(side));
        const double quadrature = quadratureSide.process(side);
        const double midSum
            = writeCumulative(splitters[MID_SIGNAL].process(sourceMid, coefficients), signals.midLowpassed, sample);
        const double sideSum
            = writeCumulative(splitters[SIDE_SIGNAL].process(sourceSide, coefficients), signals.sideLowpassed, sample);
        signals.quadratureMidFull[sample] = static_cast<float>(writeCumulative(
            splitters[QUADRATURE_MID_SIGNAL].process(quadratureMid.process(mid), coefficients),
            signals.quadratureMidLowpassed,
            sample
        ));
        signals.quadratureFull[sample] = static_cast<float>(writeCumulative(
            splitters[QUADRATURE_SIGNAL].process(quadrature, coefficients), signals.quadratureLowpassed, sample
        ));
        referenceLeft[sample] = static_cast<float>(midSum + sideSum);
        referenceRight[sample] = static_cast<float>(midSum - sideSum);
    }
    const bool finite = referenceMid.hasFiniteState() && referenceSide.hasFiniteState()
        && quadratureSide.hasFiniteState() && quadratureMid.hasFiniteState()
        && std::ranges::all_of(splitters, &plugin_shared::LinkwitzRileySplitter::hasFiniteState);
    if (!finite) {
        clearFilters();
    }
}

/// Clears the history of every allpass path and splitter without changing the coefficients or the glides.
void MinimumPhaseSplit::clearFilters() noexcept
{
    referenceMid.reset();
    referenceSide.reset();
    quadratureMid.reset();
    quadratureSide.reset();
    for (auto& splitter : splitters) {
        splitter.reset();
    }
}

/// Jumps the glides to their targets and clears every filter, so processing continues without old history.
void MinimumPhaseSplit::reset() noexcept
{
    clearFilters();
    allpassSmoother.setCurrentAndTargetValue(allpassSmoother.getTargetValue());
    Crossovers crossovers {};
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        auto& smoother = crossoverSmoothers[crossover];
        smoother.setCurrentAndTargetValue(smoother.getTargetValue());
        crossovers[crossover] = smoother.getCurrentValue();
    }
    design(crossovers);
}

/// Starts gliding the crossovers to new ordered frequencies from the next processed sample.
/// An unchanged target keeps its glide running.
void MinimumPhaseSplit::setCrossovers(const Crossovers& crossovers) noexcept
{
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        crossoverSmoothers[crossover].setTargetValue(crossovers[crossover]);
    }
}

/// Engages or releases the reference allpass of Mid and Side, which recovery needs, with a crossfade.
void MinimumPhaseSplit::setRecovering(const bool recovering) noexcept
{
    allpassSmoother.setTargetValue(recovering ? 1.0F : 0.0F);
}

/// Changes the slope of the crossovers.
/// The filters of the two slopes have different states, so the caller fades the output around the change
/// and resets the split.
void MinimumPhaseSplit::setSlope(const plugin_shared::CrossoverSlope newSlope) noexcept
{
    slope = newSlope;
    design(designedCrossovers);
}

/// Designs the coefficients of the three crossovers for the splitters, once for all of them.
void MinimumPhaseSplit::design(const Crossovers& crossovers) noexcept
{
    designedCrossovers = crossovers;
    coefficients = plugin_shared::designSplit(crossovers, sampleRate, slope);
}
}  // namespace esgrove::image_control
