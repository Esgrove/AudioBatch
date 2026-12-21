/// Implements StereoHistoryLane painting, readouts, and its read-only accessibility value,
/// and historyBins, which groups the buckets into bins fixed on the history clock.
/// Painting aggregates buckets per bin of at least one pixel, so its cost follows the lane width rather than the span.

#include "ui/StereoHistoryLane.h"

#include "Parameters.h"
#include "shared/ui/PluginLookAndFeel.h"
#include "shared/ui/Theme.h"
#include "ui/StereoHistory.h"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <utility>
#include <vector>

namespace esgrove::image_control
{
namespace
{
/// Accessibility value of a history lane, with no editing action.
class HistoryAccessibleValue final : public juce::AccessibilityTextValueInterface
{
public:
    /// Keeps a reference to the lane, which owns and outlives its accessibility handler.
    explicit HistoryAccessibleValue(const StereoHistoryLane& owner) : lane(owner) {}

    /// Leaves the component lifetime with its owner.
    ~HistoryAccessibleValue() override = default;

    HistoryAccessibleValue(const HistoryAccessibleValue&) = delete;
    HistoryAccessibleValue(HistoryAccessibleValue&&) = delete;
    HistoryAccessibleValue& operator=(const HistoryAccessibleValue&) = delete;
    HistoryAccessibleValue& operator=(HistoryAccessibleValue&&) = delete;

