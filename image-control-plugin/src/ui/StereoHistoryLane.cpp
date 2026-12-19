/// Implements StereoHistoryLane painting, readouts, and its read-only accessibility value.
/// Painting aggregates buckets per pixel column, so its cost follows the lane width rather than the span.

#include "ui/StereoHistoryLane.h"

#include "Parameters.h"
#include "ui/ImageControlLookAndFeel.h"
#include "ui/StereoHistory.h"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <functional>
#include <memory>
#include <optional>
#include <utility>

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

/// Readings of the buckets that fall into one pixel column.
struct ColumnReadings final {
    /// Column index from the left edge of the plot.
    int column {0};
    /// Lowest correlation in the column.
    float correlationMinimum {0.0F};
    /// Highest correlation in the column.
    float correlationMaximum {0.0F};
    /// Most recent correlation in the column.
    float correlationLast {0.0F};
    /// Lowest measured width in the column.
    float widthMinimum {0.0F};
    /// Highest measured width in the column.
    float widthMaximum {0.0F};
    /// Most recent measured width in the column.
    float widthLast {0.0F};
    /// Whether any bucket in the column had a correlation.
    bool hasCorrelation {false};
    /// Whether any bucket in the column had a width.
    bool hasWidth {false};
    /// Whether the column follows a time gap, so the traces do not join across it.
    bool afterGap {false};
};

/// Areas of one lane paint that map readings to positions.
struct LaneGeometry final {
    /// Plot area below the readout header.
    juce::Rectangle<float> plot;
    /// Plot area inset vertically, so the extremes of the traces stay visible.
    juce::Rectangle<float> trace;
};

/// Trace paths of one lane paint, and whether each continues from the previous column.
struct LaneTraces final {
    /// Path through the last correlation of each column.
    juce::Path correlation;
    /// Path through the last measured width of each column.
    juce::Path width;
    /// Whether the correlation path continues from the previous column.
    bool correlationOpen {false};
    /// Whether the width path continues from the previous column.
    bool widthOpen {false};
};

/// Horizontal margin, matching the correlation meters above the lanes, in pixels.
constexpr int LANE_MARGIN {10};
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

/// Folds a bucket into the readings of its column.
void accumulate(ColumnReadings& readings, const StereoHistoryBucket& bucket)
{
    if (bucket.hasCorrelation) {
        readings.correlationMinimum = readings.hasCorrelation
            ? std::min(readings.correlationMinimum, bucket.correlationMinimum)
            : bucket.correlationMinimum;
        readings.correlationMaximum = readings.hasCorrelation
            ? std::max(readings.correlationMaximum, bucket.correlationMaximum)
            : bucket.correlationMaximum;
        readings.correlationLast = bucket.correlationLast;
        readings.hasCorrelation = true;
    }
    if (bucket.hasWidth) {
        readings.widthMinimum
            = readings.hasWidth ? std::min(readings.widthMinimum, bucket.widthMinimum) : bucket.widthMinimum;
        readings.widthMaximum
            = readings.hasWidth ? std::max(readings.widthMaximum, bucket.widthMaximum) : bucket.widthMaximum;
        readings.widthLast = bucket.widthLast;
        readings.hasWidth = true;
    }
}

/// Continues a trace to a point, or starts a new segment after a gap or a column without that reading.
void extendTrace(juce::Path& trace, bool& open, const juce::Point<float> point, const bool afterGap)
{
    if (open && !afterGap) {
        trace.lineTo(point);
    } else {
        trace.startNewSubPath(point);
    }
    open = true;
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

/// Paints one column's envelopes and over-range mark, and extends the traces through its last readings.
/// A column without a reading ends that trace, so the next reading starts a new subpath.
void paintColumn(
    juce::Graphics& graphics,
    const LaneGeometry& geometry,
    LaneTraces& traces,
    const ColumnReadings& readings
)
{
    const auto blue = juce::Colour(palette::BLUE);
    const float x = geometry.plot.getX() + static_cast<float>(readings.column) + 0.5F;
    if (readings.hasWidth) {
        if (readings.widthMaximum > readings.widthMinimum) {
            const float top = widthY(geometry, readings.widthMaximum);
            graphics.setColour(blue.withAlpha(ENVELOPE_ALPHA));
            graphics.fillRect(x - 0.5F, top, 1.0F, widthY(geometry, readings.widthMinimum) - top);
        }
        if (readings.widthMaximum > HISTORY_WIDTH_DISPLAY_MAX) {
            graphics.setColour(blue);
            graphics.fillRect(x - 0.5F, geometry.plot.getY(), 1.0F, OVER_RANGE_MARKER_HEIGHT);
        }
        extendTrace(traces.width, traces.widthOpen, {x, widthY(geometry, readings.widthLast)}, readings.afterGap);
    } else {
        traces.widthOpen = false;
    }
    if (readings.hasCorrelation) {
        if (readings.correlationMaximum > readings.correlationMinimum) {
            const float top = correlationY(geometry, readings.correlationMaximum);
            graphics.setColour(juce::Colour(palette::YELLOW).withAlpha(ENVELOPE_ALPHA));
            graphics.fillRect(x - 0.5F, top, 1.0F, correlationY(geometry, readings.correlationMinimum) - top);
        }
        extendTrace(
            traces.correlation,
            traces.correlationOpen,
            {x, correlationY(geometry, readings.correlationLast)},
            readings.afterGap
        );
    } else {
        traces.correlationOpen = false;
    }
}
}  // namespace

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
        "Choose the span in Settings"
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

