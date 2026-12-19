/// Implements the full-band inspector panel, its collapsed rail, the peak meter ballistics, and the peak meter scale.

#include "ui/FullBandPanel.h"

#include "dsp/BandCorrelation.h"
#include "Parameters.h"
#include "ui/BandStrip.h"
#include "ui/HistoryAttachments.h"
#include "ui/ImageControlLookAndFeel.h"
#include "ui/StereoHistory.h"
#include "ui/StereoHistoryLane.h"
#include <initializer_list>

#include <algorithm>
#include <cmath>
#include <functional>
#include <limits>
#include <memory>
#include <optional>
#include <utility>
#include <vector>

namespace esgrove::image_control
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

/// Space that one scale number takes along the scale.
struct ScaleLabelExtent final {
    /// Start of the number along the scale, in pixels.
    float start;
    /// End of the number along the scale, in pixels.
    float end;
};

/// Inner margin of the panel, in pixels.
constexpr int MARGIN {10};
/// Height of the title row and the chevron cell, in pixels.
constexpr int TITLE_HEIGHT {22};
/// Height of a slider caption row, matching the band strips, in pixels.
constexpr int SLIDER_LABEL_HEIGHT {18};
/// Height of a slider row, matching the band strips, in pixels.
constexpr int SLIDER_HEIGHT {26};
/// Number of slider rows in the open panel.
constexpr int SLIDER_ROWS {3};
/// Height of a horizontal peak meter row, in pixels.
constexpr int METER_ROW_HEIGHT {14};
/// Gap between the two peak meter rows, in pixels.
constexpr int METER_GAP {2};
/// Height of the horizontal scale under the peak meters, in pixels.
constexpr int SCALE_HEIGHT {14};
/// Gap between sections, in pixels.
constexpr int ROW_GAP {6};
/// Width of the value boxes, matching the band strips, in pixels.
constexpr int TEXT_BOX_WIDTH {78};
/// Height of the value boxes, matching the band strips, in pixels.
constexpr int TEXT_BOX_HEIGHT {22};
/// Inset of the chevron inside its square title cell, in pixels.
constexpr int CHEVRON_INSET {7};
/// Width of the side-pointing chevron glyph, in its own units.
constexpr float CHEVRON_DEPTH {3.5F};
/// Height of the side-pointing chevron glyph, in its own units.
constexpr float CHEVRON_SPAN {7.0F};
/// Stroke width of the chevron glyph, in its own units, matching the header chevron.
constexpr float CHEVRON_STROKE_WIDTH {1.0F};
/// Width of a rail meter column, which fits its caption above the bar, in pixels.
constexpr int RAIL_METER_WIDTH {10};
/// Width of the rail's scale column between the meters, which fits a number such as -48, in pixels.
constexpr int RAIL_SCALE_WIDTH {16};
/// Gap above the rail's meters, below the chevron, in pixels.
constexpr int RAIL_METER_TOP_GAP {4};
/// Thickness of a peak meter bar, in pixels.
constexpr float TRACK_THICKNESS {6.0F};
/// Thickness of the peak-hold marker, in pixels.
constexpr float HOLD_MARKER_THICKNESS {2.0F};
/// Width of the caption before a horizontal meter's bar, in pixels.
constexpr float CAPTION_WIDTH {12.0F};
/// Height of the caption above a vertical meter's bar, in pixels.
constexpr float CAPTION_HEIGHT {13.0F};
/// Gap between a caption and its bar, in pixels.
constexpr float CAPTION_GAP {4.0F};
/// Width of the readout beside a horizontal peak meter, in pixels.
constexpr float READOUT_WIDTH {58.0F};
/// Gap between a horizontal meter and its readout, in pixels.
constexpr float READOUT_GAP {4.0F};
/// Length of a scale tick, in pixels.
constexpr float SCALE_TICK_LENGTH {3.0F};
/// Number of ticks on the peak meter scale, both ends included.
constexpr int SCALE_TICK_COUNT {static_cast<int>((PEAK_METER_MAX_DB - PEAK_METER_MIN_DB) / PEAK_SCALE_TICK_DB) + 1};
/// Space kept between two scale numbers, in pixels.
constexpr float SCALE_LABEL_SPACING {3.0F};
/// Font height of the title, in pixels.
constexpr float TITLE_FONT_HEIGHT {16.0F};
/// Font height of the slider captions, matching the band strips, in pixels.
constexpr float LABEL_FONT_HEIGHT {14.0F};
/// Font height of the meter captions, in pixels.
constexpr float CAPTION_FONT_HEIGHT {11.0F};
/// Font height of the peak readouts, in pixels.
constexpr float READOUT_FONT_HEIGHT {11.0F};
/// Font height of the scale numbers, in pixels.
constexpr float SCALE_FONT_HEIGHT {9.0F};
/// Wheel step of the Width slider, matching the band strips.
constexpr double WIDTH_WHEEL_STEP {0.01};