    /// Reads the latest values or their unavailable status.
    [[nodiscard]] juce::String getCurrentValueAsString() const override
    {
        return lane.valueText();
    }
    /// Exposes measurements as read-only.
    [[nodiscard]] bool isReadOnly() const override
    {
        return true;
    }
    /// Ignores editing because the values come from the audio processor.
    void setValueAsString(const juce::String& /*value*/) override {}

private:
    /// The component that owns this value interface through its handler.
    const StereoHistoryLane& lane;
};

/// Areas of one lane paint that map readings to positions, the time to x mapping, and the readings it plots.
struct LaneGeometry final {
    /// Plot area below the readout header.
    juce::Rectangle<float> plot;
    /// Plot area inset vertically, so the extremes of the traces stay visible.
    juce::Rectangle<float> trace;
    /// History clock at the right edge of the plot, in seconds.
    double nowSeconds {0.0};
    /// Seconds of history per pixel.
    double secondsPerPixel {1.0};
    /// Whether the paint plots correlation.
    bool correlationShown {true};
    /// Whether the paint plots measured width.
    bool widthShown {true};
};

/// Trace paths of one lane paint, and whether each continues from the previous bin.
struct LaneTraces final {
    /// Path through the last correlation of each bin.
    juce::Path correlation;
    /// Path through the last measured width of each bin.
    juce::Path width;
    /// Whether the correlation path continues from the previous bin.
    bool correlationOpen {false};
    /// Whether the width path continues from the previous bin.
    bool widthOpen {false};
};

/// Vertical margin around the header and the plot, in pixels.
constexpr int LANE_VERTICAL_MARGIN {2};
/// Height of the readout header, in pixels.
constexpr int HEADER_HEIGHT {15};
/// Vertical inset of the traces inside the plot, so the extremes stay visible, in pixels.
constexpr float TRACE_INSET {3.0F};
/// Height of the over-range marker on the top edge, in pixels.
constexpr float OVER_RANGE_MARKER_HEIGHT {3.0F};
/// Font height of the readouts, in pixels.
constexpr float READOUT_FONT_HEIGHT {11.0F};
/// Stroke width of the traces, in pixels.
constexpr float TRACE_THICKNESS {1.5F};
/// Opacity of the min and max envelopes behind the traces.
constexpr float ENVELOPE_ALPHA {0.28F};
/// Buckets further apart than this many bucket durations leave a gap in the traces.
constexpr double GAP_BUCKETS {1.5};

/// Folds a bucket into the readings of its bin.
void accumulate(HistoryBin& bin, const StereoHistoryBucket& bucket)
{
    if (bucket.hasCorrelation) {
        bin.correlationMinimum = bin.hasCorrelation ? std::min(bin.correlationMinimum, bucket.correlationMinimum)
                                                    : bucket.correlationMinimum;
        bin.correlationMaximum = bin.hasCorrelation ? std::max(bin.correlationMaximum, bucket.correlationMaximum)
                                                    : bucket.correlationMaximum;
        bin.correlationLast = bucket.correlationLast;
        bin.hasCorrelation = true;
    }
    if (bucket.hasWidth) {
        bin.widthMinimum = bin.hasWidth ? std::min(bin.widthMinimum, bucket.widthMinimum) : bucket.widthMinimum;
        bin.widthMaximum = bin.hasWidth ? std::max(bin.widthMaximum, bucket.widthMaximum) : bucket.widthMaximum;
        bin.widthLast = bucket.widthLast;
        bin.hasWidth = true;
    }
}

/// Continues a trace to a point, or starts a new segment after a gap or a bin without that reading.
void extendTrace(juce::Path& trace, bool& open, const juce::Point<float> point, const bool afterGap)
{
    if (open && !afterGap) {
        trace.lineTo(point);
    } else {
        trace.startNewSubPath(point);
    }
    open = true;
}

/// Returns the x position of a time on the history clock, with the current time at the right edge of the plot.
/// Fractional positions let the traces scroll smoothly between pixels.
float timeX(const LaneGeometry& geometry, const double seconds)
{
    return geometry.plot.getRight() - static_cast<float>((geometry.nowSeconds - seconds) / geometry.secondsPerPixel);
}

/// Returns the vertical position of a correlation, from -1 at the bottom to +1 at the top of the trace area.
float correlationY(const LaneGeometry& geometry, const float value)
{
    return geometry.trace.getCentreY() - value * geometry.trace.getHeight() * 0.5F;
}

/// Returns the vertical position of a measured width, from mono at the bottom to the display maximum at the top.
float widthY(const LaneGeometry& geometry, const float value)
{
    return geometry.trace.getBottom()
        - std::min(value, HISTORY_WIDTH_DISPLAY_MAX) / HISTORY_WIDTH_DISPLAY_MAX * geometry.trace.getHeight();
}

/// Paints one bin's envelopes and over-range mark across its time,
/// and extends the traces through its last readings at its centre,
/// or at the current time for the newest bin that is still filling.
/// A bin without a reading ends that trace, so the next reading starts a new subpath.
void paintBin(juce::Graphics& graphics, const LaneGeometry& geometry, LaneTraces& traces, const HistoryBin& bin)
{
    const auto blue = juce::Colour(plugin_shared::activePalette().accent);
    const float left = timeX(geometry, bin.startSeconds);
    const float right = timeX(geometry, std::min(bin.endSeconds, geometry.nowSeconds));
    const float width = std::max(1.0F, right - left);
    const float x = timeX(geometry, std::min((bin.startSeconds + bin.endSeconds) * 0.5, geometry.nowSeconds));
    if (geometry.widthShown && bin.hasWidth) {
        if (bin.widthMaximum > bin.widthMinimum) {
            const float top = widthY(geometry, bin.widthMaximum);
            graphics.setColour(blue.withAlpha(ENVELOPE_ALPHA));
            graphics.fillRect(left, top, width, widthY(geometry, bin.widthMinimum) - top);
        }
        if (bin.widthMaximum > HISTORY_WIDTH_DISPLAY_MAX) {
            graphics.setColour(blue);
            graphics.fillRect(left, geometry.plot.getY(), width, OVER_RANGE_MARKER_HEIGHT);
        }
        extendTrace(traces.width, traces.widthOpen, {x, widthY(geometry, bin.widthLast)}, bin.afterGap);
    } else {
        traces.widthOpen = false;
    }
    if (geometry.correlationShown && bin.hasCorrelation) {
        if (bin.correlationMaximum > bin.correlationMinimum) {
            const float top = correlationY(geometry, bin.correlationMaximum);
            graphics.setColour(juce::Colour(plugin_shared::activePalette().caution).withAlpha(ENVELOPE_ALPHA));
            graphics.fillRect(left, top, width, correlationY(geometry, bin.correlationMinimum) - top);
        }
        extendTrace(
            traces.correlation, traces.correlationOpen, {x, correlationY(geometry, bin.correlationLast)}, bin.afterGap
        );
    } else {
        traces.correlationOpen = false;
    }
}
}  // namespace

/// Groups the buckets of the shown span into bins of at least one pixel and at least one bucket.
/// A bin's place is fixed on the history clock by the centre of its buckets,
/// so a bucket stays in the same bin with the same neighbours while time advances,
/// and the envelopes and traces only move instead of changing shape from frame to frame.
/// Buckets separated by a time gap never share a bin.
/// Runs on the message thread, oldest bin first.
std::vector<HistoryBin> historyBins(
    const StereoHistorySeries& source,
    const double nowSeconds,
    const double spanSeconds,
    const int columns
)
{
    std::vector<HistoryBin> bins;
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
        const bool afterGap
            = previousStart.has_value() && bucket.startSeconds - *previousStart > GAP_BUCKETS * HISTORY_BUCKET_SECONDS;
        previousStart = bucket.startSeconds;
        if (!currentIndex.has_value() || *currentIndex != binIndex || afterGap) {
            const double start = static_cast<double>(binIndex) * binSeconds;
            bins.push_back({.startSeconds = start, .endSeconds = start + binSeconds, .afterGap = afterGap});
            currentIndex = binIndex;
        }
        accumulate(bins.back(), bucket);
    }
    return bins;
}