/// Returns the accessible summary of the latest values.
juce::String StereoHistoryLane::valueText() const
{
    const auto correlation = correlationText();
    const auto width = widthText();
    if (correlation.isEmpty() && width.isEmpty()) {
        return "Unavailable";
    }
    return "Correlation " + (correlation.isEmpty() ? juce::String("unavailable") : correlation) + ", width "
        + (width.isEmpty() ? juce::String("unavailable") : width);
}

/// Returns the span the lane shows, in seconds.
double StereoHistoryLane::spanSeconds() const noexcept
{
    return span;
}

/// Shows the given span and repaints when the traces would move by at least one pixel,
/// when buckets were added or cleared, or when the readouts change.
/// Runs on the message thread after the editor pushes new readings.
void StereoHistoryLane::refresh(const double shownSpanSeconds)
{
    const auto plot = plotBounds();
    const double secondsPerPixel = shownSpanSeconds / std::max(1.0, static_cast<double>(plot.getWidth()));
    const std::size_t count = history.series(series).size();
    const double now = history.nowSeconds();
    if (!juce::approximatelyEqual(shownSpanSeconds, span) || count != paintedCount
        || std::abs(now - paintedSeconds) >= secondsPerPixel)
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
/// Correlation 0 and width 1 share the centre line.
void StereoHistoryLane::paint(juce::Graphics& graphics)
{
    const auto yellow = juce::Colour(palette::YELLOW);
    const auto blue = juce::Colour(palette::BLUE);
    const auto header = getLocalBounds().reduced(LANE_MARGIN, 2).removeFromTop(HEADER_HEIGHT);
    graphics.setFont(monoFont(READOUT_FONT_HEIGHT));
    const auto correlation = correlationText();
    const auto width = widthText();
    graphics.setColour(correlation.isEmpty() ? juce::Colour(palette::GREY_MIDDLE) : yellow);
    graphics.drawText("Correlation " + correlation, header, juce::Justification::centredLeft);
    graphics.setColour(width.isEmpty() ? juce::Colour(palette::GREY_MIDDLE) : blue);
    graphics.drawText("Width " + width, header, juce::Justification::centredRight);

    const auto plot = plotBounds();
    graphics.setColour(juce::Colour(palette::GREY_MEDIUM_DARK));
    graphics.fillRoundedRectangle(plot, corner_radius::CONTROL);
    graphics.setColour(juce::Colour(palette::GREY_MEDIUM));
    graphics.fillRect(plot.getX(), std::round(plot.getCentreY()), plot.getWidth(), 1.0F);
    const auto& source = history.series(series);
    const int columns = static_cast<int>(plot.getWidth());
    if (source.size() == 0 || columns < 1) {
        return;
    }
    const LaneGeometry geometry {.plot = plot, .trace = plot.reduced(0.0F, TRACE_INSET)};
    const double now = history.nowSeconds();
    const double secondsPerPixel = span / static_cast<double>(columns);
    LaneTraces traces;

    std::optional<ColumnReadings> current;
    std::optional<double> previousStart;
    for (std::size_t index = source.firstIndexWithin(now, span); index < source.size(); ++index) {
        const auto& bucket = source.bucket(index);
        const double age = now - (bucket.startSeconds + HISTORY_BUCKET_SECONDS);
        const int column
            = std::clamp(columns - 1 - static_cast<int>(std::floor(age / secondsPerPixel)), 0, columns - 1);
        const bool afterGap
            = previousStart.has_value() && bucket.startSeconds - *previousStart > GAP_BUCKETS * HISTORY_BUCKET_SECONDS;
        previousStart = bucket.startSeconds;
        if (current.has_value() && (current->column != column || afterGap)) {
            paintColumn(graphics, geometry, traces, *current);
            current.reset();
        }
        if (!current.has_value()) {
            current = ColumnReadings {.column = column, .afterGap = afterGap};
        }
        accumulate(*current, bucket);
    }
    if (current.has_value()) {
        paintColumn(graphics, geometry, traces, *current);
    }
    const juce::PathStrokeType stroke(TRACE_THICKNESS, juce::PathStrokeType::curved, juce::PathStrokeType::rounded);
    graphics.setColour(blue);
    graphics.strokePath(traces.width, stroke);
    graphics.setColour(yellow);
    graphics.strokePath(traces.correlation, stroke);
}

/// Returns the plot area below the readout header.
juce::Rectangle<float> StereoHistoryLane::plotBounds() const
{
    auto area = getLocalBounds().reduced(LANE_MARGIN, 2);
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
