/// Implements StereoHistory on the message thread: which readings can be drawn, and the clock its series share.
/// Time advances only by the elapsed seconds the editor supplies, so refresh rate does not change the history.

#include "ui/StereoHistory.h"

#include "dsp/BandCorrelation.h"
#include "Parameters.h"
#include "plugin-shared/dsp/StereoMoments.h"
#include "plugin-shared/ui/HistorySeries.h"

#include <cmath>
#include <cstddef>

namespace esgrove::image_control
{
namespace
{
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

/// Returns a meter's reading as the values of its history, without those that cannot be drawn.
plugin_shared::HistoryValues<STEREO_READING_COUNT> historyValues(const plugin_shared::StereoReading reading)
{
    plugin_shared::HistoryValues<STEREO_READING_COUNT> values;
    if (isAvailableCorrelation(reading.correlation)) {
        values[CORRELATION_READING] = reading.correlation;
    }
    if (isAvailableWidth(reading.width)) {
        values[WIDTH_READING] = reading.width;
    }
    return values;
}
}  // namespace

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
    const plugin_shared::StereoReading fullBand,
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
        meters[band].add(historyValues({.correlation = correlations[band], .width = widths[band]}), clockSeconds);
    }
    meters[FULL_BAND_METER].expire(clockSeconds);
    meters[FULL_BAND_METER].add(historyValues(fullBand), clockSeconds);
}
}  // namespace esgrove::image_control