/// Names the lane for assistive technology and explains the traces in its tooltip.
StereoHistoryLane::StereoHistoryLane(
    const StereoHistory& source,
    const std::size_t meter,
    const juce::String& displayName
) :
    history(source),
    series(meter)
{
    setTitle(displayName + " stereo history");
    setDescription(
        "Recent correlation from -1 to +1 and measured width from 0 to 2, with the newest reading on the right. "
        "Silence leaves gaps"
    );
    setTooltip(
        "Recent correlation in yellow, from -1 at the bottom to +1 at the top, "
        "and measured Side to Mid width in blue, from mono at the bottom to 2 at the top. "
        "The newest reading is on the right, wider readings are marked on the top edge, and silence leaves gaps. "
        "Choose the span and the readings in Settings"
    );
    shownValue = valueText();
}

/// Leaves the history with the editor that owns both.
StereoHistoryLane::~StereoHistoryLane() = default;

/// Returns the latest signed correlation, or an empty string when the latest bucket has none.
juce::String StereoHistoryLane::correlationText() const
{
    const auto bucket = latestBucket();
    if (!bucket.has_value() || !bucket->get().hasCorrelation) {
        return {};
    }
    const float value = bucket->get().correlationLast;
    return (value >= 0.0F ? "+" : "") + juce::String(value, 2);
}

/// Returns the latest measured width, "Side only" when only Side had power, or an empty string when unavailable.
juce::String StereoHistoryLane::widthText() const
{
    const auto bucket = latestBucket();
    if (!bucket.has_value() || !bucket->get().hasWidth) {
        return {};
    }
    const float value = bucket->get().widthLast;
    return std::isinf(value) ? juce::String("Side only") : juce::String(value, 2);
}

/// Returns the accessible summary of the latest values of the plotted readings.
juce::String StereoHistoryLane::valueText() const
{
    const bool correlationShown = traces != HistoryTraces::width;
    const bool widthShown = traces != HistoryTraces::correlation;
    const auto correlation = correlationShown ? correlationText() : juce::String();
    const auto width = widthShown ? widthText() : juce::String();
    if (correlation.isEmpty() && width.isEmpty()) {
        return "Unavailable";
    }
    const auto describe = [](const juce::String& name, const juce::String& value) {
        return name + " " + (value.isEmpty() ? juce::String("unavailable") : value);
    };
    if (!widthShown) {
        return describe("Correlation", correlation);
    }
    if (!correlationShown) {
        return describe("Width", width);
    }
    return describe("Correlation", correlation) + ", " + describe("width", width);
}

/// Returns the readings the lane plots.
HistoryTraces StereoHistoryLane::shownTraces() const noexcept
{
    return traces;
}

/// Returns the history clock the lane last repainted for, in seconds.
double StereoHistoryLane::shownSeconds() const noexcept
{
    return paintedSeconds;
}

/// Returns the span the lane shows, in seconds.
double StereoHistoryLane::spanSeconds() const noexcept
{
    return span;
}

/// Shows the given span and repaints whenever the history clock advanced while there is something to plot,
/// so the traces scroll on every display refresh, and when the span, the buckets, or the readouts change.
/// An empty lane repaints only when it changes, so hidden or silent history costs nothing.
/// Runs on the message thread after the editor pushes new readings.
void StereoHistoryLane::refresh(const double shownSpanSeconds)
{
    const std::size_t count = history.series(series).size();
    const double now = history.nowSeconds();
    if (!juce::approximatelyEqual(shownSpanSeconds, span) || count != paintedCount
        || (count > 0 && !juce::exactlyEqual(now, paintedSeconds)))
    {
        span = shownSpanSeconds;
        paintedCount = count;
        paintedSeconds = now;
        repaint();
    }
    auto value = valueText();
    if (value != shownValue) {
        shownValue = std::move(value);
        repaint();
        if (const auto* handler = getAccessibilityHandler()) {
            handler->notifyAccessibilityEvent(juce::AccessibilityEvent::valueChanged);
        }
    }
}

