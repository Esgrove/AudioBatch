/// Implements the full-band inspector panel, its collapsed rail, and the peak meter ballistics.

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

/// Inner margin of the panel, in pixels.
constexpr int MARGIN {10};
/// Height of the title row and the chevron, in pixels.
constexpr int TITLE_HEIGHT {22};
/// Height of a slider row, in pixels.
constexpr int SLIDER_HEIGHT {26};
/// Width of the slider captions, in pixels.
constexpr int LABEL_WIDTH {44};
/// Height of a horizontal peak meter row, in pixels.
constexpr int METER_HEIGHT {12};
/// Gap between a slider and its meter, in pixels.
constexpr int METER_GAP {2};
/// Gap between rows, in pixels.
constexpr int ROW_GAP {6};
/// Width of the value boxes, matching the band strips, in pixels.
constexpr int TEXT_BOX_WIDTH {78};
/// Height of the value boxes, matching the band strips, in pixels.
constexpr int TEXT_BOX_HEIGHT {22};
/// Inset of the chevron inside its square title cell, horizontally and vertically, in pixels.
constexpr int CHEVRON_INSET_X {6};
constexpr int CHEVRON_INSET_Y {4};
/// Gap between a horizontal meter and its readout, in pixels.
constexpr float READOUT_GAP {4.0F};
/// Outline thickness of the chevron, in pixels.
constexpr float CHEVRON_OUTLINE {1.5F};
/// Width of a rail meter, in pixels.
constexpr int RAIL_METER_WIDTH {6};
/// Width of the readout beside a horizontal peak meter, in pixels.
constexpr int READOUT_WIDTH {58};
/// Font height of the title, in pixels.
constexpr float TITLE_FONT_HEIGHT {16.0F};
/// Font height of the slider captions, in pixels.
constexpr float LABEL_FONT_HEIGHT {14.0F};
/// Font height of the peak readouts, in pixels.
constexpr float READOUT_FONT_HEIGHT {11.0F};
/// Wheel step of the Width slider, matching the band strips.
constexpr double WIDTH_WHEEL_STEP {0.01};

/// Converts a linear peak to dBFS, negative infinity for silence or invalid input.
float peakDecibels(const float peak)
{
    constexpr float silent = -std::numeric_limits<float>::infinity();
    return std::isfinite(peak) ? juce::Decibels::gainToDecibels(peak, silent) : silent;
}

/// Returns a chevron pointing left, toward opening, or right, toward closing.
juce::Path chevronPath(const bool pointsRight)
{
    juce::Path path;
    const float tip = pointsRight ? 1.0F : 0.0F;
    const float base = pointsRight ? 0.0F : 1.0F;
    path.startNewSubPath(base, 0.0F);
    path.lineTo(tip, 0.5F);
    path.lineTo(base, 1.0F);
    return path;
}
}  // namespace

