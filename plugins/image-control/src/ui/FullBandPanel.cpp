/// Implements the full-band inspector panel and its collapsed rail.

#include "ui/FullBandPanel.h"

#include "dsp/BandCorrelation.h"
#include "Parameters.h"
#include "shared/ui/HistoryAttachments.h"
#include "shared/ui/MeterRange.h"
#include "shared/ui/PluginLookAndFeel.h"
#include "shared/ui/RadioChoice.h"
#include "shared/ui/Theme.h"
#include "ui/BandStrip.h"
#include "ui/StereoHistory.h"
#include "ui/StereoHistoryLane.h"
#include <initializer_list>

#include <functional>
#include <memory>
#include <tuple>
#include <utility>

namespace esgrove::image_control
{
namespace
{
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
/// Height of a radio choice row, in pixels.
constexpr int CHOICE_HEIGHT {22};
/// Number of captioned choice rows: Phase and Slope.
constexpr int CHOICE_ROWS {2};
/// Opacity of the Slope choice while linear-phase mode leaves it without effect.
constexpr float INACTIVE_ALPHA {0.45F};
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
/// Width of the rail's scale column between the meters, in pixels,
/// which fits a number such as -48 clear of the ticks on both sides.
constexpr int RAIL_SCALE_WIDTH {24};
/// Gap above the rail's meters, below the chevron, in pixels.
constexpr int RAIL_METER_TOP_GAP {4};
/// Font height of the title, in pixels.
constexpr float TITLE_FONT_HEIGHT {16.0F};
/// Font height of the slider captions, matching the band strips, in pixels.
constexpr float LABEL_FONT_HEIGHT {14.0F};
/// Wheel step of the Width slider, matching the band strips.
constexpr double WIDTH_WHEEL_STEP {0.01};

static_assert(
    FULL_BAND_PANEL_MIN_HEIGHT
        == MARGIN * 2 + TITLE_HEIGHT + ROW_GAP + SLIDER_ROWS * (SLIDER_LABEL_HEIGHT + SLIDER_HEIGHT)
            + CHOICE_ROWS * (SLIDER_LABEL_HEIGHT + CHOICE_HEIGHT) + ROW_GAP + METER_ROW_HEIGHT * 2 + METER_GAP
            + SCALE_HEIGHT,
    "The minimum panel height fits exactly the title, the slider and choice rows, and the peak meters with their scale"
);
static_assert(
    FULL_BAND_RAIL_WIDTH >= RAIL_METER_WIDTH * 2 + RAIL_SCALE_WIDTH,
    "The rail fits both meters and the scale between them"
);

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

}  // namespace

/// Creates the sliders and choices, attaches them to the full-band and crossover parameters, and starts as a rail.
FullBandPanel::FullBandPanel(
    juce::AudioProcessorValueTreeState& parameters,
    plugin_shared::ParameterHistory& history,
    const StereoHistory& stereoHistory
) :
    midMeter("Mid", plugin_shared::ColourRole::accent, true),
    sideMeter("Side", plugin_shared::ColourRole::side, true),
    railMidMeter("Mid", plugin_shared::ColourRole::accent, false),
    railSideMeter("Side", plugin_shared::ColourRole::side, false),
    historyLane(stereoHistory, FULL_BAND_METER, "Full band")
{
    setTitle("Full band controls");
    setFocusContainerType(juce::Component::FocusContainerType::focusContainer);
    titleLabel.setText("Full band", juce::dontSendNotification);
    titleLabel.setFont(plugin_shared::semiboldTextFont(TITLE_FONT_HEIGHT));
    titleLabel.setBorderSize({});
    plugin_shared::setThemedColour(titleLabel, juce::Label::textColourId, plugin_shared::ColourRole::textStrong);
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
    midAttachment
        = std::make_unique<plugin_shared::HistorySliderAttachment>(parameters, FULL_MID_ID, midSlider, history);
    sideAttachment
        = std::make_unique<plugin_shared::HistorySliderAttachment>(parameters, FULL_SIDE_ID, sideSlider, history);
    widthAttachment
        = std::make_unique<plugin_shared::HistorySliderAttachment>(parameters, FULL_WIDTH_ID, widthSlider, history);

    for (const auto& [label, choice, parameterId, text] :
         {
             std::tuple {&phaseLabel, &phaseChoice, PHASE_ID, "Phase"},
             std::tuple {&slopeLabel, &slopeChoice, SLOPE_ID, "Slope"},
         })
    {
        choice->setComponentID(parameterId);
        choice->setTitle(juce::String("Crossover ") + text);
        addChildComponent(*choice);
        label->setText(text, juce::dontSendNotification);
        label->setFont(plugin_shared::textFont(LABEL_FONT_HEIGHT));
        label->setJustificationType(juce::Justification::centredLeft);
        label->setBorderSize({});
        addChildComponent(*label);
    }
    phaseChoice.setTooltip(
        "Linear-phase crossovers keep every band in phase with a latency of about 90 ms. "
        "Minimum-phase crossovers have no latency and shift the phase around each crossover"
    );
    slopeChoice.setTooltip("Slope of the minimum-phase crossovers. Linear-phase crossovers always use one octave");
    phaseAttachment
        = std::make_unique<plugin_shared::HistoryChoiceAttachment>(parameters, PHASE_ID, phaseChoice, history);
    slopeAttachment
        = std::make_unique<plugin_shared::HistoryChoiceAttachment>(parameters, SLOPE_ID, slopeChoice, history);
    setSlopeActive(false);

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
    phaseAttachment.reset();
    slopeAttachment.reset();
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
             &phaseLabel,
             &slopeLabel,
             &midSlider,
             &sideSlider,
             &widthSlider,
             &phaseChoice,
             &slopeChoice,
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
    updateChevronIcons();
    const juce::String action = expanded ? "Hide full band controls" : "Show full band controls";
    chevron.setTitle(action);
    chevron.setTooltip(action);
    resized();
    repaint();
}

/// Dims the Slope choice and its caption while linear-phase mode leaves the slope without effect.
/// The choice stays editable, so a slope can be chosen before switching to minimum-phase mode.
void FullBandPanel::setSlopeActive(const bool active)
{
    const float alpha = active ? 1.0F : INACTIVE_ALPHA;
    slopeChoice.setAlpha(alpha);
    slopeLabel.setAlpha(alpha);
}

/// Selects the readings the history lane plots, as the band lanes do.
void FullBandPanel::setHistoryTraces(const HistoryTraces traces)
{
    historyLane.setTraces(traces);
}

/// Shows the levels between the ends of a range on every peak meter and both scales.
void FullBandPanel::setMeterRange(const plugin_shared::MeterRange range)
{
    for (auto* meter : {&midMeter, &sideMeter, &railMidMeter, &railSideMeter}) {
        meter->setMeterRange(range);
    }
    meterScale.setMeterRange(range);
    railScale.setMeterRange(range);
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

/// Draws the chevron again in the colours of the active theme.
void FullBandPanel::lookAndFeelChanged()
{
    updateChevronIcons();
}

/// Fills the panel or rail background.
void FullBandPanel::paint(juce::Graphics& graphics)
{
    graphics.setColour(juce::Colour(plugin_shared::activePalette().panel));
    graphics.fillRoundedRectangle(getLocalBounds().toFloat(), plugin_shared::corner_radius::PANEL);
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
void FullBandPanel::configureSlider(plugin_shared::ControlSlider& slider, juce::Label& label, const juce::String& text)
{
    slider.setName(text);
    slider.setTitle("Full band " + text);
    slider.setTextBoxStyle(juce::Slider::TextBoxRight, false, TEXT_BOX_WIDTH, TEXT_BOX_HEIGHT);
    addChildComponent(slider);
    label.setText(text, juce::dontSendNotification);
    label.setFont(plugin_shared::textFont(LABEL_FONT_HEIGHT));
    label.setJustificationType(juce::Justification::centredLeft);
    label.setBorderSize({});
    addChildComponent(label);
}

/// Lays out the open panel from the top: the title with the chevron, each slider and choice below its caption,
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
    for (const auto& [label, choice] : {std::pair {&phaseLabel, &phaseChoice}, std::pair {&slopeLabel, &slopeChoice}}) {
        label->setBounds(area.removeFromTop(SLIDER_LABEL_HEIGHT));
        choice->setBounds(area.removeFromTop(CHOICE_HEIGHT));
    }
    plugin_shared::alignRadioColumns({phaseChoice, slopeChoice});
    area.removeFromTop(ROW_GAP);
    midMeter.setBounds(area.removeFromTop(METER_ROW_HEIGHT));
    area.removeFromTop(METER_GAP);
    sideMeter.setBounds(area.removeFromTop(METER_ROW_HEIGHT));
    const auto levels = sideMeter.levelBounds().toNearestInt() + sideMeter.getPosition();
    meterScale.setBoundsAroundLevels({levels.getX(), area.getY(), levels.getWidth(), SCALE_HEIGHT});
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
/// reaching from one track to the other and spanning exactly the meter range on them.
void FullBandPanel::layOutRail()
{
    auto area = getLocalBounds().reduced(0, MARGIN / 2);
    chevron.setBounds(area.removeFromTop(TITLE_HEIGHT).withSizeKeepingCentre(TITLE_HEIGHT, TITLE_HEIGHT));
    area.removeFromTop(RAIL_METER_TOP_GAP);
    area.removeFromBottom(MARGIN / 2);
    auto meters = area.withSizeKeepingCentre(RAIL_METER_WIDTH * 2 + RAIL_SCALE_WIDTH, area.getHeight());
    railMidMeter.setBounds(meters.removeFromLeft(RAIL_METER_WIDTH));
    railSideMeter.setBounds(meters.removeFromRight(RAIL_METER_WIDTH));
    // The scale reaches from one track to the other, so its ticks touch the bars,
    // and spans the level bounds, the straight part of the tracks.
    const auto midTrack = railMidMeter.trackBounds().toNearestInt() + railMidMeter.getPosition();
    const auto sideTrack = railSideMeter.trackBounds().toNearestInt() + railSideMeter.getPosition();
    const auto levels = railMidMeter.levelBounds().toNearestInt() + railMidMeter.getPosition();
    railScale.setBoundsAroundLevels(
        {midTrack.getRight(), levels.getY(), sideTrack.getX() - midTrack.getRight(), levels.getHeight()}
    );
}

/// Points the chevron toward the action it performs, in the resting and hovered colours of the active theme.
void FullBandPanel::updateChevronIcons()
{
    const auto normal = chevronDrawable(open, plugin_shared::themeColour(plugin_shared::ColourRole::textSecondary));
    const auto over = chevronDrawable(open, plugin_shared::themeColour(plugin_shared::ColourRole::textStrong));
    chevron.setImages(&normal, &over, &over);
}
}  // namespace esgrove::image_control