/// Selects the readings the lane plots and reads out, and repaints when they change.
/// Runs on the message thread when the editor applies its settings.
void StereoHistoryLane::setTraces(const HistoryTraces shown)
{
    if (shown == traces) {
        return;
    }
    traces = shown;
    repaint();
    auto value = valueText();
    if (value != shownValue) {
        shownValue = std::move(value);
        if (const auto* handler = getAccessibilityHandler()) {
            handler->notifyAccessibilityEvent(juce::AccessibilityEvent::valueChanged);
        }
    }
}

/// Exposes a named, read-only text value without actions.
std::unique_ptr<juce::AccessibilityHandler> StereoHistoryLane::createAccessibilityHandler()
{
    return std::make_unique<juce::AccessibilityHandler>(
        *this,
        juce::AccessibilityRole::image,
        juce::AccessibilityActions {},
        juce::AccessibilityHandler::Interfaces {std::make_unique<HistoryAccessibleValue>(*this)}
    );
}

/// Paints the readouts, the plot background with its centre line, the envelopes, the traces, and the over-range marks.
/// Correlation 0 and width 1 share the centre line. Bins at the left edge are clipped to the plot.
void StereoHistoryLane::paint(juce::Graphics& graphics)
{
    const auto yellow = juce::Colour(plugin_shared::activePalette().caution);
    const auto blue = juce::Colour(plugin_shared::activePalette().accent);
    const auto header = getLocalBounds().reduced(0, LANE_VERTICAL_MARGIN).removeFromTop(HEADER_HEIGHT);
    graphics.setFont(plugin_shared::monoFont(READOUT_FONT_HEIGHT));
    const bool correlationShown = traces != HistoryTraces::width;
    const bool widthShown = traces != HistoryTraces::correlation;
    if (correlationShown) {
        const auto correlation = correlationText();
        graphics.setColour(correlation.isEmpty() ? juce::Colour(plugin_shared::activePalette().muted) : yellow);
        graphics.drawText("Correlation " + correlation, header, juce::Justification::centredLeft);
    }
    if (widthShown) {
        const auto width = widthText();
        graphics.setColour(width.isEmpty() ? juce::Colour(plugin_shared::activePalette().muted) : blue);
        graphics.drawText(
            "Width " + width,
            header,
            correlationShown ? juce::Justification::centredRight : juce::Justification::centredLeft
        );
    }

    const auto plot = plotBounds();
    graphics.setColour(juce::Colour(plugin_shared::activePalette().field));
    graphics.fillRoundedRectangle(plot, plugin_shared::corner_radius::CONTROL);
    graphics.setColour(juce::Colour(plugin_shared::activePalette().control));
    graphics.fillRect(plot.getX(), std::round(plot.getCentreY()), plot.getWidth(), 1.0F);
    const int columns = static_cast<int>(plot.getWidth());
    const double now = history.nowSeconds();
    const auto bins = historyBins(history.series(series), now, span, columns);
    if (bins.empty()) {
        return;
    }
    const LaneGeometry geometry {
        .plot = plot,
        .trace = plot.reduced(0.0F, TRACE_INSET),
        .nowSeconds = now,
        .secondsPerPixel = span / static_cast<double>(plot.getWidth()),
        .correlationShown = correlationShown,
        .widthShown = widthShown,
    };
    const juce::Graphics::ScopedSaveState clip(graphics);
    graphics.reduceClipRegion(plot.getSmallestIntegerContainer());
    LaneTraces paths;
    for (const auto& bin : bins) {
        paintBin(graphics, geometry, paths, bin);
    }
    const juce::PathStrokeType stroke(TRACE_THICKNESS, juce::PathStrokeType::curved, juce::PathStrokeType::rounded);
    graphics.setColour(blue);
    graphics.strokePath(paths.width, stroke);
    graphics.setColour(yellow);
    graphics.strokePath(paths.correlation, stroke);
}

/// Returns the plot area below the readout header, across the full width of the lane.
juce::Rectangle<float> StereoHistoryLane::plotBounds() const
{
    auto area = getLocalBounds().reduced(0, LANE_VERTICAL_MARGIN);
    area.removeFromTop(HEADER_HEIGHT);
    return area.toFloat();
}

/// Returns the newest bucket while it is still current, so readouts go blank after the readings stop.
OptionalRef<const StereoHistoryBucket> StereoHistoryLane::latestBucket() const
{
    const auto& source = history.series(series);
    if (source.size() == 0) {
        return std::nullopt;
    }
    const auto& bucket = source.bucket(source.size() - 1);
    if (bucket.startSeconds + 2.0 * HISTORY_BUCKET_SECONDS <= history.nowSeconds()) {
        return std::nullopt;
    }
    return std::cref(bucket);
}
}  // namespace esgrove::image_control
