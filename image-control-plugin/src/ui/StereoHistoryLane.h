/// Declares StereoHistoryLane, a read-only graph of one meter's recent correlation
/// and measured width from the editor's StereoHistory, with the latest values as readouts in its header.

#pragma once

#include "Parameters.h"
#include "ui/StereoHistory.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <cstddef>
#include <memory>

namespace esgrove::image_control
{
/// Height of a history lane with its header and margins, in pixels.
constexpr int STEREO_HISTORY_HEIGHT {72};
/// Highest measured width the lanes plot. Wider readings sit on the top edge with an over-range marker.
constexpr float HISTORY_WIDTH_DISPLAY_MAX {2.0F};

/// Plots correlation in yellow on -1 to +1 and measured width in blue on 0 to 2,
/// scrolling with the newest reading at the right edge.
/// When one pixel column covers several buckets, a translucent envelope shows their minima and maxima.
/// The editor owns the history and this lane, and calls refresh on the message thread after each push.
class StereoHistoryLane final : public juce::Component, public juce::SettableTooltipClient
{
public:
    StereoHistoryLane(const StereoHistory& source, std::size_t meter, const juce::String& displayName);

    ~StereoHistoryLane() override;

    StereoHistoryLane(const StereoHistoryLane&) = delete;
    StereoHistoryLane(StereoHistoryLane&&) = delete;
    StereoHistoryLane& operator=(const StereoHistoryLane&) = delete;
    StereoHistoryLane& operator=(StereoHistoryLane&&) = delete;

    [[nodiscard]] juce::String correlationText() const;
    [[nodiscard]] juce::String valueText() const;
    [[nodiscard]] juce::String widthText() const;
    [[nodiscard]] double spanSeconds() const noexcept;
    void refresh(double shownSpanSeconds);

    [[nodiscard]] std::unique_ptr<juce::AccessibilityHandler> createAccessibilityHandler() override;
    void paint(juce::Graphics& graphics) override;

private:
    [[nodiscard]] juce::Rectangle<float> plotBounds() const;
    [[nodiscard]] OptionalRef<const StereoHistoryBucket> latestBucket() const;

    /// Editor-owned history, which outlives this lane.
    const StereoHistory& history;
    /// Readouts the header last showed, so value changes repaint and notify assistive technology once.
    juce::String shownValue;
    /// Index of the plotted series, a band or FULL_BAND_METER.
    std::size_t series {0};
    /// Number of buckets when the lane last repainted.
    std::size_t paintedCount {0};
    /// History clock when the lane last repainted, in seconds.
    double paintedSeconds {0.0};
    /// Shown span, one of HISTORY_SPAN_CHOICES, in seconds.
    double span {DEFAULT_HISTORY_SECONDS};
};
}  // namespace esgrove::image_control
