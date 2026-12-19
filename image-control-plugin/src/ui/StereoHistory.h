/// Declares StereoHistory, the message-thread record of recent correlation and measured width
/// for each band and the full-band sum, which the history lanes draw.
/// It is bounded to the longest selectable span, advanced by elapsed seconds, and never serialized.

#pragma once

#include "dsp/BandCorrelation.h"

#include <array>
#include <cstddef>

namespace esgrove::image_control
{
/// Selectable history spans in seconds, from the shortest to the longest.
constexpr std::array<double, 4> HISTORY_SPAN_CHOICES {5.0, 10.0, 30.0, 60.0};
/// History span of new and older editor states, in seconds.
constexpr double DEFAULT_HISTORY_SECONDS {10.0};
/// Longest selectable history span, which bounds the retained buckets, in seconds.
constexpr double MAX_HISTORY_SECONDS {HISTORY_SPAN_CHOICES.back()};
/// Duration of one history bucket, fine enough that the shortest span keeps a smooth trace, in seconds.
constexpr double HISTORY_BUCKET_SECONDS {0.05};

/// Readings aggregated over one bucket. A series without an available reading in the bucket has no extrema.
struct StereoHistoryBucket final {
    /// Start of the bucket on the history clock, in seconds.
    double startSeconds {0.0};
    /// Lowest correlation in the bucket.
    float correlationMinimum {0.0F};
    /// Highest correlation in the bucket.
    float correlationMaximum {0.0F};
    /// Most recent correlation in the bucket.
    float correlationLast {0.0F};
    /// Lowest measured width in the bucket.
    float widthMinimum {0.0F};
    /// Highest measured width in the bucket, infinite when only Side had power.
    float widthMaximum {0.0F};
    /// Most recent measured width in the bucket, infinite when only Side had power.
    float widthLast {0.0F};
    /// Whether any correlation reading was available in the bucket.
    bool hasCorrelation {false};
    /// Whether any width reading was available in the bucket.
    bool hasWidth {false};
};

/// One meter's bounded bucket ring, oldest first.
/// Unavailable readings add nothing, so they leave gaps rather than zeros.
class StereoHistorySeries final
{
public:
    /// One bucket beyond the longest span retains the partial bucket at the trailing edge.
    static constexpr std::size_t CAPACITY {static_cast<std::size_t>(MAX_HISTORY_SECONDS / HISTORY_BUCKET_SECONDS) + 2};

    [[nodiscard]] const StereoHistoryBucket& bucket(std::size_t index) const;
    [[nodiscard]] std::size_t firstIndexWithin(double spanSeconds) const noexcept;
    [[nodiscard]] std::size_t size() const noexcept;
    void add(StereoReading reading, double nowSeconds) noexcept;
    void clear() noexcept;
    void expire(double nowSeconds) noexcept;

private:
    /// Ring storage, with size entries starting at begin.
    std::array<StereoHistoryBucket, CAPACITY> buckets {};
    /// Index of the oldest occupied bucket.
    std::size_t begin {0};
    /// Number of occupied buckets.
    std::size_t count {0};
};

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
        StereoReading fullBand,
        double elapsedSeconds
    ) noexcept;

private:
    /// One series per band, then the full band at FULL_BAND_METER.
    std::array<StereoHistorySeries, METER_COUNT> meters {};
    /// Time since the history was last cleared, in seconds.
    double clockSeconds {0.0};
};
}  // namespace esgrove::image_control
