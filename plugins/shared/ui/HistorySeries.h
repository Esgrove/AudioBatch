/// Declares HistorySeries, a bounded message-thread ring of recent readings for a history graph,
/// historyBins, which groups its buckets into bins fixed on the history clock for painting,
/// and the selectable spans of the graphs.
/// Both work for any fixed number of readings, and each reading is available or absent on its own.

#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <vector>

namespace esgrove::plugin_shared
{
/// Selectable history spans in seconds, from the shortest to the longest.
constexpr std::array<double, 4> HISTORY_SPAN_CHOICES {5.0, 10.0, 30.0, 60.0};
/// History span of new states and of states without a valid choice, in seconds.
constexpr double DEFAULT_HISTORY_SECONDS {10.0};
/// Longest selectable history span, which bounds the retained history, in seconds.
constexpr double MAX_HISTORY_SECONDS {HISTORY_SPAN_CHOICES.back()};
/// Duration of one history bucket, fine enough that the shortest span keeps a smooth trace, in seconds.
constexpr double HISTORY_BUCKET_SECONDS {0.05};
/// Buckets further apart than this many bucket durations leave a gap between their bins.
constexpr double HISTORY_GAP_BUCKETS {1.5};

/// One reading aggregated over a stretch of the history clock.
struct HistoryReading final {
    /// Lowest value.
    float minimum {0.0F};
    /// Highest value.
    float maximum {0.0F};
    /// Most recent value.
    float last {0.0F};
    /// Whether any value arrived. Without one the other members hold nothing to draw.
    bool available {false};
};

/// The values of one moment, one per reading, without those that are unavailable.
template<std::size_t ReadingCount>
using HistoryValues = std::array<std::optional<float>, ReadingCount>;

/// Readings aggregated over one bucket.
template<std::size_t ReadingCount>
struct HistoryBucket final {
    /// Start of the bucket on the history clock, in seconds.
    double startSeconds {0.0};
    /// Each reading over the bucket.
    std::array<HistoryReading, ReadingCount> readings {};
};

/// Readings of the buckets that share one bin of a graph: a stretch of the history clock at least one pixel wide.
/// Bins are fixed on the history clock rather than counted back from the newest reading,
/// so the same buckets stay together while the graph scrolls and a trace keeps its shape.
template<std::size_t ReadingCount>
struct HistoryBin final {
    /// Start of the bin on the history clock, in seconds.
    double startSeconds {0.0};
    /// End of the bin on the history clock, in seconds.
    double endSeconds {0.0};
    /// Each reading over the bin.
    std::array<HistoryReading, ReadingCount> readings {};
    /// Whether the bin follows a time gap, so traces do not join across it.
    bool afterGap {false};
};

/// Folds a later stretch of one reading into an earlier one. An unavailable stretch changes nothing.
inline void mergeHistoryReading(HistoryReading& earlier, const HistoryReading& later) noexcept
{
    if (!later.available) {
        return;
    }
    earlier.minimum = earlier.available ? std::min(earlier.minimum, later.minimum) : later.minimum;
    earlier.maximum = earlier.available ? std::max(earlier.maximum, later.maximum) : later.maximum;
    earlier.last = later.last;
    earlier.available = true;
}

/// A bounded bucket ring of one graph's readings, oldest first.
/// A moment without any reading adds no bucket, so it leaves a gap rather than zeros.
template<std::size_t ReadingCount>
class HistorySeries final
{
public:
    /// One bucket beyond the longest span retains the partial bucket at the trailing edge.
    static constexpr std::size_t CAPACITY {static_cast<std::size_t>(MAX_HISTORY_SECONDS / HISTORY_BUCKET_SECONDS) + 2};

    /// Returns a bucket by age, from 0 for the oldest to size() - 1 for the newest.
    [[nodiscard]] const HistoryBucket<ReadingCount>& bucket(const std::size_t index) const
    {
        return buckets.at((begin + index) % CAPACITY);
    }

    /// Returns the index of the oldest bucket that overlaps the trailing span ending at the given clock time,
    /// or size() when none does.
    /// Every span reads the same retained buckets, so changing the span reselects data without clearing it.
    [[nodiscard]] std::size_t firstIndexWithin(const double nowSeconds, const double spanSeconds) const noexcept
    {
        const double oldestShown = nowSeconds - spanSeconds;
        std::size_t index = 0;
        while (index < count
               && buckets[(begin + index) % CAPACITY].startSeconds + HISTORY_BUCKET_SECONDS <= oldestShown)
        {
            ++index;
        }
        return index;
    }