static_assert(
    FULL_BAND_PANEL_MIN_HEIGHT
        == MARGIN * 2 + TITLE_HEIGHT + ROW_GAP + SLIDER_ROWS * (SLIDER_LABEL_HEIGHT + SLIDER_HEIGHT) + ROW_GAP
            + METER_ROW_HEIGHT * 2 + METER_GAP + SCALE_HEIGHT,
    "The minimum panel height fits exactly the title, the slider rows, and the peak meters with their scale"
);
static_assert(
    FULL_BAND_RAIL_WIDTH >= RAIL_METER_WIDTH * 2 + RAIL_SCALE_WIDTH,
    "The rail fits both meters and the scale between them"
);

/// Converts a linear peak to dBFS, negative infinity for silence or invalid input.
float peakDecibels(const float peak)
{
    constexpr float silent = -std::numeric_limits<float>::infinity();
    return std::isfinite(peak) ? juce::Decibels::gainToDecibels(peak, silent) : silent;
}

/// Lowers a level by a release over a time, never below a floor,
/// and drops it to silence once it falls below the scale while the floor is silent.
float release(const float level, const double ratePerSecond, const double seconds, const float floor)
{
    const auto released = static_cast<float>(static_cast<double>(level) - ratePerSecond * seconds);
    const float result = std::max(released, floor);
    return result < PEAK_METER_MIN_DB && !std::isfinite(floor) ? -std::numeric_limits<float>::infinity() : result;
}

/// Returns a line chevron pointing left, toward opening, or right, toward closing, in the given colour.
juce::DrawablePath chevronDrawable(const bool pointsRight, const juce::Colour colour)
{
    const float tip = pointsRight ? CHEVRON_DEPTH : 0.0F;
    const float base = pointsRight ? 0.0F : CHEVRON_DEPTH;
    juce::Path path;
    path.startNewSubPath(base, 0.0F);
    path.lineTo(tip, CHEVRON_SPAN * 0.5F);
    path.lineTo(base, CHEVRON_SPAN);
    juce::DrawablePath drawable;
    drawable.setPath(path);
    drawable.setFill(juce::Colours::transparentBlack);
    drawable.setStrokeFill(colour);
    drawable.setStrokeThickness(CHEVRON_STROKE_WIDTH);
    return drawable;
}

/// Returns the font of the scale numbers.
juce::Font scaleFont()
{
    return monoFont(SCALE_FONT_HEIGHT);
}
}  // namespace

/// Returns where a level sits along a meter, from 0 at the bottom of the scale to 1 at its top, clamped.
float peakMeterProportion(const float decibels)
{
    return std::clamp((decibels - PEAK_METER_MIN_DB) / (PEAK_METER_MAX_DB - PEAK_METER_MIN_DB), 0.0F, 1.0F);
}

/// Returns the number of a scale tick, signed above 0 dBFS, such as "+6", "0", or "-24".
juce::String peakScaleText(const float decibels)
{
    const int rounded = juce::roundToInt(decibels);
    return (rounded > 0 ? "+" : "") + juce::String(rounded);
}

/// Names the meter after its signal and explains its ballistics.
PeakMeter::PeakMeter(const juce::String& signal, const juce::Colour colour, const bool showReadout) :
    barColour(colour),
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

/// Returns the colour of the bar and its caption.
juce::Colour PeakMeter::colour() const noexcept
{
    return barColour;
}

