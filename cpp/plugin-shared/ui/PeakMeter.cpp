/// Implements the peak meter ballistics, its accessible value, and the peak meter scale.

#include "plugin-shared/ui/PeakMeter.h"

#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/Theme.h"

#include <juce_audio_basics/juce_audio_basics.h>

#include <algorithm>
#include <cmath>
#include <limits>
#include <memory>
#include <optional>
#include <vector>

namespace esgrove::plugin_shared
{
namespace
{
/// Accessibility value of a peak meter, with no editing action.
class PeakAccessibleValue final : public juce::AccessibilityTextValueInterface
{
public:
    /// Keeps a reference to the meter, which owns and outlives its accessibility handler.
    explicit PeakAccessibleValue(const PeakMeter& owner) : meter(owner) {}

    /// Leaves the component lifetime with its owner.
    ~PeakAccessibleValue() override = default;

    PeakAccessibleValue(const PeakAccessibleValue&) = delete;
    PeakAccessibleValue(PeakAccessibleValue&&) = delete;
    PeakAccessibleValue& operator=(const PeakAccessibleValue&) = delete;
    PeakAccessibleValue& operator=(PeakAccessibleValue&&) = delete;

    /// Reads the current peak and its hold.
    [[nodiscard]] juce::String getCurrentValueAsString() const override
    {
        return meter.valueText();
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
    const PeakMeter& meter;
};

/// Where a peak meter draws, in its own coordinates.
struct MeterGeometry {
    /// The whole track of the bar, with its rounded ends.
    juce::Rectangle<float> track;
    /// The straight part of the track, which spans the meter range.
    juce::Rectangle<float> levels;
    /// Whether the bar runs upward instead of to the right.
    bool vertical {false};
};

/// Thickness of a peak meter bar, in pixels.
constexpr float TRACK_THICKNESS {6.0F};
/// Thickness of the bar track of a vertical meter with a readout, the large meter of an open panel, in pixels.
constexpr float READOUT_TRACK_THICKNESS {12.0F};
/// Thickness of the peak-hold marker, in pixels.
constexpr float HOLD_MARKER_THICKNESS {2.0F};
/// How far the peak-hold marker moves from the bar colour towards the strong text colour,
/// so it stands out from the bar.
constexpr float HOLD_MARKER_EMPHASIS {0.33F};
/// Width of the caption before a horizontal meter's bar, in pixels.
constexpr float CAPTION_WIDTH {12.0F};
/// Height of the caption above a vertical meter's bar, in pixels.
constexpr float CAPTION_HEIGHT {13.0F};
/// Gap between a caption and its bar, in pixels.
constexpr float CAPTION_GAP {4.0F};
/// Height of the readout below a vertical peak meter, in pixels.
constexpr float READOUT_HEIGHT {13.0F};
/// Width of the readout beside a horizontal peak meter, in pixels.
constexpr float READOUT_WIDTH {58.0F};
/// Gap between a meter and its readout, in pixels.
constexpr float READOUT_GAP {4.0F};
/// Length of a scale tick, in pixels.
constexpr float SCALE_TICK_LENGTH {3.0F};
/// Thickness of a scale tick, in pixels.
constexpr float SCALE_TICK_THICKNESS {1.0F};
/// Room a vertical scale keeps past each end of its level bounds, in pixels: half the height of a number.
constexpr int VERTICAL_SCALE_END_ROOM {5};
/// Room a horizontal scale keeps past each end of its level bounds, in pixels:
/// half the width of the widest number, such as -60.
constexpr int HORIZONTAL_SCALE_END_ROOM {9};
/// Space kept between a scale number and a tick, in pixels.
constexpr float SCALE_NUMBER_CLEARANCE {1.0F};
/// Space kept between two scale numbers, in pixels.
constexpr float SCALE_LABEL_SPACING {3.0F};
/// Font height of the meter captions, in pixels.
constexpr float CAPTION_FONT_HEIGHT {11.0F};
/// Font height of the peak readouts, in pixels.
constexpr float READOUT_FONT_HEIGHT {11.0F};
/// Font height of the scale numbers, in pixels.
constexpr float SCALE_FONT_HEIGHT {9.0F};

/// Converts a linear peak to dBFS, negative infinity for silence or invalid input.
float peakDecibels(const float peak)
{
    constexpr float silent = -std::numeric_limits<float>::infinity();
    return std::isfinite(peak) ? juce::Decibels::gainToDecibels(peak, silent) : silent;
}

/// Lowers a level by a release over a time, never below a floor,
/// and drops it to silence once it falls below the bottom of the meter while the floor is silent.
float release(const float level, const double ratePerSecond, const double seconds, const float floor, const int minDb)
{
    const auto released = static_cast<float>(static_cast<double>(level) - ratePerSecond * seconds);
    const float result = std::max(released, floor);
    return result < static_cast<float>(minDb) && !std::isfinite(floor) ? -std::numeric_limits<float>::infinity()
                                                                       : result;
}

/// Returns where a proportion of the meter range lies along the long axis, in the coordinates of the meter.
/// Positions come from the level bounds, the straight part of the track.
float levelPosition(const MeterGeometry& geometry, const float proportion)
{
    const auto& levels = geometry.levels;
    return geometry.vertical ? levels.getBottom() - levels.getHeight() * proportion
                             : levels.getX() + levels.getWidth() * proportion;
}

/// Returns the part of the track between two positions along the long axis, across its whole thickness.
/// The first position is the one nearer the start of the track, its bottom or its left end.
juce::Rectangle<float> trackSpan(const MeterGeometry& geometry, const float nearStart, const float nearEnd)
{
    return geometry.vertical ? geometry.track.withTop(nearEnd).withBottom(nearStart)
                             : geometry.track.withLeft(nearStart).withRight(nearEnd);
}

/// Paints the bar of a level from the start of the track, in the bar colour up to 0 dBFS and the alert colour above.
/// A level below the range paints nothing.
/// The bar starts inside the rounded end of the track and fills the other rounded end only above the top of the range,
/// so the track's shape clips it.
void paintBar(
    juce::Graphics& graphics,
    const MeterGeometry& geometry,
    const MeterRange range,
    const float level,
    const juce::Colour barColour
)
{
    if (!std::isfinite(level) || level < static_cast<float>(range.minDb)) {
        return;
    }
    const juce::Graphics::ScopedSaveState clipped(graphics);
    juce::Path shape;
    shape.addRoundedRectangle(geometry.track, PEAK_TRACK_RADIUS);
    graphics.reduceClipRegion(shape);
    const auto& track = geometry.track;
    const float start = geometry.vertical ? track.getBottom() : track.getX();
    const float trackEnd = geometry.vertical ? track.getY() : track.getRight();
    const float end = level > static_cast<float>(range.maxDb)
        ? trackEnd
        : levelPosition(geometry, peakMeterProportion(level, range));
    const float zero = levelPosition(geometry, peakMeterProportion(0.0F, range));
    graphics.setColour(barColour);
    graphics.fillRect(trackSpan(geometry, start, level > 0.0F ? zero : end));
    if (level > 0.0F) {
        graphics.setColour(juce::Colour(activePalette().alert));
        graphics.fillRect(trackSpan(geometry, zero, end));
    }
}

/// Paints the peak-hold marker of a held level across the track, inside the level bounds,
/// in a brighter shade of the bar colour, or in the alert colour above 0 dBFS.
/// A level below the range paints nothing.
void paintHoldMarker(
    juce::Graphics& graphics,
    const MeterGeometry& geometry,
    const MeterRange range,
    const float holdLevel,
    const juce::Colour barColour
)
{
    if (!std::isfinite(holdLevel) || holdLevel < static_cast<float>(range.minDb)) {
        return;
    }
    const float held = levelPosition(geometry, peakMeterProportion(holdLevel, range));
    const auto& track = geometry.track;
    graphics.setColour(
        holdLevel > 0.0F ? juce::Colour(activePalette().alert)
                         : barColour.interpolatedWith(juce::Colour(activePalette().textStrong), HOLD_MARKER_EMPHASIS)
    );
    if (geometry.vertical) {
        const float top = std::min(held, geometry.levels.getBottom() - HOLD_MARKER_THICKNESS);
        graphics.fillRect(track.getX(), top, track.getWidth(), HOLD_MARKER_THICKNESS);
    } else {
        const float left = std::min(held, geometry.levels.getRight() - HOLD_MARKER_THICKNESS);
        graphics.fillRect(left, track.getY(), HOLD_MARKER_THICKNESS, track.getHeight());
    }
}

/// Paints the 0 dBFS line across the track while the range holds it,
/// inside the level bounds at the top of the range. The scale continues it with a tick of the same colour.
void paintZeroLine(juce::Graphics& graphics, const MeterGeometry& geometry, const MeterRange range)
{
    if (range.maxDb < 0) {
        return;
    }
    const float zero = levelPosition(geometry, peakMeterProportion(0.0F, range));
    const auto& track = geometry.track;
    graphics.setColour(juce::Colour(paletteColour(activePalette(), PEAK_ZERO_LINE_ROLE)));
    if (geometry.vertical) {
        graphics.fillRect(track.getX(), std::max(geometry.levels.getY(), zero), track.getWidth(), SCALE_TICK_THICKNESS);
    } else {
        graphics.fillRect(
            std::min(geometry.levels.getRight() - SCALE_TICK_THICKNESS, zero),
            track.getY(),
            SCALE_TICK_THICKNESS,
            track.getHeight()
        );
    }
}

/// Returns where the tick of a proportion of the range starts along the long axis of level bounds,
/// with the whole tick inside them at the top of the range.
float tickStart(const juce::Rectangle<float>& levels, const bool vertical, const float proportion)
{
    return vertical
        ? std::min(levels.getBottom() - SCALE_TICK_THICKNESS, levels.getBottom() - levels.getHeight() * proportion)
        : std::min(levels.getRight() - SCALE_TICK_THICKNESS, levels.getX() + levels.getWidth() * proportion);
}
}  // namespace

/// Returns the colour role of a scale tick: the role of the meters' 0 dBFS lines at 0 dBFS,
/// so the tick continues the line across the scale, and the muted role elsewhere.
ColourRole peakScaleTickRole(const float decibels) noexcept
{
    return juce::approximatelyEqual(decibels, 0.0F) ? PEAK_ZERO_LINE_ROLE : ColourRole::muted;
}

/// Returns the font of the scale numbers.
juce::Font peakScaleFont()
{
    return monoFont(SCALE_FONT_HEIGHT);
}

/// Returns the number of a scale tick, signed above 0 dBFS, such as "+6", "0", or "-24".
juce::String peakScaleText(const float decibels)
{
    const int rounded = juce::roundToInt(decibels);
    return (rounded > 0 ? "+" : "") + juce::String(rounded);
}

/// Returns the scale values of a range that get a number, in the order they claim space:
/// 0 dBFS when the range holds it, both ends, then every 24, 12, and 6 dB from the top,
/// so the numbers that survive on a short scale are the ones a reader looks for first.
std::vector<int> peakScaleLabelPriority(const MeterRange range)
{
    std::vector<int> labels;
    const auto add = [&labels, range](const int decibels) {
        if (decibels >= range.minDb && decibels <= range.maxDb && !std::ranges::contains(labels, decibels)) {
            labels.push_back(decibels);
        }
    };
    add(0);
    add(range.minDb);
    add(range.maxDb);
    for (const int step : {PEAK_SCALE_TICK_DB * 4, PEAK_SCALE_TICK_DB * 2, PEAK_SCALE_TICK_DB}) {
        const int aboveMultiple = ((range.maxDb % step) + step) % step;
        for (int decibels = range.maxDb - aboveMultiple; decibels >= range.minDb; decibels -= step) {
            add(decibels);
        }
    }
    return labels;
}

/// Names the meter after its signal and explains its ballistics.
PeakMeter::PeakMeter(const juce::String& signal, const ColourRole role, const bool showReadout) :
    barRole(role),
    shortCaption(signal.substring(0, 1).toUpperCase()),
    readout(showReadout)
{
    setTitle("Full band " + signal + " peak");
    setDescription(signal + " peak of the final output in dBFS. Click to reset the held peak");
    setTooltip(
        signal
        + " peak of the final output, after Mono. The bar follows the peaks and falls at 24 dB per second. "
          "The marker holds the recent peak for 1 second, then falls at 12 dB per second. "
          "The number is the highest peak since it was last clicked, highlighted above 0 dBFS"
    );
}

/// Returns the colour of the bar and its caption in the active theme.
juce::Colour PeakMeter::colour() const
{
    return juce::Colour(paletteColour(activePalette(), barRole));
}

/// Returns the part of the track that spans the meter range, in local coordinates:
/// the track without the rounded end it continues with past each end of the range.
/// The panel lines the scale up with it, so the first and the last tick meet a straight edge of the bar.
juce::Rectangle<float> PeakMeter::levelBounds() const
{
    const auto track = trackBounds();
    return track.getHeight() > track.getWidth() ? track.reduced(0.0F, PEAK_TRACK_RADIUS)
                                                : track.reduced(PEAK_TRACK_RADIUS, 0.0F);
}

/// Returns where the held-peak readout is drawn, in local coordinates: at the right end of a horizontal meter,
/// where its text starts right after the bar, and below the track of a vertical one,
/// or nowhere for a meter without a readout.
juce::Rectangle<float> PeakMeter::readoutBounds() const
{
    if (!readout) {
        return {};
    }
    const auto bounds = getLocalBounds().toFloat();
    return bounds.getHeight() > bounds.getWidth() ? bounds.withTop(bounds.getBottom() - READOUT_HEIGHT)
                                                  : bounds.withTrimmedLeft(bounds.getWidth() - READOUT_WIDTH);
}

/// Returns the bar's whole track in local coordinates, with its rounded ends:
/// after the caption, and before the readout, which a horizontal meter has at its right and a vertical one below.
juce::Rectangle<float> PeakMeter::trackBounds() const
{
    auto area = getLocalBounds().toFloat();
    if (area.getHeight() > area.getWidth()) {
        area.removeFromTop(CAPTION_HEIGHT + CAPTION_GAP);
        if (readout) {
            area.removeFromBottom(READOUT_HEIGHT + READOUT_GAP);
        }
        const float thickness = readout ? READOUT_TRACK_THICKNESS : TRACK_THICKNESS;
        return area.withSizeKeepingCentre(std::min(area.getWidth(), thickness), area.getHeight());
    }
    area.removeFromLeft(CAPTION_WIDTH + CAPTION_GAP);
    if (readout) {
        area.removeFromRight(READOUT_WIDTH + READOUT_GAP);
    }
    return area.withSizeKeepingCentre(area.getWidth(), std::min(area.getHeight(), TRACK_THICKNESS));
}

/// Returns the levels at the two ends of the bar.
MeterRange PeakMeter::meterRange() const noexcept
{
    return range;
}

/// Returns the short caption before the bar, such as "M" or "S".
juce::String PeakMeter::caption() const
{
    return shortCaption;
}

/// Returns the held peak with one decimal, or "-inf" before any signal.
juce::String PeakMeter::readoutText() const
{
    if (!heldPeak.has_value()) {
        return "-inf";
    }
    return (*heldPeak > 0.0F ? "+" : "") + juce::String(*heldPeak, 1);
}

/// Returns the accessible summary of the current level and the held peak.
juce::String PeakMeter::valueText() const
{
    if (!heldPeak.has_value()) {
        return "No signal";
    }
    const auto current = std::isfinite(level) ? juce::String(level, 1) + " dBFS" : juce::String("silent");
    return "Peak " + current + ", held " + readoutText() + " dBFS";
}

/// Returns the highest peak since the last reset, in dBFS.
std::optional<float> PeakMeter::heldPeakDecibels() const
{
    return heldPeak;
}

/// Returns the peak-hold marker level, in dBFS, negative infinity when silent.
float PeakMeter::holdDecibels() const noexcept
{
    return holdLevel;
}

/// Returns the displayed bar level, in dBFS, negative infinity when silent.
float PeakMeter::levelDecibels() const noexcept
{
    return level;
}

/// Forgets the level, the hold, and the held peak, as when metering stops.
void PeakMeter::clear()
{
    const auto previousReadout = readoutText();
    const float previousLevel = level;
    const float previousHold = holdLevel;
    heldPeak.reset();
    holdRemaining = 0.0;
    level = -std::numeric_limits<float>::infinity();
    holdLevel = -std::numeric_limits<float>::infinity();
    notifyChanges(previousReadout, previousLevel, previousHold);
}

/// Advances the ballistics by real elapsed seconds and folds in the peak measured since the previous refresh.
/// The bar rises instantly to a higher peak, and otherwise falls at its release, never below the new peak,
/// so it moves every refresh while the music moves.
/// The marker rises with the bar and restarts its hold, and otherwise falls only after the hold runs out.
void PeakMeter::push(const float peak, const double elapsedSeconds)
{
    const auto previousReadout = readoutText();
    const float previousLevel = level;
    const float previousHold = holdLevel;
    const float decibels = peakDecibels(peak);
    const double seconds = std::isfinite(elapsedSeconds) ? std::max(0.0, elapsedSeconds) : 0.0;
    level
        = decibels >= level ? decibels : release(level, PEAK_BAR_RELEASE_DB_PER_SECOND, seconds, decibels, range.minDb);
    if (decibels >= holdLevel) {
        holdLevel = decibels;
        holdRemaining = PEAK_HOLD_SECONDS;
    } else {
        const double holding = std::min(holdRemaining, seconds);
        holdRemaining -= holding;
        holdLevel = release(holdLevel, PEAK_HOLD_RELEASE_DB_PER_SECOND, seconds - holding, decibels, range.minDb);
    }
    holdLevel = std::isfinite(level) ? std::max(holdLevel, level) : holdLevel;
    if (std::isfinite(decibels)) {
        heldPeak = heldPeak.has_value() ? std::max(*heldPeak, decibels) : decibels;
    }
    notifyChanges(previousReadout, previousLevel, previousHold);
}

/// Restarts the held-peak readout from the next measured peak.
void PeakMeter::resetHold()
{
    const auto previousReadout = readoutText();
    heldPeak.reset();
    notifyChanges(previousReadout, level, holdLevel);
}

/// Shows the levels between the ends of a range. The measured level, hold, and held peak stay as they are.
void PeakMeter::setMeterRange(const MeterRange newRange)
{
    if (range != newRange) {
        range = newRange;
        repaint();
    }
}

/// Exposes a named, read-only text value without actions.
std::unique_ptr<juce::AccessibilityHandler> PeakMeter::createAccessibilityHandler()
{
    return std::make_unique<juce::AccessibilityHandler>(
        *this,
        juce::AccessibilityRole::progressBar,
        juce::AccessibilityActions {},
        juce::AccessibilityHandler::Interfaces {std::make_unique<PeakAccessibleValue>(*this)}
    );
}

/// Resets the held peak on a left click.
/// A Control click on macOS also holds the left button, but opens the context menu, so it keeps the hold.
void PeakMeter::mouseDown(const juce::MouseEvent& event)
{
    if (event.mods.isLeftButtonDown() && !event.mods.isPopupMenu()) {
        resetHold();
    }
}

/// Paints the caption, the track, the bar in the meter's colour with its part above 0 dBFS in the alert colour,
/// the peak-hold marker, the 0 dBFS line, and the readout.
void PeakMeter::paint(juce::Graphics& graphics)
{
    const auto bounds = getLocalBounds().toFloat();
    const MeterGeometry geometry {
        .track = trackBounds(),
        .levels = levelBounds(),
        .vertical = bounds.getHeight() > bounds.getWidth(),
    };
    graphics.setFont(semiboldTextFont(CAPTION_FONT_HEIGHT));
    graphics.setColour(colour());
    if (geometry.vertical) {
        graphics.drawText(shortCaption, bounds.withHeight(CAPTION_HEIGHT), juce::Justification::centred, false);
    } else {
        graphics.drawText(shortCaption, bounds.withWidth(CAPTION_WIDTH), juce::Justification::centredLeft, false);
    }
    if (readout) {
        const bool over = heldPeak.has_value() && *heldPeak > 0.0F;
        graphics.setFont(monoFont(READOUT_FONT_HEIGHT));
        graphics.setColour(juce::Colour(over ? activePalette().alert : activePalette().textSecondary));
        // A vertical meter narrower than the readout of a horizontal one leaves the unit to its scale.
        graphics.drawText(
            geometry.vertical && bounds.getWidth() < READOUT_WIDTH ? readoutText() : readoutText() + " dB",
            readoutBounds(),
            geometry.vertical ? juce::Justification::centred : juce::Justification::centredLeft
        );
    }
    graphics.setColour(juce::Colour(activePalette().control));
    graphics.fillRoundedRectangle(geometry.track, PEAK_TRACK_RADIUS);
    paintBar(graphics, geometry, range, level, colour());
    paintHoldMarker(graphics, geometry, range, holdLevel, colour());
    paintZeroLine(graphics, geometry, range);
}

/// Repaints when the drawn bar, the marker, or the readout changed,
/// and notifies assistive technology only when the held readout or the silence of the bar changed,
/// so a falling bar does not raise an accessibility event on every display refresh.
void PeakMeter::notifyChanges(const juce::String& previousReadout, const float previousLevel, const float previousHold)
{
    const auto moved = [](const float before, const float after) {
        return std::isfinite(before) != std::isfinite(after)
            || (std::isfinite(after) && !juce::approximatelyEqual(before, after));
    };
    const bool readoutChanged = previousReadout != readoutText();
    if (moved(previousLevel, level) || moved(previousHold, holdLevel) || readoutChanged) {
        repaint();
    }
    if (readoutChanged || std::isfinite(previousLevel) != std::isfinite(level)) {
        if (const auto* handler = getAccessibilityHandler()) {
            handler->notifyAccessibilityEvent(juce::AccessibilityEvent::valueChanged);
        }
    }
}

/// Keeps the scale out of pointer handling and assistive technology, since the meters carry the values.
PeakMeterScale::PeakMeterScale()
{
    setInterceptsMouseClicks(false, false);
    setAccessible(false);
}

/// Returns the levels at the two ends of the scale.
MeterRange PeakMeterScale::meterRange() const noexcept
{
    return range;
}

/// Returns the scale values that get a number at the current size, in peakScaleLabelPriority order.
std::vector<float> PeakMeterScale::labelledDecibels() const
{
    std::vector<float> labels;
    for (const auto& number : numbers()) {
        labels.push_back(number.decibels);
    }
    return labels;
}

/// Returns the part of the scale that spans the meter range, in local coordinates:
/// the scale without the room it keeps past each end along its long axis.
juce::Rectangle<float> PeakMeterScale::levelBounds() const
{
    const auto bounds = getLocalBounds().toFloat();
    return bounds.getHeight() > bounds.getWidth() ? bounds.reduced(0.0F, static_cast<float>(VERTICAL_SCALE_END_ROOM))
                                                  : bounds.reduced(static_cast<float>(HORIZONTAL_SCALE_END_ROOM), 0.0F);
}

/// Returns the numbers the scale draws at the current size and where, in peakScaleLabelPriority order.
/// A number is left out when it would overlap one already placed or run past the scale's ends.
/// A horizontal scale puts each number below its tick, as wide as its text.
/// A vertical scale centres each number between the meters.
/// Both centre a number on its tick, which the room past the ends of the level bounds allows at the ends too.
std::vector<ScaleNumber> PeakMeterScale::numbers() const
{
    const auto bounds = getLocalBounds().toFloat();
    const auto levels = levelBounds();
    const bool vertical = bounds.getHeight() > bounds.getWidth();
    const float length = vertical ? bounds.getHeight() : bounds.getWidth();
    const auto font = peakScaleFont();
    std::vector<ScaleNumber> placed;
    for (const int level : peakScaleLabelPriority(range)) {
        const auto decibels = static_cast<float>(level);
        const float textWidth = juce::GlyphArrangement::getStringWidth(font, peakScaleText(decibels));
        const float size = vertical ? font.getHeight() : textWidth;
        if (size > length) {
            continue;
        }
        const float tick = tickStart(levels, vertical, peakMeterProportion(decibels, range));
        const float centre = tick + SCALE_TICK_THICKNESS * 0.5F - (vertical ? bounds.getY() : bounds.getX());
        const float start = std::clamp(centre - size * 0.5F, 0.0F, length - size);
        const auto area = vertical
            ? juce::Rectangle<float>(bounds.getCentreX() - textWidth * 0.5F, bounds.getY() + start, textWidth, size)
            : juce::Rectangle<float>(
                  bounds.getX() + start,
                  bounds.getY() + SCALE_TICK_LENGTH + SCALE_NUMBER_CLEARANCE,
                  size,
                  std::max(0.0F, bounds.getHeight() - SCALE_TICK_LENGTH - SCALE_NUMBER_CLEARANCE)
              );
        const auto spaced
            = vertical ? area.expanded(0.0F, SCALE_LABEL_SPACING) : area.expanded(SCALE_LABEL_SPACING, 0.0F);
        const bool overlaps = std::ranges::any_of(placed, [&spaced](const ScaleNumber& other) {
            return spaced.intersects(other.bounds);
        });
        if (!overlaps) {
            placed.push_back({.bounds = area, .decibels = decibels});
        }
    }
    return placed;
}

/// Returns the ticks the scale draws at the current size, one or two for every PEAK_SCALE_TICK_DB of the range,
/// except those that would touch a number.
/// Horizontal ticks hang from the top edge, above the numbers.
/// Vertical ticks start at both edges, where the meter tracks stand, and point in toward the numbers.
std::vector<ScaleTick> PeakMeterScale::ticks() const
{
    const auto bounds = getLocalBounds().toFloat();
    const auto levels = levelBounds();
    const bool vertical = bounds.getHeight() > bounds.getWidth();
    std::vector<ScaleTick> marks;
    for (int level = range.minDb; level <= range.maxDb; level += PEAK_SCALE_TICK_DB) {
        const auto decibels = static_cast<float>(level);
        const float start = tickStart(levels, vertical, peakMeterProportion(decibels, range));
        if (vertical) {
            marks.push_back(
                {.bounds = {bounds.getX(), start, SCALE_TICK_LENGTH, SCALE_TICK_THICKNESS}, .decibels = decibels}
            );
            marks.push_back({
                .bounds = {bounds.getRight() - SCALE_TICK_LENGTH, start, SCALE_TICK_LENGTH, SCALE_TICK_THICKNESS},
                .decibels = decibels,
            });
        } else {
            marks.push_back(
                {.bounds = {start, bounds.getY(), SCALE_TICK_THICKNESS, SCALE_TICK_LENGTH}, .decibels = decibels}
            );
        }
    }
    // A tick that would touch a number gives way to it, so a narrow scale stays readable.
    const auto placed = numbers();
    std::erase_if(marks, [&placed](const ScaleTick& mark) {
        return std::ranges::any_of(placed, [&mark](const ScaleNumber& number) {
            return mark.bounds.intersects(number.bounds.expanded(SCALE_NUMBER_CLEARANCE));
        });
    });
    return marks;
}

/// Places the scale so that its level bounds are the given bounds in its parent,
/// the level bounds of the meters it stands beside, with its room past both ends along the long axis.
void PeakMeterScale::setBoundsAroundLevels(const juce::Rectangle<int> levels)
{
    setBounds(
        levels.getHeight() > levels.getWidth() ? levels.expanded(0, VERTICAL_SCALE_END_ROOM)
                                               : levels.expanded(HORIZONTAL_SCALE_END_ROOM, 0)
    );
}

/// Shows the levels between the ends of a range.
void PeakMeterScale::setMeterRange(const MeterRange newRange)
{
    if (range != newRange) {
        range = newRange;
        repaint();
    }
}

/// Paints the ticks along the long axis, the 0 dBFS ticks in the colour of the meters' 0 dBFS lines,
/// and the numbers that fit.
void PeakMeterScale::paint(juce::Graphics& graphics)
{
    for (const auto& tick : ticks()) {
        graphics.setColour(juce::Colour(paletteColour(activePalette(), peakScaleTickRole(tick.decibels))));
        graphics.fillRect(tick.bounds);
    }
    graphics.setFont(peakScaleFont());
    graphics.setColour(juce::Colour(activePalette().textSecondary));
    for (const auto& number : numbers()) {
        graphics.drawText(peakScaleText(number.decibels), number.bounds, juce::Justification::centred, false);
    }
}
}  // namespace esgrove::plugin_shared
