/// Implements the bounded StereoHistory buckets on the message thread.
/// Time advances only by the elapsed seconds the editor supplies, so refresh rate does not change the history.

#include "ui/StereoHistory.h"

#include "dsp/BandCorrelation.h"
#include "Parameters.h"

#include <algorithm>
#include <cmath>
#include <cstddef>

namespace esgrove::image_control
{
namespace
{
/// Returns the start of the bucket that contains a time on the history clock.
double bucketStart(const double seconds)
{
    return std::floor(seconds / HISTORY_BUCKET_SECONDS) * HISTORY_BUCKET_SECONDS;
}

/// Reports whether a correlation reading can be drawn: finite and inside its mathematical range.
bool isAvailableCorrelation(const float correlation)
{
    return std::isfinite(correlation) && correlation >= -1.0F && correlation <= 1.0F;
}

/// Reports whether a width reading can be drawn: non-negative, finite or the infinity of Side-only power.
bool isAvailableWidth(const float width)
{
    return !std::isnan(width) && width >= 0.0F;
}
}  // namespace

/// Returns a bucket by age, from 0 for the oldest to size() - 1 for the newest.
const StereoHistoryBucket& StereoHistorySeries::bucket(const std::size_t index) const
{
    return buckets.at((begin + index) % CAPACITY);
}

/// Returns the index of the oldest bucket that overlaps the trailing span ending at the newest bucket's clock.
/// Every span reads the same retained buckets, so changing the span reselects data without clearing it.
std::size_t StereoHistorySeries::firstIndexWithin(const double spanSeconds) const noexcept
{
    if (count == 0) {
        return 0;
    }
    const auto& newest = buckets[(begin + count - 1) % CAPACITY];
    const double oldestShown = newest.startSeconds + HISTORY_BUCKET_SECONDS - spanSeconds;
    std::size_t index = 0;
    while (index < count && buckets[(begin + index) % CAPACITY].startSeconds + HISTORY_BUCKET_SECONDS <= oldestShown) {
        ++index;
    }
    return index;
}

/// Returns the number of retained buckets.
std::size_t StereoHistorySeries::size() const noexcept
{
    return count;
}

/// Adds one reading at a time on the history clock, merging it into the newest bucket when they share a bucket.
/// A reading with neither value available adds nothing, so the series keeps a gap there.
void StereoHistorySeries::add(const StereoReading reading, const double nowSeconds) noexcept
{
    const bool hasCorrelation = isAvailableCorrelation(reading.correlation);
    const bool hasWidth = isAvailableWidth(reading.width);
    if (!hasCorrelation && !hasWidth) {
        return;
    }
    const double start = bucketStart(nowSeconds);
    if (count == 0 || start > buckets[(begin + count - 1) % CAPACITY].startSeconds) {
        if (count == CAPACITY) {
            begin = (begin + 1) % CAPACITY;
            --count;
        }
        buckets[(begin + count) % CAPACITY] = {.startSeconds = start};
        ++count;
    }
    auto& current = buckets[(begin + count - 1) % CAPACITY];
    if (hasCorrelation) {
        current.correlationMinimum
            = current.hasCorrelation ? std::min(current.correlationMinimum, reading.correlation) : reading.correlation;
        current.correlationMaximum
            = current.hasCorrelation ? std::max(current.correlationMaximum, reading.correlation) : reading.correlation;
        current.correlationLast = reading.correlation;
        current.hasCorrelation = true;
    }
    if (hasWidth) {
        current.widthMinimum = current.hasWidth ? std::min(current.widthMinimum, reading.width) : reading.width;
        current.widthMaximum = current.hasWidth ? std::max(current.widthMaximum, reading.width) : reading.width;
        current.widthLast = reading.width;
        current.hasWidth = true;
    }
}

/// Forgets every bucket.
void StereoHistorySeries::clear() noexcept
{
    begin = 0;
    count = 0;
}

/// Drops buckets that end before the longest span reaching back from the given time.
void StereoHistorySeries::expire(const double nowSeconds) noexcept
{
    const double oldestRetained = nowSeconds - MAX_HISTORY_SECONDS;
    while (count > 0 && buckets[begin].startSeconds + HISTORY_BUCKET_SECONDS <= oldestRetained) {
        begin = (begin + 1) % CAPACITY;
        --count;
    }
}

/// Returns one meter's series, a band index or FULL_BAND_METER.
const StereoHistorySeries& StereoHistory::series(const std::size_t meter) const
{
    return meters.at(meter);
}

/// Returns the history clock, the elapsed seconds accumulated since the last clear.
double StereoHistory::nowSeconds() const noexcept
{
    return clockSeconds;
}

/// Forgets every series and restarts the clock.
/// The editor calls this when its view is hidden and when the processor's monitoring generation changes.
void StereoHistory::clear() noexcept
{
    for (auto& meter : meters) {
        meter.clear();
    }
    clockSeconds = 0.0;
}

/// Advances the clock by real elapsed seconds and adds one reading per meter.
/// A step that is not finite, is negative, or exceeds the longest span would leave nothing displayable,
/// so it clears the history and starts again from this reading.
void StereoHistory::push(
    const BandCorrelations& correlations,
    const MeasuredWidths& widths,
    const StereoReading fullBand,
    const double elapsedSeconds
) noexcept
{
    if (!std::isfinite(elapsedSeconds) || elapsedSeconds < 0.0 || elapsedSeconds > MAX_HISTORY_SECONDS) {
        clear();
    } else {
        clockSeconds += elapsedSeconds;
    }
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        meters[band].expire(clockSeconds);
        meters[band].add({.correlation = correlations[band], .width = widths[band]}, clockSeconds);
    }
    meters[FULL_BAND_METER].expire(clockSeconds);
    meters[FULL_BAND_METER].add(fullBand, clockSeconds);
}
}  // namespace esgrove::image_control
