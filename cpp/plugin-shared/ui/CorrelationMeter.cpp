/// Implements CorrelationMeter: live correlation readouts, bounded time-based history,
/// and layered meter indicators.

#include "plugin-shared/ui/CorrelationMeter.h"

#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/Theme.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <limits>
#include <memory>
#include <optional>

namespace esgrove::plugin_shared
{
namespace
{
/// Accessibility value of a correlation meter, with no editing action or misleading numeric silence value.
class CorrelationAccessibleValue final : public juce::AccessibilityTextValueInterface
{
public:
    /// Keeps a reference to the component, which owns and outlives its accessibility handler.
    explicit CorrelationAccessibleValue(CorrelationMeter& owner) : meter(owner) {}

    /// Leaves the component lifetime with its owner.
    ~CorrelationAccessibleValue() override = default;

    CorrelationAccessibleValue(const CorrelationAccessibleValue&) = delete;
    CorrelationAccessibleValue(CorrelationAccessibleValue&&) = delete;
    CorrelationAccessibleValue& operator=(const CorrelationAccessibleValue&) = delete;
    CorrelationAccessibleValue& operator=(CorrelationAccessibleValue&&) = delete;

    /// Reads the current measurement or its unavailable status.
    [[nodiscard]] juce::String getCurrentValueAsString() const override
    {
        return meter.valueText();
    }
    /// Exposes measurements as read-only.
    [[nodiscard]] bool isReadOnly() const override
    {
        return true;
    }
    /// Ignores editing because the value comes from the audio processor.
    void setValueAsString(const juce::String& /*value*/) override {}

private:
    /// The component that owns this value interface through its handler.
    CorrelationMeter& meter;
};

/// Half-width of the correlation range's soft spatial edge in signed correlation units.
constexpr float CORRELATION_RANGE_FEATHER {0.06F};
/// Vertical margin around the correlation meter, which spans its full width, in pixels.
constexpr int CORRELATION_VERTICAL_MARGIN {2};
/// Height of the correlation meter caption and readout row, in pixels.
constexpr int CORRELATION_LABEL_HEIGHT {17};
/// Height of the correlation meter track, in pixels.
constexpr float CORRELATION_TRACK_HEIGHT {5.0F};
}  // namespace

/// Names the meter with its band so assistive technology can distinguish the four measurements.
CorrelationMeter::CorrelationMeter(const juce::String& band)
{
    setTitle(band + " correlation");
    setDescription(
        "Stereo correlation: -1 anti-phase, 0 uncorrelated, +1 in-phase. "
        "The number shows the trend by default, the yellow highlight shows the trend, the coloured line is live, "
        "and the fading trail shows the recent range. Silence is unavailable"
    );
    setTooltip(
        "Processed band correlation: -1 is anti-phase, 0 is uncorrelated, +1 is in-phase. "
        "The coloured line is live, the yellow highlight shows the trend, and the soft trail fades with age. "
        "Numbers show the trend by default. Turn off Smooth correlation numbers in Settings for live numbers. "
        "Persistence controls trend smoothing and range duration. Silence is unavailable"
    );
}

/// Returns the selected signed reading, leaving the visual readout blank when unavailable.
juce::String CorrelationMeter::readoutText() const
{
    return trend.has_value() ? valueText() : juce::String {};
}

/// Returns the selected trend or live value for visual and accessible readouts, or an unavailable status.
juce::String CorrelationMeter::valueText() const
{
    const auto reading = smoothedReadout ? trend : correlation;
    if (!reading.has_value()) {
        return "Unavailable";
    }
    return (*reading >= 0.0F ? "+" : "") + juce::String(*reading, 2);
}

/// Changes only the numerical presentation, preserving trend and range history across mode switches.
void CorrelationMeter::setSmoothedReadout(const bool smoothed)
{
    if (smoothedReadout == smoothed) {
        return;
    }
    const auto previousValueText = valueText();
    smoothedReadout = smoothed;
    repaint();
    if (previousValueText != valueText()) {
        if (const auto* handler = getAccessibilityHandler()) {
            handler->notifyAccessibilityEvent(juce::AccessibilityEvent::valueChanged);
        }
    }
}

/// Returns the display-smoothed trend shared by the highlight and numerical readout.
std::optional<float> CorrelationMeter::trendValue() const
{
    return trend;
}

/// Returns the recent display-observed extrema, not guaranteed audio-thread extrema.
std::optional<juce::Range<float>> CorrelationMeter::recentRange() const
{
    return range;
}

/// Clears all presentation history through the same unavailable path as an invalid measurement.
void CorrelationMeter::clearHistory()
{
    setCorrelation(std::numeric_limits<float>::quiet_NaN());
}

/// Advances message-thread history in real seconds, including when the live reading is unchanged.
/// Buckets retain extrema at arbitrary refresh rates, with at most one bucket of late expiry.
void CorrelationMeter::setCorrelation(const float value, const double elapsedSeconds, const double persistenceSeconds)
{
    const auto previousValueText = valueText();
    const auto previousTrend = trend;
    const auto previousRange = range;
    const auto next = std::isfinite(value) ? std::optional<float>(std::clamp(value, -1.0F, 1.0F)) : std::nullopt;
    const bool liveChanged = correlation.has_value() != next.has_value()
        || (next.has_value() && !juce::approximatelyEqual(*correlation, *next));
    const double persistence = std::isfinite(persistenceSeconds)
        ? std::clamp(persistenceSeconds, MIN_PERSISTENCE_SECONDS, MAX_PERSISTENCE_SECONDS)
        : DEFAULT_PERSISTENCE_SECONDS;
    if (!next.has_value() || !std::isfinite(elapsedSeconds) || elapsedSeconds < 0.0
        || elapsedSeconds > MAX_PERSISTENCE_SECONDS)
    {
        historyBegin = 0;
        historyCount = 0;
        historySeconds = 0.0;
        trend.reset();
        range.reset();
    }
    correlation = next;
    if (next.has_value()) {
        const double elapsed
            = std::isfinite(elapsedSeconds) && elapsedSeconds >= 0.0 && elapsedSeconds <= MAX_PERSISTENCE_SECONDS
            ? elapsedSeconds
            : 0.0;
        advanceHistory(*next, elapsed, persistence);
    }
    const bool trendChanged = previousTrend.has_value() != trend.has_value()
        || (previousTrend.has_value() && trend.has_value() && !juce::approximatelyEqual(*previousTrend, *trend));
    const bool rangeChanged = previousRange.has_value() != range.has_value()
        || (previousRange.has_value() && range.has_value()
            && (!juce::approximatelyEqual(previousRange->getStart(), range->getStart())
                || !juce::approximatelyEqual(previousRange->getEnd(), range->getEnd())));
    const bool intensityChanged = updateRangeIntensity(persistence);
    if (liveChanged || trendChanged || rangeChanged || intensityChanged) {
        repaint();
    }
    if (previousValueText != valueText()) {
        if (const auto* handler = getAccessibilityHandler()) {
            handler->notifyAccessibilityEvent(juce::AccessibilityEvent::valueChanged);
        }
    }
}

/// Accumulates a valid observation and selects its trailing window from bounded maximum-duration history.
void CorrelationMeter::advanceHistory(const float value, const double elapsedSeconds, const double persistenceSeconds)
{
    historySeconds += elapsedSeconds;
    if (trend.has_value()) {
        const double weight = -std::expm1(-elapsedSeconds / persistenceSeconds);
        trend = static_cast<float>(static_cast<double>(*trend) + weight * static_cast<double>(value - *trend));
    } else {
        trend = value;
    }
    // Keep maximum-duration history so increasing Persistence can reveal recent observations immediately.
    const double oldestRetained = historySeconds - MAX_PERSISTENCE_SECONDS;
    while (historyCount > 0 && history.at(historyBegin).startSeconds + HISTORY_BUCKET_SECONDS <= oldestRetained) {
        historyBegin = (historyBegin + 1) % HISTORY_CAPACITY;
        --historyCount;
    }
    const double bucketStart = std::floor(historySeconds / HISTORY_BUCKET_SECONDS) * HISTORY_BUCKET_SECONDS;
    const std::size_t last = (historyBegin + historyCount + HISTORY_CAPACITY - 1) % HISTORY_CAPACITY;
    if (historyCount > 0 && bucketStart <= history.at(last).startSeconds) {
        auto& bucket = history.at(last);
        if (value <= bucket.minimum) {
            bucket.minimum = value;
            bucket.minimumSeconds = historySeconds;
        }
        if (value >= bucket.maximum) {
            bucket.maximum = value;
            bucket.maximumSeconds = historySeconds;
        }
    } else {
        if (historyCount == HISTORY_CAPACITY) {
            historyBegin = (historyBegin + 1) % HISTORY_CAPACITY;
            --historyCount;
        }
        history.at((historyBegin + historyCount) % HISTORY_CAPACITY) = {
            .startSeconds = bucketStart,
            .minimum = value,
            .maximum = value,
            .minimumSeconds = historySeconds,
            .maximumSeconds = historySeconds,
        };
        ++historyCount;
    }
    float minimum = value;
    float maximum = value;
    const double oldestShown = historySeconds - persistenceSeconds;
    for (std::size_t index = 0; index < historyCount; ++index) {
        const auto& bucket = history.at((historyBegin + index) % HISTORY_CAPACITY);
        if (bucket.startSeconds + HISTORY_BUCKET_SECONDS > oldestShown) {
            minimum = std::min(minimum, bucket.minimum);
            maximum = std::max(maximum, bucket.maximum);
        }
    }
    range = juce::Range<float>(minimum, maximum);
}

/// Rebuilds a soft coverage field from the same retained observations as the exact range.
/// Each old extreme fades with a smoothstep envelope that reaches zero at Persistence, with no extra release tail.
/// Connecting each extreme to the live reading keeps the range filled while its oldest portions fade independently.
bool CorrelationMeter::updateRangeIntensity(const double persistenceSeconds)
{
    const auto previous = rangeIntensity;
    rangeIntensity.fill(0.0F);
    if (!correlation.has_value()) {
        return std::ranges::any_of(previous, [](const float intensity) { return intensity > 0.0F; });
    }
    float minimumCovered = *correlation;
    float maximumCovered = *correlation;
    double minimumCoveredSeconds = historySeconds;
    double maximumCoveredSeconds = historySeconds;
    const auto addObservation = [&](const float value, const double observedSeconds) {
        // Newer outer observations already cover an older inner interval, including its identical soft edge.
        if (value >= minimumCovered && value <= maximumCovered
            && observedSeconds < std::min(minimumCoveredSeconds, maximumCoveredSeconds))
        {
            return;
        }
        const double remaining = std::clamp(1.0 - (historySeconds - observedSeconds) / persistenceSeconds, 0.0, 1.0);
        const auto opacity = static_cast<float>(remaining * remaining * (3.0 - 2.0 * remaining));
        if (opacity <= 0.0F) {
            return;
        }
        const float minimum = std::min(value, *correlation);
        const float maximum = std::max(value, *correlation);
        constexpr float spatialStep {2.0F / static_cast<float>(RANGE_INTENSITY_SAMPLES - 1)};
        for (std::size_t sample = 0; sample < rangeIntensity.size(); ++sample) {
            const float position = -1.0F + static_cast<float>(sample) * spatialStep;
            const float distance = std::max({minimum - position, position - maximum, 0.0F});
            const float coverage = std::clamp(1.0F - distance / CORRELATION_RANGE_FEATHER, 0.0F, 1.0F);
            const float feather = coverage * coverage * (3.0F - 2.0F * coverage);
            rangeIntensity.at(sample) = std::max(rangeIntensity.at(sample), opacity * feather);
        }
        if (value < minimumCovered) {
            minimumCovered = value;
            minimumCoveredSeconds = observedSeconds;
        }
        if (value > maximumCovered) {
            maximumCovered = value;
            maximumCoveredSeconds = observedSeconds;
        }
    };
    addObservation(*correlation, historySeconds);
    for (std::size_t index = historyCount; index > 0; --index) {
        const auto& bucket = history.at((historyBegin + index - 1) % HISTORY_CAPACITY);
        addObservation(bucket.minimum, bucket.minimumSeconds);
        addObservation(bucket.maximum, bucket.maximumSeconds);
    }
    return !std::ranges::equal(previous, rangeIntensity, [](const float first, const float second) {
        return juce::approximatelyEqual(first, second);
    });
}

/// Returns the track in local coordinates, below the caption across the full width,
/// so it lines up with the band strip or panel content below the meter.
juce::Rectangle<float> CorrelationMeter::trackBounds() const
{
    auto area = getLocalBounds().reduced(0, CORRELATION_VERTICAL_MARGIN);
    area.removeFromTop(CORRELATION_LABEL_HEIGHT);
    return area.toFloat().withHeight(CORRELATION_TRACK_HEIGHT);
}

/// Layers a soft fading range, an integrated yellow trend glow, and an immediate live marker above the scale.
void CorrelationMeter::paint(juce::Graphics& graphics)
{
    constexpr float trackHeight {CORRELATION_TRACK_HEIGHT};
    constexpr float markerWidth {3.0F};
    constexpr float meterFontHeight {11.0F};
    constexpr float markerExtension {2.0F};
    auto area = getLocalBounds().reduced(0, CORRELATION_VERTICAL_MARGIN);
    graphics.setFont(textFont(meterFontHeight));
    graphics.setColour(juce::Colour(activePalette().textSecondary));
    graphics.drawText("Correlation", area.removeFromTop(CORRELATION_LABEL_HEIGHT), juce::Justification::centredLeft);
    const auto track = trackBounds();
    graphics.setColour(juce::Colour(activePalette().control));
    graphics.fillRoundedRectangle(track, trackHeight * 0.5F);
    const auto positionFor
        = [&track](const float value) { return track.getX() + (value + 1.0F) * 0.5F * track.getWidth(); };
    if (correlation.has_value() && track.getWidth() > 0.0F) {
        constexpr float rangeLightShare {0.35F};
        const auto rangeColour = juce::Colour(activePalette().accent)
                                     .interpolatedWith(juce::Colour(activePalette().text), rangeLightShare);
        // Lift faint, older coverage without changing its duration or introducing a hard opacity floor.
        const auto visibleAlpha = [](const float intensity) { return intensity * 2.0F / (1.0F + intensity); };
        juce::ColourGradient gradient(
            rangeColour.withAlpha(visibleAlpha(rangeIntensity.front())),
            track.getX(),
            track.getCentreY(),
            rangeColour.withAlpha(visibleAlpha(rangeIntensity.back())),
            track.getRight(),
            track.getCentreY(),
            false
        );
        constexpr double colourStep {1.0 / static_cast<double>(RANGE_INTENSITY_SAMPLES - 1)};
        for (std::size_t sample = 1; sample + 1 < rangeIntensity.size(); ++sample) {
            gradient.addColour(
                static_cast<double>(sample) * colourStep, rangeColour.withAlpha(visibleAlpha(rangeIntensity.at(sample)))
            );
        }
        graphics.setGradientFill(gradient);
        constexpr std::array layerExtensions {4.0F, 2.0F, 0.0F};
        constexpr std::array layerAlphas {0.14F, 0.34F, 0.6F};
        for (std::size_t layer = 0; layer < layerExtensions.size(); ++layer) {
            graphics.setOpacity(layerAlphas.at(layer));
            graphics.fillRoundedRectangle(track.expanded(0.0F, layerExtensions.at(layer)), trackHeight * 0.5F);
        }
    }
    graphics.setColour(juce::Colour(activePalette().text));
    graphics.fillRect(track.getCentreX(), track.getY() - markerExtension, 1.0F, trackHeight + markerExtension * 2.0F);
    if (trend.has_value()) {
        constexpr float trendGlowHalfWidth {12.0F};
        constexpr float trendCoreWidth {2.0F};
        constexpr float trendGlowAlpha {0.7F};
        constexpr float trendHaloAlpha {0.22F};
        constexpr float trendShoulderAlpha {0.2F};
        constexpr double trendLeftShoulder {0.25};
        constexpr double trendRightShoulder {1.0 - trendLeftShoulder};
        const float position = positionFor(*trend);
        const auto yellow = juce::Colour(activePalette().caution);
        juce::ColourGradient glow(
            yellow.withAlpha(0.0F),
            position - trendGlowHalfWidth,
            track.getCentreY(),
            yellow.withAlpha(0.0F),
            position + trendGlowHalfWidth,
            track.getCentreY(),
            false
        );
        glow.addColour(trendLeftShoulder, yellow.withAlpha(trendShoulderAlpha));
        glow.addColour(0.5, yellow.withAlpha(trendGlowAlpha));
        glow.addColour(trendRightShoulder, yellow.withAlpha(trendShoulderAlpha));
        const juce::Graphics::ScopedSaveState saved(graphics);
        graphics.reduceClipRegion(track.expanded(0.0F, markerExtension * 2.0F).getSmallestIntegerContainer());
        graphics.setGradientFill(glow);
        const auto highlight = track.withLeft(position - trendGlowHalfWidth).withWidth(trendGlowHalfWidth * 2.0F);
        graphics.setOpacity(trendHaloAlpha);
        graphics.fillRoundedRectangle(highlight.expanded(0.0F, markerExtension * 2.0F), trackHeight * 0.5F);
        graphics.setOpacity(1.0F);
        graphics.fillRoundedRectangle(highlight, trackHeight * 0.5F);
        graphics.setColour(yellow);
        graphics.fillRoundedRectangle(
            std::clamp(position - trendCoreWidth * 0.5F, track.getX(), track.getRight() - trendCoreWidth),
            track.getY() - markerExtension,
            trendCoreWidth,
            trackHeight + markerExtension * 2.0F,
            trendCoreWidth * 0.5F
        );
    }
    if (correlation.has_value()) {
        const float position = positionFor(*correlation);
        graphics.setColour(juce::Colour(*correlation < 0.0F ? activePalette().alert : activePalette().accent));
        graphics.fillRect(
            std::clamp(position - markerWidth * 0.5F, track.getX(), track.getRight() - markerWidth),
            track.getY() - markerExtension,
            markerWidth,
            trackHeight + markerExtension * 2.0F
        );
    }
    area.removeFromTop(static_cast<int>(trackHeight) + 2);
    graphics.setColour(juce::Colour(activePalette().textSecondary));
    graphics.drawText("-1", area, juce::Justification::centredLeft);
    graphics.drawText("0", area, juce::Justification::centred);
    graphics.drawText("+1", area, juce::Justification::centredRight);
    const auto readout
        = getLocalBounds().reduced(0, CORRELATION_VERTICAL_MARGIN).removeFromTop(CORRELATION_LABEL_HEIGHT);
    graphics.setFont(monoFont(meterFontHeight));
    graphics.drawText(readoutText(), readout, juce::Justification::centredRight);
}

/// Exposes a named, read-only text value without slider actions.
std::unique_ptr<juce::AccessibilityHandler> CorrelationMeter::createAccessibilityHandler()
{
    return std::make_unique<juce::AccessibilityHandler>(
        *this,
        juce::AccessibilityRole::progressBar,
        juce::AccessibilityActions {},
        juce::AccessibilityHandler::Interfaces {std::make_unique<CorrelationAccessibleValue>(*this)}
    );
}
}  // namespace esgrove::plugin_shared