/// Returns the bar's track in local coordinates: after the caption, and before the readout of a horizontal meter.
/// The panel lines the scale up with it.
juce::Rectangle<float> PeakMeter::trackBounds() const
{
    auto area = getLocalBounds().toFloat();
    if (area.getHeight() > area.getWidth()) {
        area.removeFromTop(CAPTION_HEIGHT + CAPTION_GAP);
        return area.withSizeKeepingCentre(std::min(area.getWidth(), TRACK_THICKNESS), area.getHeight());
    }
    area.removeFromLeft(CAPTION_WIDTH + CAPTION_GAP);
    if (readout) {
        area.removeFromRight(READOUT_WIDTH + READOUT_GAP);
    }
    return area.withSizeKeepingCentre(area.getWidth(), std::min(area.getHeight(), TRACK_THICKNESS));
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
    level = decibels >= level ? decibels : release(level, PEAK_BAR_RELEASE_DB_PER_SECOND, seconds, decibels);
    if (decibels >= holdLevel) {
        holdLevel = decibels;
        holdRemaining = PEAK_HOLD_SECONDS;
    } else {
        const double holding = std::min(holdRemaining, seconds);
        holdRemaining -= holding;
        holdLevel = release(holdLevel, PEAK_HOLD_RELEASE_DB_PER_SECOND, seconds - holding, decibels);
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
void PeakMeter::mouseDown(const juce::MouseEvent& event)
{
    if (event.mods.isLeftButtonDown()) {
        resetHold();
    }
}

/// Paints the caption, the track, the bar in the meter's colour with its part above 0 dBFS in orange,
/// the peak-hold marker, the 0 dBFS tick, and the readout.
void PeakMeter::paint(juce::Graphics& graphics)
{
    const auto bounds = getLocalBounds().toFloat();
    const bool vertical = bounds.getHeight() > bounds.getWidth();
    const auto track = trackBounds();
    graphics.setFont(semiboldTextFont(CAPTION_FONT_HEIGHT));
    graphics.setColour(barColour);
    if (vertical) {
        graphics.drawText(shortCaption, bounds.withHeight(CAPTION_HEIGHT), juce::Justification::centred, false);
    } else {
        graphics.drawText(shortCaption, bounds.withWidth(CAPTION_WIDTH), juce::Justification::centredLeft, false);
    }
    if (readout) {
        const bool over = heldPeak.has_value() && *heldPeak > 0.0F;
        graphics.setFont(monoFont(READOUT_FONT_HEIGHT));
        graphics.setColour(juce::Colour(over ? palette::ORANGE : palette::GREY_MIDDLE_LIGHT));
        graphics.drawText(
            readoutText() + " dB",
            bounds.withTrimmedLeft(bounds.getWidth() - READOUT_WIDTH),
            juce::Justification::centredRight
        );
    }

    graphics.setColour(juce::Colour(palette::GREY_MEDIUM));
    graphics.fillRoundedRectangle(track, corner_radius::CONTROL * 0.5F);
    const auto span = [&track, vertical](const float start, const float end) {
        return vertical
            ? track.withTrimmedTop(track.getHeight() * (1.0F - end)).withTrimmedBottom(track.getHeight() * start)
            : track.withTrimmedLeft(track.getWidth() * start).withTrimmedRight(track.getWidth() * (1.0F - end));
    };
    const float zero = peakMeterProportion(0.0F);
    const float filled = std::isfinite(level) ? peakMeterProportion(level) : 0.0F;
    if (filled > 0.0F) {
        graphics.setColour(barColour);
        graphics.fillRect(span(0.0F, std::min(filled, zero)));
        if (filled > zero) {
            graphics.setColour(juce::Colour(palette::ORANGE));
            graphics.fillRect(span(zero, filled));
        }
    }
    if (std::isfinite(holdLevel) && holdLevel >= PEAK_METER_MIN_DB) {
        const float held = peakMeterProportion(holdLevel);
        graphics.setColour(holdLevel > 0.0F ? juce::Colour(palette::ORANGE) : barColour.brighter(0.5F));
        if (vertical) {
            const float y = track.getBottom() - track.getHeight() * held;
            graphics.fillRect(
                track.getX(),
                std::min(y, track.getBottom() - HOLD_MARKER_THICKNESS),
                track.getWidth(),
                HOLD_MARKER_THICKNESS
            );
        } else {
            const float x = track.getX() + track.getWidth() * held;
            graphics.fillRect(
                std::min(x, track.getRight() - HOLD_MARKER_THICKNESS),
                track.getY(),
                HOLD_MARKER_THICKNESS,
                track.getHeight()
            );
        }
    }
    graphics.setColour(juce::Colour(palette::GREY_MIDDLE_LIGHT));
    if (vertical) {
        graphics.fillRect(track.getX(), track.getBottom() - track.getHeight() * zero, track.getWidth(), 1.0F);
    } else {
        graphics.fillRect(track.getX() + track.getWidth() * zero, track.getY(), 1.0F, track.getHeight());
    }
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

/// Returns the scale values that get a number at the current size, in PEAK_SCALE_LABEL_PRIORITY order.
/// A number is left out when it would overlap one already placed or run past the scale's ends.
std::vector<float> PeakMeterScale::labelledDecibels() const
{
    const bool vertical = getHeight() > getWidth();
    const auto length = static_cast<float>(vertical ? getHeight() : getWidth());
    const auto font = scaleFont();
    std::vector<ScaleLabelExtent> placed;
    std::vector<float> labels;
    for (const float decibels : PEAK_SCALE_LABEL_PRIORITY) {
        const float size
            = vertical ? font.getHeight() : juce::GlyphArrangement::getStringWidth(font, peakScaleText(decibels));
        const float position
            = vertical ? length * (1.0F - peakMeterProportion(decibels)) : length * peakMeterProportion(decibels);
        const float start = std::clamp(position - size * 0.5F, 0.0F, std::max(0.0F, length - size));
        const ScaleLabelExtent extent {.start = start, .end = start + size};
        const bool overlaps = std::ranges::any_of(placed, [&extent](const ScaleLabelExtent& other) {
            return extent.start < other.end + SCALE_LABEL_SPACING && other.start < extent.end + SCALE_LABEL_SPACING;
        });
        if (!overlaps && size <= length) {
            placed.push_back(extent);
            labels.push_back(decibels);
        }
    }
    return labels;
}

/// Paints a tick every PEAK_SCALE_TICK_DB along the long axis, and the numbers that fit.
/// Horizontal ticks hang from the top edge with the numbers below them.
/// Vertical ticks point in from both edges toward the meters on each side, with the numbers between them.
void PeakMeterScale::paint(juce::Graphics& graphics)
{
    const auto bounds = getLocalBounds().toFloat();
    const bool vertical = bounds.getHeight() > bounds.getWidth();
    graphics.setColour(juce::Colour(palette::GREY_MIDDLE));
    for (int tick = 0; tick < SCALE_TICK_COUNT; ++tick) {
        const float proportion = peakMeterProportion(PEAK_METER_MIN_DB + static_cast<float>(tick) * PEAK_SCALE_TICK_DB);
        if (vertical) {
            const float y = std::min(bounds.getBottom() - 1.0F, bounds.getBottom() - bounds.getHeight() * proportion);
            graphics.fillRect(bounds.getX(), y, SCALE_TICK_LENGTH, 1.0F);
            graphics.fillRect(bounds.getRight() - SCALE_TICK_LENGTH, y, SCALE_TICK_LENGTH, 1.0F);
        } else {
            const float x = std::min(bounds.getRight() - 1.0F, bounds.getX() + bounds.getWidth() * proportion);
            graphics.fillRect(x, bounds.getY(), 1.0F, SCALE_TICK_LENGTH);
        }
    }
    const auto font = scaleFont();
    graphics.setFont(font);
    graphics.setColour(juce::Colour(palette::GREY_MIDDLE_LIGHT));
    for (const float decibels : labelledDecibels()) {
        const auto text = peakScaleText(decibels);
        const float proportion = peakMeterProportion(decibels);
        if (vertical) {
            const float height = font.getHeight();
            const float centre = bounds.getBottom() - bounds.getHeight() * proportion;
            const float top = std::clamp(centre - height * 0.5F, bounds.getY(), bounds.getBottom() - height);
            graphics.drawText(text, bounds.withY(top).withHeight(height), juce::Justification::centred, false);
        } else {
            const float width = juce::GlyphArrangement::getStringWidth(font, text);
            const float centre = bounds.getX() + bounds.getWidth() * proportion;
            const float left = std::clamp(centre - width * 0.5F, bounds.getX(), bounds.getRight() - width);
            graphics.drawText(
                text,
                juce::Rectangle<float>(
                    left, bounds.getY() + SCALE_TICK_LENGTH, width, bounds.getHeight() - SCALE_TICK_LENGTH
                ),
                juce::Justification::centred,
                false
            );
        }
    }
}

/// Creates the sliders, attaches them to the full-band parameters, and starts as a rail.
FullBandPanel::FullBandPanel(
    juce::AudioProcessorValueTreeState& parameters,
    ParameterHistory& history,
    const StereoHistory& stereoHistory
) :
    midMeter("Mid", juce::Colour(palette::BLUE), true),
    sideMeter("Side", juce::Colour(palette::GREEN), true),
    railMidMeter("Mid", juce::Colour(palette::BLUE), false),
    railSideMeter("Side", juce::Colour(palette::GREEN), false),
    historyLane(stereoHistory, FULL_BAND_METER, "Full band")
{
    setTitle("Full band controls");
    setFocusContainerType(juce::Component::FocusContainerType::focusContainer);
    titleLabel.setText("Full band", juce::dontSendNotification);
    titleLabel.setFont(semiboldTextFont(TITLE_FONT_HEIGHT));
    titleLabel.setBorderSize({});
    titleLabel.setColour(juce::Label::textColourId, juce::Colour(palette::GREY_SUPER_LIGHT));
    addChildComponent(titleLabel);

    chevron.setComponentID("full-band-chevron");
    chevron.setWantsKeyboardFocus(true);
    chevron.setEdgeIndent(CHEVRON_INSET);
    chevron.setColour(juce::DrawableButton::backgroundColourId, juce::Colours::transparentBlack);
    chevron.setColour(juce::DrawableButton::backgroundOnColourId, juce::Colours::transparentBlack);
    chevron.onClick = [this] {
        if (onToggle) {
            onToggle();
        }
    };
    addAndMakeVisible(chevron);

    configureSlider(midSlider, midLabel, "Mid");
    configureSlider(sideSlider, sideLabel, "Side");
    configureSlider(widthSlider, widthLabel, "Width");
    midSlider.setDoubleClickReturnValue(true, 0.0);
    sideSlider.setDoubleClickReturnValue(true, 0.0);
    widthSlider.setDoubleClickReturnValue(true, 1.0);
    widthSlider.setWheelStep(WIDTH_WHEEL_STEP);
    midSlider.setTooltip("Level of the whole output's mid, after the bands are joined. Double-click to reset");
    sideSlider.setTooltip(
        "Level of the whole output's side, after the bands are joined. Off makes the output mono. Double-click to reset"
    );
    widthSlider.setTooltip(
        "Side multiplier of the whole output after the bands are joined, band pans included: "
        "0 is mono, 1 is unchanged, and 2 doubles Side. Double-click to reset"
    );
    midAttachment = std::make_unique<HistorySliderAttachment>(parameters, FULL_MID_ID, midSlider, history);
    sideAttachment = std::make_unique<HistorySliderAttachment>(parameters, FULL_SIDE_ID, sideSlider, history);
    widthAttachment = std::make_unique<HistorySliderAttachment>(parameters, FULL_WIDTH_ID, widthSlider, history);

    for (auto* meter : {&midMeter, &sideMeter, &railMidMeter, &railSideMeter}) {
        addChildComponent(*meter);
    }
    railMidMeter.setTitle("Full band Mid peak, collapsed");
    railSideMeter.setTitle("Full band Side peak, collapsed");
    meterScale.setComponentID("full-band-peak-scale");
    railScale.setComponentID("full-band-rail-peak-scale");
    addChildComponent(meterScale);
    addChildComponent(railScale);
    addChildComponent(correlationMeter);
    addChildComponent(historyLane);
    setExpanded(false);
}

/// Ends active slider gestures and detaches the attachments before the sliders are destroyed.
FullBandPanel::~FullBandPanel()
{
    discardPendingEdits();
    midAttachment.reset();
    sideAttachment.reset();
    widthAttachment.reset();
}

/// Reports whether the panel is open rather than a rail.
bool FullBandPanel::isExpanded() const noexcept
{
    return open;
}

/// Reports whether the open panel has room for its history lane.
bool FullBandPanel::isHistoryShown() const
{
    return historyLane.isVisible();
}

/// Clears the correlation meter history, as when metering stops.
void FullBandPanel::clearCorrelation()
{
    correlationMeter.clearHistory();
}

/// Clears every peak meter, as when peak metering stops.
void FullBandPanel::clearPeaks()
{
    for (auto* meter : {&midMeter, &sideMeter, &railMidMeter, &railSideMeter}) {
        meter->clear();
    }
}

/// Cancels unfinished numeric entry and pointer gestures, as a host state restore does for the band strips.
void FullBandPanel::discardPendingEdits()
{
    for (auto* slider : {&midSlider, &sideSlider, &widthSlider}) {
        slider->hideTextBox(true);
        slider->endDrag();
    }
}

/// Feeds the latest final-output peaks to the meters of the open panel and the rail alike.
/// Runs on the message thread once per display refresh.
void FullBandPanel::pushPeaks(const float mid, const float side, const double elapsedSeconds)
{
    midMeter.push(mid, elapsedSeconds);
    sideMeter.push(side, elapsedSeconds);
    railMidMeter.push(mid, elapsedSeconds);
    railSideMeter.push(side, elapsedSeconds);
}

/// Redraws the history lane for the selected span.
void FullBandPanel::refreshHistory(const double spanSeconds)
{
    historyLane.refresh(spanSeconds);
}

/// Feeds the full-band correlation to its meter with the shared Persistence.
void FullBandPanel::setCorrelation(const float value, const double elapsedSeconds, const double persistenceSeconds)
{
    correlationMeter.setCorrelation(value, elapsedSeconds, persistenceSeconds);
}

/// Shows the open panel or the rail, and points the chevron toward the action it performs.
void FullBandPanel::setExpanded(const bool expanded)
{
    open = expanded;
    for (juce::Component* child :
         std::initializer_list<juce::Component*> {
             &titleLabel,
             &midLabel,
             &sideLabel,
             &widthLabel,
             &midSlider,
             &sideSlider,
             &widthSlider,
             &midMeter,
             &sideMeter,
             &meterScale,
             &correlationMeter,
         })
    {
        child->setVisible(expanded);
    }
    railMidMeter.setVisible(!expanded);
    railSideMeter.setVisible(!expanded);
    railScale.setVisible(!expanded);
    if (!expanded) {
        discardPendingEdits();
        historyLane.setVisible(false);
    }
    const auto normal = chevronDrawable(expanded, juce::Colour(palette::GREY_MIDDLE_LIGHT));
    const auto over = chevronDrawable(expanded, juce::Colour(palette::GREY_SUPER_LIGHT));
    chevron.setImages(&normal, &over, &over);
    const juce::String action = expanded ? "Hide full band controls" : "Show full band controls";
    chevron.setTitle(action);
    chevron.setTooltip(action);
    resized();
    repaint();
}

/// Selects the readings the history lane plots, as the band lanes do.
void FullBandPanel::setHistoryTraces(const HistoryTraces traces)
{
    historyLane.setTraces(traces);
}

/// Selects trend or live numbers for the correlation meter, as the band meters do.
void FullBandPanel::setSmoothedReadout(const bool smoothed)
{
    correlationMeter.setSmoothedReadout(smoothed);
}

void FullBandPanel::setToggleCallback(std::function<void()> callback)
{
    onToggle = std::move(callback);
}

/// Fills the panel or rail background.
void FullBandPanel::paint(juce::Graphics& graphics)
{
    graphics.setColour(juce::Colour(palette::GREY_SEMI_DARK));
    graphics.fillRoundedRectangle(getLocalBounds().toFloat(), corner_radius::PANEL);
}

/// Lays out the rail or the open panel.
void FullBandPanel::resized()
{
    if (open) {
        layOutPanel();
    } else {
        layOutRail();
    }
}

/// Names a slider for assistive technology and adds it with its caption, styled as in the band strips.
void FullBandPanel::configureSlider(ControlSlider& slider, juce::Label& label, const juce::String& text)
{
    slider.setName(text);
    slider.setTitle("Full band " + text);
    slider.setTextBoxStyle(juce::Slider::TextBoxRight, false, TEXT_BOX_WIDTH, TEXT_BOX_HEIGHT);
    addChildComponent(slider);
    label.setText(text, juce::dontSendNotification);
    label.setFont(textFont(LABEL_FONT_HEIGHT));
    label.setJustificationType(juce::Justification::centredLeft);
    label.setBorderSize({});
    addChildComponent(label);
}

/// Lays out the open panel from the top: the title with the chevron, each slider below its caption,
/// the Mid and Side meters with the scale under their tracks,
/// then the correlation meter and the history lane only while they fit.
void FullBandPanel::layOutPanel()
{
    auto area = getLocalBounds().reduced(MARGIN);
    auto title = area.removeFromTop(TITLE_HEIGHT);
    chevron.setBounds(title.removeFromRight(TITLE_HEIGHT));
    titleLabel.setBounds(title);
    area.removeFromTop(ROW_GAP);
    for (const auto& [label, slider] :
         {
             std::pair {&midLabel, &midSlider},
             std::pair {&sideLabel, &sideSlider},
             std::pair {&widthLabel, &widthSlider},
         })
    {
        label->setBounds(area.removeFromTop(SLIDER_LABEL_HEIGHT));
        slider->setBounds(area.removeFromTop(SLIDER_HEIGHT));
    }
    area.removeFromTop(ROW_GAP);
    midMeter.setBounds(area.removeFromTop(METER_ROW_HEIGHT));
    area.removeFromTop(METER_GAP);
    sideMeter.setBounds(area.removeFromTop(METER_ROW_HEIGHT));
    const auto track = sideMeter.trackBounds().toNearestInt() + sideMeter.getPosition();
    meterScale.setBounds(track.getX(), area.getY(), track.getWidth(), SCALE_HEIGHT);
    area.removeFromTop(SCALE_HEIGHT);
    area.removeFromTop(ROW_GAP);
    const bool correlationFits = area.getHeight() >= BAND_CORRELATION_HEIGHT;
    correlationMeter.setVisible(correlationFits);
    correlationMeter.setBounds(correlationFits ? area.removeFromTop(BAND_CORRELATION_HEIGHT) : juce::Rectangle<int> {});
    const bool historyFits = correlationFits && area.getHeight() >= STEREO_HISTORY_HEIGHT;
    historyLane.setVisible(historyFits);
    historyLane.setBounds(historyFits ? area : juce::Rectangle<int> {});
}

/// Lays out the rail:
/// the chevron at the top, then the captioned Mid and Side meters with the numbered scale between them,
/// spanning exactly their tracks.
void FullBandPanel::layOutRail()
{
    auto area = getLocalBounds().reduced(0, MARGIN / 2);
    chevron.setBounds(area.removeFromTop(TITLE_HEIGHT).withSizeKeepingCentre(TITLE_HEIGHT, TITLE_HEIGHT));
    area.removeFromTop(RAIL_METER_TOP_GAP);
    area.removeFromBottom(MARGIN / 2);
    auto meters = area.withSizeKeepingCentre(RAIL_METER_WIDTH * 2 + RAIL_SCALE_WIDTH, area.getHeight());
    railMidMeter.setBounds(meters.removeFromLeft(RAIL_METER_WIDTH));
    railSideMeter.setBounds(meters.removeFromRight(RAIL_METER_WIDTH));
    const auto track = railMidMeter.trackBounds().toNearestInt() + railMidMeter.getPosition();
    railScale.setBounds(meters.getX(), track.getY(), meters.getWidth(), track.getHeight());
}
}  // namespace esgrove::image_control
