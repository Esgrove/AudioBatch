/// Declares StereoHistory, the message-thread record of recent correlation
/// and measured width for each band and the full-band sum, which the history lanes draw.
/// It is bounded to the longest selectable span, advanced by elapsed seconds, and never serialized.

#pragma once

#include "dsp/BandCorrelation.h"
#include "Parameters.h"
#include "plugin-shared/ui/HistorySeries.h"

#include <array>
#include <cstddef>

namespace esgrove::image_control
{
using plugin_shared::HISTORY_BUCKET_SECONDS;

/// Index of the correlation among the readings of a history.
constexpr std::size_t CORRELATION_READING {0};
/// Index of the measured width among the readings of a history.
constexpr std::size_t WIDTH_READING {1};
/// Number of readings each meter's history keeps.
constexpr std::size_t STEREO_READING_COUNT {2};

/// One meter's bucket ring. A width is infinite when only Side had power.
using StereoHistorySeries = plugin_shared::HistorySeries<STEREO_READING_COUNT>;
/// One bucket of a meter's history.
using StereoHistoryBucket = plugin_shared::HistoryBucket<STEREO_READING_COUNT>;
/// One bin of a meter's history, as a lane paints it.
using StereoHistoryBin = plugin_shared::HistoryBin<STEREO_READING_COUNT>;

/// The histories of every band meter and the full-band meter on one shared clock.
class StereoHistory final
{
public:
    [[nodiscard]] const StereoHistorySeries& series(std::size_t meter) const;
    [[nodiscard]] double nowSeconds() const noexcept;
    void clear() noexcept;
    void push(
        const BandCorrelations& correlations,
        const MeasuredWidths& widths,
        plugin_shared::StereoReading fullBand,
        double elapsedSeconds
    ) noexcept;

private:
    /// One series per band, then the full band at FULL_BAND_METER.
    std::array<StereoHistorySeries, METER_COUNT> meters {};
    /// Time since the history was last cleared, in seconds.
    double clockSeconds {0.0};
};
}  // namespace esgrove::image_control