    /// Returns the number of retained buckets.
    [[nodiscard]] std::size_t size() const noexcept
    {
        return count;
    }

    /// Adds the values of one moment on the history clock,
    /// merging them into the newest bucket when they share a bucket.
    /// The caller passes no value for a reading that cannot be drawn.
    void add(const HistoryValues<ReadingCount>& values, const double nowSeconds) noexcept
    {
        if (std::ranges::none_of(values, [](const std::optional<float>& value) { return value.has_value(); })) {
            return;
        }
        const double start = std::floor(nowSeconds / HISTORY_BUCKET_SECONDS) * HISTORY_BUCKET_SECONDS;
        if (count == 0 || start > buckets[(begin + count - 1) % CAPACITY].startSeconds) {
            if (count == CAPACITY) {
                begin = (begin + 1) % CAPACITY;
                --count;
            }
            buckets[(begin + count) % CAPACITY] = {.startSeconds = start};
            ++count;
        }
        auto& current = buckets[(begin + count - 1) % CAPACITY];
        for (std::size_t reading = 0; reading < ReadingCount; ++reading) {
            if (const auto& value = values[reading]; value.has_value()) {
                mergeHistoryReading(
                    current.readings[reading], {.minimum = *value, .maximum = *value, .last = *value, .available = true}
                );
            }
        }
    }

    /// Forgets every bucket.
    void clear() noexcept
    {
        begin = 0;
        count = 0;
    }

    /// Drops buckets that end before the longest span reaching back from the given time.
    void expire(const double nowSeconds) noexcept
    {
        const double oldestRetained = nowSeconds - MAX_HISTORY_SECONDS;
        while (count > 0 && buckets[begin].startSeconds + HISTORY_BUCKET_SECONDS <= oldestRetained) {
            begin = (begin + 1) % CAPACITY;
            --count;
        }
    }

private:
    /// Ring storage, with count entries starting at begin.
    std::array<HistoryBucket<ReadingCount>, CAPACITY> buckets {};
    /// Index of the oldest occupied bucket.
    std::size_t begin {0};
    /// Number of occupied buckets.
    std::size_t count {0};
};

/// Groups the buckets of the shown span into bins of at least one of the given columns and at least one bucket.
/// A bin's place is fixed on the history clock by the centre of its buckets,
/// so a bucket stays in the same bin with the same neighbours while time advances,
/// and the envelopes and traces only move instead of changing shape from frame to frame.
/// Buckets separated by a time gap never share a bin.
/// Runs on the message thread, oldest bin first.
template<std::size_t ReadingCount>
[[nodiscard]] std::vector<HistoryBin<ReadingCount>> historyBins(
    const HistorySeries<ReadingCount>& source,
    const double nowSeconds,
    const double spanSeconds,
    const int columns
)
{
    std::vector<HistoryBin<ReadingCount>> bins;
    if (columns < 1 || !(spanSeconds > 0.0)) {
        return bins;
    }
    const double binSeconds = std::max(spanSeconds / static_cast<double>(columns), HISTORY_BUCKET_SECONDS);
    std::optional<std::int64_t> currentIndex;
    std::optional<double> previousStart;
    for (std::size_t index = source.firstIndexWithin(nowSeconds, spanSeconds); index < source.size(); ++index) {
        const auto& bucket = source.bucket(index);
        const auto binIndex
            = static_cast<std::int64_t>(std::floor((bucket.startSeconds + HISTORY_BUCKET_SECONDS * 0.5) / binSeconds));
        const bool afterGap = previousStart.has_value()
            && bucket.startSeconds - *previousStart > HISTORY_GAP_BUCKETS * HISTORY_BUCKET_SECONDS;
        previousStart = bucket.startSeconds;
        if (!currentIndex.has_value() || *currentIndex != binIndex || afterGap) {
            const double start = static_cast<double>(binIndex) * binSeconds;
            bins.push_back({.startSeconds = start, .endSeconds = start + binSeconds, .afterGap = afterGap});
            currentIndex = binIndex;
        }
        for (std::size_t reading = 0; reading < ReadingCount; ++reading) {
            mergeHistoryReading(bins.back().readings[reading], bucket.readings[reading]);
        }
    }
    return bins;
}
}  // namespace esgrove::plugin_shared