/// Names the meter after its signal and explains its ballistics.
PeakMeter::PeakMeter(const juce::String& signal, const bool showReadout) : readout(showReadout)
{
    setTitle("Full band " + signal + " peak");
    setDescription(signal + " peak of the final output in dBFS. Click to reset the held peak");
    setTooltip(
        signal
        + " peak of the final output, after Mono. The bar holds for 1 second and falls at 12 dB per second. "
          "The number is the highest peak since it was last clicked, highlighted above 0 dBFS"
    );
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

/// Returns the displayed bar level, in dBFS, negative infinity when silent.
float PeakMeter::levelDecibels() const noexcept
{
    return level;
}

/// Forgets the level, the hold, and the held peak, as when metering stops.
void PeakMeter::clear()
{
    const auto previousValue = valueText();
    const float previousLevel = level;
    heldPeak.reset();
    holdRemaining = 0.0;
    level = -std::numeric_limits<float>::infinity();
    notifyChanges(previousValue, previousLevel);
}

/// Advances the ballistics by real elapsed seconds and folds in the peak measured since the previous refresh.
/// A peak at or above the current level replaces it instantly and restarts the hold.
/// Otherwise the hold runs out first, then the level falls, never below the new peak.
void PeakMeter::push(const float peak, const double elapsedSeconds)
{
    const auto previousValue = valueText();
    const float previousLevel = level;
    const float decibels = peakDecibels(peak);
    double remaining = std::isfinite(elapsedSeconds) ? std::max(0.0, elapsedSeconds) : 0.0;
    if (decibels >= level) {
        level = decibels;
        holdRemaining = PEAK_HOLD_SECONDS;
    } else {
        const double holding = std::min(holdRemaining, remaining);
        holdRemaining -= holding;
        remaining -= holding;
        const auto released = static_cast<float>(static_cast<double>(level) - PEAK_RELEASE_DB_PER_SECOND * remaining);
        level = std::max(released, decibels);
        if (level < PEAK_METER_MIN_DB && !std::isfinite(decibels)) {
            level = -std::numeric_limits<float>::infinity();
        }
    }
    if (std::isfinite(decibels)) {
        heldPeak = heldPeak.has_value() ? std::max(*heldPeak, decibels) : decibels;
    }
    notifyChanges(previousValue, previousLevel);
}

/// Restarts the held-peak readout from the next measured peak.
void PeakMeter::resetHold()
{
    const auto previousValue = valueText();
    heldPeak.reset();
    notifyChanges(previousValue, level);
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

/// Paints the scale track, the level bar with its part above 0 dBFS in orange, the 0 dBFS tick, and the readout.
void PeakMeter::paint(juce::Graphics& graphics)
{
    auto area = getLocalBounds().toFloat();
    if (readout) {
        const auto text = area.removeFromRight(static_cast<float>(READOUT_WIDTH));
        const bool over = heldPeak.has_value() && *heldPeak > 0.0F;
        graphics.setFont(monoFont(READOUT_FONT_HEIGHT));
        graphics.setColour(juce::Colour(over ? palette::ORANGE : palette::GREY_MIDDLE_LIGHT));
        graphics.drawText(readoutText() + " dB", text, juce::Justification::centredRight);
        area.removeFromRight(READOUT_GAP);
    }
    const bool vertical = area.getHeight() > area.getWidth();
    const auto track = vertical ? area : area.withSizeKeepingCentre(area.getWidth(), std::min(area.getHeight(), 6.0F));
    graphics.setColour(juce::Colour(palette::GREY_MEDIUM));
    graphics.fillRoundedRectangle(track, 2.0F);
    const auto proportion = [](const float decibels) {
        return std::clamp((decibels - PEAK_METER_MIN_DB) / (PEAK_METER_MAX_DB - PEAK_METER_MIN_DB), 0.0F, 1.0F);
    };
    const float zero = proportion(0.0F);
    const float filled = std::isfinite(level) ? proportion(level) : 0.0F;
    const auto span = [&track, vertical](const float start, const float end) {
        return vertical
            ? track.withTrimmedTop(track.getHeight() * (1.0F - end)).withTrimmedBottom(track.getHeight() * start)
            : track.withTrimmedLeft(track.getWidth() * start).withTrimmedRight(track.getWidth() * (1.0F - end));
    };
    if (filled > 0.0F) {
        graphics.setColour(juce::Colour(palette::BLUE));
        graphics.fillRect(span(0.0F, std::min(filled, zero)));
        if (filled > zero) {
            graphics.setColour(juce::Colour(palette::ORANGE));
            graphics.fillRect(span(zero, filled));
        }
    }
    graphics.setColour(juce::Colour(palette::GREY_LIGHT));
    if (vertical) {
        graphics.fillRect(track.getX(), track.getBottom() - track.getHeight() * zero, track.getWidth(), 1.0F);
    } else {
        graphics.fillRect(track.getX() + track.getWidth() * zero, area.getY(), 1.0F, area.getHeight());
    }
}

/// Repaints and notifies assistive technology only when the drawn level or the value changed.
void PeakMeter::notifyChanges(const juce::String& previousValue, const float previousLevel)
{
    const bool levelChanged = std::isfinite(previousLevel) != std::isfinite(level)
        || (std::isfinite(level) && !juce::approximatelyEqual(previousLevel, level));
    const auto value = valueText();
    if (levelChanged || previousValue != value) {
        repaint();
    }
    if (previousValue != value) {
        if (const auto* handler = getAccessibilityHandler()) {
            handler->notifyAccessibilityEvent(juce::AccessibilityEvent::valueChanged);
        }
    }
}

/// Creates the sliders, attaches them to the full-band parameters, and starts as a rail.
FullBandPanel::FullBandPanel(
    juce::AudioProcessorValueTreeState& parameters,
    ParameterHistory& history,
    const StereoHistory& stereoHistory
) :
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
    chevron.setColours(
        juce::Colour(palette::GREY_MIDDLE_LIGHT),
        juce::Colour(palette::GREY_SUPER_LIGHT),
        juce::Colour(palette::GREY_LIGHT)
    );
    chevron.setOutline(juce::Colour(palette::GREY_MIDDLE_LIGHT), CHEVRON_OUTLINE);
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
             &correlationMeter,
         })
    {
        child->setVisible(expanded);
    }
    railMidMeter.setVisible(!expanded);
    railSideMeter.setVisible(!expanded);
    if (!expanded) {
        discardPendingEdits();
        historyLane.setVisible(false);
    }
    const juce::String action = expanded ? "Hide full band controls" : "Show full band controls";
    chevron.setShape(chevronPath(expanded), false, true, false);
    chevron.setTitle(action);
    chevron.setTooltip(action);
    resized();
    repaint();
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

