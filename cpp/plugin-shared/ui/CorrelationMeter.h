/// Declares CorrelationMeter,
/// a read-only horizontal stereo correlation meter with live, smoothed, and recent-range indicators,
/// which ImageControl shows for each band and the full band, and MS Control for its output.

#pragma once

#include "plugin-shared/ParameterSupport.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <cstddef>
#include <memory>
#include <optional>

namespace esgrove::plugin_shared
{
namespace test
{
struct CorrelationMeterTestAccess;
}

/// Observed extrema within one display-history bucket.
struct CorrelationHistoryBucket final {
    /// Start of the bucket on the meter's relative clock, in seconds.
    double startSeconds {0.0};
    /// Lowest live reading observed in this bucket.
    float minimum {0.0F};
    /// Highest live reading observed in this bucket.
    float maximum {0.0F};
    /// Most recent observation of the minimum, for continuous fading without bucket-boundary steps.
    double minimumSeconds {0.0};
    /// Most recent observation of the maximum, for continuous fading without bucket-boundary steps.
    double maximumSeconds {0.0};
};

/// A read-only horizontal correlation meter with live, smoothed, and recent-range indicators.
/// Its track spans the full width, so it lines up with the band strip or panel content below it.
/// Message-thread history is bounded, never serialized, and clears when measurements are unavailable.
class CorrelationMeter final : public juce::Component, public juce::SettableTooltipClient
{
public:
    explicit CorrelationMeter(const juce::String& band);

    [[nodiscard]] juce::Rectangle<float> trackBounds() const;
    [[nodiscard]] juce::String readoutText() const;
    [[nodiscard]] juce::String valueText() const;
    [[nodiscard]] std::optional<juce::Range<float>> recentRange() const;
    [[nodiscard]] std::optional<float> trendValue() const;
    void clearHistory();
    void setCorrelation(
        float value,
        double elapsedSeconds = 0.0,
        double persistenceSeconds = DEFAULT_PERSISTENCE_SECONDS
    );
    void setSmoothedReadout(bool smoothed);

    [[nodiscard]] std::unique_ptr<juce::AccessibilityHandler> createAccessibilityHandler() override;
    void paint(juce::Graphics& graphics) override;

private:
    friend struct test::CorrelationMeterTestAccess;

    [[nodiscard]] bool updateRangeIntensity(double persistenceSeconds);
    void advanceHistory(float value, double elapsedSeconds, double persistenceSeconds);

    /// Fixed spatial resolution of the soft range field, independent of component width and display refresh rate.
    static constexpr std::size_t RANGE_INTENSITY_SAMPLES {129};
    /// Bucket resolution bounds late expiry of an observed extreme to at most 1/120 second.
    static constexpr double HISTORY_BUCKET_SECONDS {1.0 / 120.0};
    /// One extra bucket retains the partial bucket at the maximum trailing-window boundary.
    static constexpr std::size_t HISTORY_CAPACITY {
        static_cast<std::size_t>(MAX_PERSISTENCE_SECONDS / HISTORY_BUCKET_SECONDS) + 2,
    };

    /// Observations covering maximum Persistence, regardless of the currently selected window.
    std::array<CorrelationHistoryBucket, HISTORY_CAPACITY> history {};
    /// Soft spatial coverage of recent observations, fading continuously to zero within Persistence.
    std::array<float, RANGE_INTENSITY_SAMPLES> rangeIntensity {};
    /// Last finite correlation, or empty for silence and other unavailable measurements.
    std::optional<float> correlation;
    /// Display-only exponential average, initialized directly from the first valid measurement.
    std::optional<float> trend;
    /// Extrema of display-observed readings within the selected trailing window.
    std::optional<juce::Range<float>> range;
    /// Whether visual and accessible numbers follow the trend instead of the live marker.
    bool smoothedReadout {true};
    /// Relative elapsed time since history was last cleared, in seconds.
    double historySeconds {0.0};
    /// Index of the oldest occupied history bucket.
    std::size_t historyBegin {0};
    /// Number of occupied history buckets.
    std::size_t historyCount {0};
};
}  // namespace esgrove::plugin_shared
