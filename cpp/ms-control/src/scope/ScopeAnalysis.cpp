/// Implements ScopeAnalysis: reading the scope queue in blocks of one source generation,
/// and feeding them to the sample displays, the spectral analysis, the position histogram, and the Mid/Side history.

#include "scope/ScopeAnalysis.h"

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "scope/ScopeHistogram.h"
#include "scope/ScopeHistory.h"
#include "scope/ScopeProjection.h"
#include "scope/ScopeSettings.h"
#include "scope/ScopeSpectralParticles.h"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <functional>
#include <iterator>
#include <optional>
#include <span>
#include <utility>

namespace esgrove::ms_control
{
namespace
{
/// Frames read from the queue at a time. The automatic gain holds one value over a block, about 10 ms.
constexpr std::size_t BLOCK_FRAMES {512};
/// Time without audio after which the host counts as stopped, longer than the gap between two large host blocks.
constexpr double STOPPED_SECONDS {0.25};

/// Returns the factor of the particle weights for a persistence.
/// A picture that fades slowly collects more particles, so each one weighs less.
/// The square root leaves a long persistence somewhat brighter, because it also shows more of the signal.
double persistenceWeight(const double persistenceSeconds)
{
    return std::sqrt(plugin_shared::DEFAULT_PERSISTENCE_SECONDS / persistenceSeconds);
}
}  // namespace

/// Starts without a stream. The queue must outlive this object.
ScopeAnalysis::ScopeAnalysis(plugin_shared::StereoSampleFifo& source) :
    fifo(source),
    analyzer(plugin_shared::SINGLE_TIER_LAYOUTS),
    leftBlock(BLOCK_FRAMES),
    rightBlock(BLOCK_FRAMES),
    epochBlock(BLOCK_FRAMES)
{
    analyzer.setFrameCallback([this](
                                  const std::span<const plugin_shared::SpectralPoint> points,
                                  const plugin_shared::SpectralFrameInfo& info
                              ) { appendSpectrum(points, info.frameSeconds); });
}

/// Returns the position histogram, which is empty while no pane shows it.
const ScopeHistogram& ScopeAnalysis::getHistogram() const noexcept
{
    return histogram;
}

/// Returns the Mid/Side history, or nothing before the first stream.
/// The reference stays valid until the next update.
plugin_shared::OptionalRef<const ScopeHistory> ScopeAnalysis::getHistory() const noexcept
{
    if (!history.has_value()) {
        return std::nullopt;
    }
    return std::cref(*history);
}

/// Reads the audio queued since the last call, `elapsedSeconds` ago,
/// and returns its particles, which are valid until the next call.
/// The histogram averages over audio time, so it fades by the display time when a stopped host sends no audio.
std::span<const plugin_shared::Particle> ScopeAnalysis::update(const double elapsedSeconds)
{
    particles.clear();
    if (readQueue()) {
        secondsWithoutAudio = 0.0;
        return particles;
    }
    secondsWithoutAudio += elapsedSeconds;
    if (secondsWithoutAudio >= STOPPED_SECONDS) {
        histogram.decay(elapsedSeconds);
    }
    return particles;
}

/// Processes the queued audio and returns whether there was any.
/// Frames from before the current source generation are dropped,
/// and a new generation or sample rate restarts every calculation.
/// Reads at most one full queue, so a fast producer cannot hold the message thread.
bool ScopeAnalysis::readQueue()
{
    const auto epoch = fifo.getEpoch();
    const double rate = fifo.getSampleRate();
    if (!plugin_shared::StereoSampleFifo::isStable(epoch) || epoch != fifo.getEpoch()) {
        return false;
    }
    if (streamEpoch != epoch) {
        restart(rate);
        streamEpoch = epoch;
    }
    int framesRead = 0;
    while (framesRead < plugin_shared::ANALYZER_FIFO_FRAMES) {
        const int count = fifo.pop(leftBlock, rightBlock, epochBlock);
        if (count == 0) {
            break;
        }
        framesRead += count;
        const auto epochs
            = std::span<const plugin_shared::AnalyzerEpoch>(epochBlock).first(static_cast<std::size_t>(count));
        const auto first = std::ranges::find(epochs, epoch);
        const auto last
            = std::ranges::find_if(first, epochs.end(), [epoch](const auto other) { return other != epoch; });
        const auto offset = static_cast<std::size_t>(std::distance(epochs.begin(), first));
        const auto frames = static_cast<std::size_t>(std::distance(first, last));
        if (frames > 0) {
            process(
                std::span<const float>(leftBlock).subspan(offset, frames),
                std::span<const float>(rightBlock).subspan(offset, frames)
            );
        }
    }
    return framesRead > 0;
}

/// Changes what to compute. A calculation that starts again after a pause starts empty,
/// and a new size of a pane keeps the state of every calculation.
void ScopeAnalysis::setSettings(ScopeAnalysisSettings newSettings)
{
    const bool hadHistogram = shows(ScopeDisplay::positionHistogram);
    const bool hadHistory = shows(ScopeDisplay::midSideHistory);
    const bool hadSpectrum = needsSpectrum();
    const bool sameDisplays = sameScopeDisplays(settings.panes, newSettings.panes);
    const bool sameColours = settings.colours == newSettings.colours;
    settings = std::move(newSettings);
    histogram.setPersistence(settings.persistenceSeconds);
    if (!sameDisplays || !sameColours) {
        createBuilders();
    }
    if (hadHistogram && !shows(ScopeDisplay::positionHistogram)) {
        histogram.clear();
    }
    if (history.has_value() && shows(ScopeDisplay::midSideHistory) && !hadHistory) {
        history->clear();
    }
    if (needsSpectrum() != hadSpectrum) {
        analyzer.clear();
        if (history.has_value()) {
            history->setCentreFrequency(std::nullopt);
        }
    }
}

/// Returns whether a pane shows a display.
bool ScopeAnalysis::shows(const ScopeDisplay display) const noexcept
{
    return std::ranges::contains(settings.panes, display, &ScopePane::display);
}

/// Returns whether a pane shows analyzed bins or colours the history by its spectral centre.
bool ScopeAnalysis::needsSpectrum() const noexcept
{
    return shows(ScopeDisplay::polarLevel) || shows(ScopeDisplay::positionHistogram)
        || (shows(ScopeDisplay::midSideHistory) && settings.colours == ScopeColours::frequency);
}

/// Follows the gain and appends the particles of every sample display for one block.
/// The builders carry their traces from block to block, so each pane has its own.
void ScopeAnalysis::appendSampleParticles(const std::span<const float> left, const std::span<const float> right)
{
    if (!gain.has_value() || !std::ranges::any_of(settings.panes, isSampleDisplay, &ScopePane::display)) {
        return;
    }
    for (std::size_t frame = 0; frame < left.size(); ++frame) {
        if (const auto point = projectLissajous(left[frame], right[frame])) {
            gain->follow(*point);
        }
    }
    const float linearGain = gain->getGain(settings.gain);
    for (std::size_t index = 0; index < settings.panes.size(); ++index) {
        const auto& pane = settings.panes.at(index);
        if (isSampleDisplay(pane.display)) {
            const auto built = builders.at(index).build(
                left,
                right,
                {
                    .viewport = pane.viewport,
                    .display = pane.display,
                    .trace = settings.trace,
                    .gain = linearGain,
                    .weight = persistenceWeight(settings.persistenceSeconds),
                }
            );
            particles.insert(particles.end(), built.begin(), built.end());
        }
    }
}

/// Appends one analyzed frame to every Polar level display and the histogram,
/// and gives its spectral centre to the history.
/// The analyzer calls it from process.
void ScopeAnalysis::appendSpectrum(
    const std::span<const plugin_shared::SpectralPoint> points,
    const double frameSeconds
)
{
    for (const auto& pane : settings.panes) {
        if (pane.display == ScopeDisplay::polarLevel) {
            appendSpectralParticles(
                points,
                frameSeconds,
                {
                    .viewport = pane.viewport,
                    .colours = settings.colours,
                    .meterRange = settings.meterRange,
                    .weight = persistenceWeight(settings.persistenceSeconds),
                },
                particles
            );
        }
    }
    if (shows(ScopeDisplay::positionHistogram)) {
        histogram.addFrame(points, frameSeconds);
    }
    if (history.has_value() && shows(ScopeDisplay::midSideHistory)) {
        history->setCentreFrequency(spectralCentreFrequency(points));
    }
}

/// Creates one particle builder per pane in the selected colours, once the sample rate is known.
void ScopeAnalysis::createBuilders()
{
    builders.clear();
    if (sampleRate <= 0.0) {
        return;
    }
    for (std::size_t index = 0; index < settings.panes.size(); ++index) {
        builders.emplace_back(sampleRate).setColours(settings.colours);
    }
}

/// Feeds one block of the current stream to the calculations that the panes need.
/// The spectrum comes first, so a history bucket that ends in the block takes its spectral centre.
void ScopeAnalysis::process(const std::span<const float> left, const std::span<const float> right)
{
    appendSampleParticles(left, right);
    if (needsSpectrum()) {
        analyzer.pushSamples(left, right);
    }
    if (history.has_value() && shows(ScopeDisplay::midSideHistory)) {
        for (std::size_t frame = 0; frame < left.size(); ++frame) {
            history->follow(left[frame], right[frame]);
        }
    }
}

/// Starts every calculation again for a new stream at a sample rate.
void ScopeAnalysis::restart(const double newSampleRate)
{
    if (juce::approximatelyEqual(sampleRate, newSampleRate)) {
        analyzer.clear();
    } else {
        analyzer.prepare(newSampleRate);
    }
    sampleRate = newSampleRate;
    gain.emplace(newSampleRate);
    histogram.clear();
    history.emplace(newSampleRate);
    createBuilders();
}

/// Returns whether a display draws the samples themselves.
bool isSampleDisplay(const ScopeDisplay display) noexcept
{
    return display == ScopeDisplay::lissajous || display == ScopeDisplay::polarSample;
}

/// Returns whether two lists of panes show the same displays in the same order, whatever their size.
bool sameScopeDisplays(const std::span<const ScopePane> first, const std::span<const ScopePane> second) noexcept
{
    return std::ranges::equal(first, second, {}, &ScopePane::display, &ScopePane::display);
}
}  // namespace esgrove::ms_control