/// Lays out the rail's chevron and meters, or the panel's rows from the top,
/// showing the correlation meter and the history lane only while they fit.
void FullBandPanel::resized()
{
    if (!open) {
        auto area = getLocalBounds().reduced(0, MARGIN / 2);
        chevron.setBounds(area.removeFromTop(TITLE_HEIGHT).reduced(CHEVRON_INSET_X, CHEVRON_INSET_Y));
        area.removeFromTop(ROW_GAP);
        area.removeFromBottom(MARGIN / 2);
        const int metersWidth = RAIL_METER_WIDTH * 2 + 2;
        auto meters = area.withSizeKeepingCentre(metersWidth, area.getHeight());
        railMidMeter.setBounds(meters.removeFromLeft(RAIL_METER_WIDTH));
        railSideMeter.setBounds(meters.removeFromRight(RAIL_METER_WIDTH));
        return;
    }
    auto area = getLocalBounds().reduced(MARGIN);
    auto title = area.removeFromTop(TITLE_HEIGHT);
    chevron.setBounds(title.removeFromRight(TITLE_HEIGHT).reduced(CHEVRON_INSET_X, CHEVRON_INSET_Y));
    titleLabel.setBounds(title);
    area.removeFromTop(ROW_GAP);
    const auto sliderRow = [&area](ControlSlider& slider, juce::Label& label) {
        auto row = area.removeFromTop(SLIDER_HEIGHT);
        label.setBounds(row.removeFromLeft(LABEL_WIDTH));
        slider.setBounds(row);
    };
    const auto meterRow = [&area](PeakMeter& meter) {
        area.removeFromTop(METER_GAP);
        meter.setBounds(area.removeFromTop(METER_HEIGHT).withTrimmedLeft(LABEL_WIDTH));
        area.removeFromTop(ROW_GAP);
    };
    sliderRow(midSlider, midLabel);
    meterRow(midMeter);
    sliderRow(sideSlider, sideLabel);
    meterRow(sideMeter);
    sliderRow(widthSlider, widthLabel);
    area.removeFromTop(ROW_GAP);
    const bool correlationFits = area.getHeight() >= BAND_CORRELATION_HEIGHT;
    correlationMeter.setVisible(correlationFits);
    correlationMeter.setBounds(
        correlationFits ? area.removeFromTop(BAND_CORRELATION_HEIGHT).expanded(MARGIN, 0) : juce::Rectangle<int> {}
    );
    const bool historyFits = correlationFits && area.getHeight() >= STEREO_HISTORY_HEIGHT;
    historyLane.setVisible(historyFits);
    historyLane.setBounds(historyFits ? area.expanded(MARGIN, 0) : juce::Rectangle<int> {});
}

/// Names a slider for assistive technology and adds it with its caption.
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
}  // namespace esgrove::image_control
