/// Implements BandStrip: the slider setup and layout,
/// its independent Width and Recover attachments, and Link's balanced Side-trim host gestures.

#include "ui/BandStrip.h"

#include "Parameters.h"
#include "shared/state/ParameterHistory.h"
#include "shared/ui/HistoryAttachments.h"
#include "shared/ui/PluginLookAndFeel.h"
#include "shared/ui/Theme.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <memory>
#include <utility>

namespace esgrove::image_control
{
namespace
{
/// Height of the name and range rows, in pixels.
constexpr int HEADER_ROW_HEIGHT {20};
/// Height of the labels above the sliders, in pixels.
constexpr int SLIDER_LABEL_HEIGHT {18};
/// Height of the sliders, in pixels.
constexpr int SLIDER_HEIGHT {26};
/// Width of the value boxes of the sliders, in pixels.
constexpr int TEXT_BOX_WIDTH {78};
/// Height of the value boxes of the sliders, in pixels.
constexpr int TEXT_BOX_HEIGHT {22};
/// Width of the Link toggle, in pixels.
constexpr int LINK_WIDTH {60};
/// Gap between the Solo button and the Link toggle, in pixels.
constexpr int SOLO_GAP {6};
/// Insets only Solo artwork to 16 logical units inside its unchanged 20-by-20 interaction bounds.
constexpr int SOLO_ICON_INDENT {2};
/// Gap separating the inline name, range, and heading buttons, in pixels.
constexpr int HEADER_TEXT_GAP {8};
/// How far the soloed headphone icon moves towards the strong text colour while the pointer is over the Solo button.
constexpr float SOLO_HOVER_EMPHASIS {0.23F};
/// Largest vertical gap between the range label and the first slider row, in pixels.
/// The gap only takes height the slider rows do not need, so it is gone at the minimum strip height.
constexpr int HEADER_SLIDER_GAP {16};
/// Inner margin of the strip, in pixels.
constexpr int MARGIN {10};
/// Number of slider rows: Mid, Side, Width, Recover, and Pan.
constexpr int SLIDER_ROWS {5};
/// Font height of the band name.
constexpr float NAME_FONT_HEIGHT {16.0F};
/// Font height of the band range and the slider labels.
constexpr float LABEL_FONT_HEIGHT {14.0F};
/// Width change per mouse wheel step.
constexpr double WIDTH_WHEEL_STEP {0.01};
/// Recovery change per mouse wheel step, in percent.
constexpr double RECOVER_WHEEL_STEP_PERCENT {1.0};
/// Change of the Pan slider per mouse wheel step, in percent.
constexpr double PAN_WHEEL_STEP {1.0};
/// Side of the square box the headphone icon of the Solo button is drawn in, in icon units.
constexpr float HEADPHONE_BOX {24.0F};
/// Thickness of the headband of the headphone icon, in icon units.
constexpr float HEADBAND_THICKNESS {2.0F};
/// Corner radius of the ear cups of the headphone icon, in icon units.
constexpr float EAR_CUP_CORNER {1.5F};
/// Height of the compact editable value row, in pixels.
constexpr int COMPACT_VALUE_HEIGHT {24};
/// Narrow inset leaves room for four compact values at the minimum 180-pixel column width.
constexpr int COMPACT_MARGIN {2};
/// Gap between compact numeric fields, in pixels.
constexpr int COMPACT_VALUE_GAP {2};
/// Relative field widths at a 180-pixel column: gains keep signed tenths, Width keeps hundredths, and Pan four glyphs.
constexpr std::array COMPACT_FIELD_WEIGHTS {49, 49, 40, 32};
/// Total field allocation units, excluding gaps.
constexpr int COMPACT_TOTAL_FIELD_WEIGHT {170};

static_assert(BAND_STRIP_COMPACT_HEIGHT == COMPACT_MARGIN * 2 + COMPACT_VALUE_HEIGHT);

static_assert(
    BAND_STRIP_MIN_HEIGHT == MARGIN * 2 + HEADER_ROW_HEIGHT * 2 + SLIDER_ROWS * (SLIDER_LABEL_HEIGHT + SLIDER_HEIGHT),
    "The minimum strip height must fit the margins, the header rows, and the slider rows"
);

/// Measures the label's actual drawing font and insets without allowing fitted-text compression.
int headingLabelWidth(juce::Label& label)
{
    auto& lookAndFeel = label.getLookAndFeel();
    return static_cast<int>(
               std::ceil(juce::GlyphArrangement::getStringWidth(lookAndFeel.getLabelFont(label), label.getText()))
           )
        + lookAndFeel.getLabelBorderSize(label).getLeftAndRight();
}

/// Returns a headphone icon in a HEADPHONE_BOX square: a headband arc over two ear cups.
juce::Path headphonePath()
{
    constexpr float centreX {HEADPHONE_BOX * 0.5F};
    constexpr float bandCentreY {13.0F};
    constexpr float bandRadius {8.0F};
    constexpr float cupTop {12.5F};
    constexpr float cupWidth {5.0F};
    constexpr float cupHeight {8.5F};
    juce::Path headband;
    headband.addCentredArc(
        centreX,
        bandCentreY,
        bandRadius,
        bandRadius,
        0.0F,
        -juce::MathConstants<float>::halfPi,
        juce::MathConstants<float>::halfPi,
        true
    );
    juce::Path icon;
    juce::PathStrokeType(HEADBAND_THICKNESS, juce::PathStrokeType::curved, juce::PathStrokeType::rounded)
        .createStrokedPath(icon, headband);
    icon.addRoundedRectangle(centreX - bandRadius - 1.0F, cupTop, cupWidth, cupHeight, EAR_CUP_CORNER);
    icon.addRoundedRectangle(centreX + bandRadius + 1.0F - cupWidth, cupTop, cupWidth, cupHeight, EAR_CUP_CORNER);
    return icon;
}

/// Returns the headphone icon filled with a colour.
/// Every state of the Solo button uses the same path, so the icon does not move between them.
std::unique_ptr<juce::Drawable> headphoneIcon(const juce::Colour colour)
{
    auto icon = std::make_unique<juce::DrawablePath>();
    icon->setPath(headphonePath());
    icon->setFill(colour);
    return icon;
}

/// Sets a parameter to a plain value, inside the gesture already open, or in a gesture of its own.
void setSideValue(juce::RangedAudioParameter& parameter, const float value, const bool inGesture)
{
    if (inGesture) {
        parameter.setValueNotifyingHost(parameter.convertTo0to1(value));
    } else {
        setParameterInGesture(parameter, value);
    }
}
}  // namespace

/// Creates the controls of a band, attaches Mid, Side, Width, Recover, Pan, and Solo to their parameters,
/// and binds Link to the editor settings.
BandStrip::BandStrip(
    juce::AudioProcessorValueTreeState& parameters,
    juce::ValueTree& editorState,
    const std::size_t band,
    plugin_shared::ParameterHistory& localHistory
) :
    sideParameter(*parameters.getParameter(sideGainParameterId(band))),
    history(localHistory),
    sideId(sideGainParameterId(band))
{
    setTitle(bandName(band) + " band controls");
    setFocusContainerType(juce::Component::FocusContainerType::keyboardFocusContainer);
    nameLabel.setText(bandName(band), juce::dontSendNotification);
    nameLabel.setFont(plugin_shared::semiboldTextFont(NAME_FONT_HEIGHT));
    nameLabel.setBorderSize({});
    plugin_shared::setThemedColour(nameLabel, juce::Label::textColourId, plugin_shared::ColourRole::textStrong);
    nameLabel.setJustificationType(juce::Justification::centredLeft);
    rangeLabel.setFont(plugin_shared::textFont(LABEL_FONT_HEIGHT));
    rangeLabel.setBorderSize({});
    rangeLabel.setJustificationType(juce::Justification::centredLeft);
    plugin_shared::setThemedColour(rangeLabel, juce::Label::textColourId, plugin_shared::ColourRole::textSecondary);
    addAndMakeVisible(nameLabel);
    addAndMakeVisible(rangeLabel);

    configureSlider(midSlider, midLabel, "Mid");
    configureSlider(sideSlider, sideLabel, "Side");
    midSlider.setDoubleClickReturnValue(true, 0.0);
    sideSlider.setDoubleClickReturnValue(true, 0.0);
    midSlider.setTooltip("Level of the band's mid, what both channels share. Double-click to reset");
    sideSlider.setTooltip(
        "Level of the band's side, what differs between the channels. Off makes the band mono. Double-click to reset"
    );
    midAttachment = std::make_unique<plugin_shared::HistorySliderAttachment>(
        parameters, midGainParameterId(band), midSlider, history
    );
    sideAttachment = std::make_unique<plugin_shared::HistorySliderAttachment>(
        parameters, sideGainParameterId(band), sideSlider, history
    );

    configureSlider(widthSlider, widthLabel, "Width");
    widthSlider.setWheelStep(WIDTH_WHEEL_STEP);
    widthSlider.setTooltip(
        "Independent side multiplier after Mid and Side trims: 0 is mono, 1 is unchanged, and 2 doubles Side. "
        "Double-click to reset"
    );
    widthSlider.setDoubleClickReturnValue(true, 1.0);
    widthAttachment = std::make_unique<plugin_shared::HistorySliderAttachment>(
        parameters, widthParameterId(band), widthSlider, history
    );

    configureSlider(recoverSlider, recoverLabel, "Recover");
    recoverSlider.setWheelStep(RECOVER_WHEEL_STEP_PERCENT);
    recoverSlider.setTooltip(
        "Mix phase-rotated removed Side detail into Mid. Only works with Width below 1. "
        "Side off disables the recovery source. Mid off can still retain recovered Side. Double-click to turn off"
    );
    recoverSlider.setDoubleClickReturnValue(true, 0.0);
    recoverAttachment = std::make_unique<plugin_shared::HistorySliderAttachment>(
        parameters, recoverParameterId(band), recoverSlider, history
    );

    configureSlider(panSlider, panLabel, "Pan");
    panSlider.setDoubleClickReturnValue(true, 0.0);
    panSlider.setWheelStep(PAN_WHEEL_STEP);
    panSlider.setTooltip("Moves the band toward the left or right channel after its width. Double-click to centre");
    panAttachment = std::make_unique<plugin_shared::HistorySliderAttachment>(
        parameters, panParameterId(band), panSlider, history
    );

    linkButton.getToggleStateValue().referTo(editorState.getPropertyAsValue(linkPropertyName(band), nullptr));
    linkButton.setTooltip(
        "Editing Mid also moves the Side trim by the same amount, including drag, wheel, keys, and numeric entry. "
        "Width and Recover stay independent"
    );
    addAndMakeVisible(linkButton);

    updateSoloIcons();
    soloButton.setColour(juce::DrawableButton::backgroundColourId, juce::Colours::transparentBlack);
    soloButton.setColour(juce::DrawableButton::backgroundOnColourId, juce::Colours::transparentBlack);
    soloButton.setEdgeIndent(SOLO_ICON_INDENT);
    soloButton.setClickingTogglesState(true);
    soloButton.setTooltip(
        "Solo: listen to this band only. Solo several bands to hear them together. Press S over a band to toggle it"
    );
    soloAttachment = std::make_unique<plugin_shared::HistoryButtonAttachment>(
        parameters, soloParameterId(band), soloButton, history
    );
    addAndMakeVisible(soloButton);

    midSlider.onDragStart = [this] {
        linkedGeneration = history.generation();
        linkedHistoryEditing = history.isEditing();
        // The slider listener ends before onDragEnd, so this nested frame keeps linked writes in one command.
        // A restore from beginChangeGesture cancels the listener's frame and must not open a replacement here.
        if (linkedHistoryEditing) {
            history.beginEdit(midSlider.getTitle());
        }
        draggingMid = true;
        linkedMidStart = midSlider.getValue();
        linkedSideStart = sideSlider.getValue();
        linkedSideGesture = linkButton.getToggleState();
        if (linkedSideGesture) {
            sideParameter.beginChangeGesture();
        }
    };
    midSlider.onDragEnd = [this] {
        if (linkedSideGesture) {
            sideParameter.endChangeGesture();
            linkedSideGesture = false;
        }
        draggingMid = false;
        if (linkedHistoryEditing && linkedGeneration == history.generation()) {
            history.endEdit();
        }
        linkedHistoryEditing = false;
    };
    midSlider.onValueChange = [this] {
        if (!linkedHistoryEditing || linkedGeneration != history.generation()) {
            return;
        }
        if (draggingMid && linkedSideGesture && linkedSideStart > static_cast<double>(BAND_GAIN_MIN_DB)) {
            const double side = std::clamp(
                linkedSideStart + midSlider.getValue() - linkedMidStart,
                static_cast<double>(BAND_GAIN_MIN_DB),
                static_cast<double>(BAND_GAIN_MAX_DB)
            );
            history.touch(sideId);
            setSideValue(sideParameter, static_cast<float>(side), true);
        }
    };

    for (auto* slider : {&midSlider, &sideSlider, &panSlider, &widthSlider, &recoverSlider}) {
        slider->setTitle(bandName(band) + " " + slider->getName());
    }
    soloButton.setTitle(bandName(band) + " Solo");
    linkButton.setTitle(bandName(band) + " Link");
    soloButton.setWantsKeyboardFocus(true);
    linkButton.setWantsKeyboardFocus(true);
    int focusOrder = 1;
    for (auto* control :
         std::array<juce::Component*, 7> {
             &soloButton,
             &linkButton,
             &midSlider,
             &sideSlider,
             &widthSlider,
             &recoverSlider,
             &panSlider,
         })
    {
        control->setExplicitFocusOrder(focusOrder++);
    }
}

/// Closes active gestures and detaches the sliders before they are destroyed.
BandStrip::~BandStrip()
{
    for (auto* slider : {&midSlider, &sideSlider, &panSlider, &widthSlider, &recoverSlider}) {
        slider->hideTextBox(true);
        slider->endDrag();
        slider->onDragStart = nullptr;
        slider->onDragEnd = nullptr;
        slider->onValueChange = nullptr;
    }
    midAttachment.reset();
    sideAttachment.reset();
    panAttachment.reset();
    widthAttachment.reset();
    recoverAttachment.reset();
    soloAttachment.reset();
}

/// Checks uncompressed heading glyphs against the current width, including buttons, gaps, and disclosure space.
/// The message-thread editor combines all bands' fit results before selecting their shared heading layout.
bool BandStrip::canFitInlineRange()
{
    const int requiredWidth = MARGIN * 2 + headerDisclosureInset + LINK_WIDTH + SOLO_GAP + HEADER_ROW_HEIGHT
        + headingLabelWidth(nameLabel) + headingLabelWidth(rangeLabel) + HEADER_TEXT_GAP * 2;
    return rangeLabel.getText().isNotEmpty() && getWidth() >= requiredWidth;
}

/// Cancels unfinished numeric text after a host restore, without overwriting restored parameter values.
void BandStrip::discardPendingEdits()
{
    for (auto* slider : {&midSlider, &sideSlider, &widthSlider, &recoverSlider, &panSlider}) {
        slider->hideTextBox(true);
        slider->endDrag();
    }
}

/// Finishes edits before changing geometry, retaining controls, attachments, tooltips, and editor-only Link state.
/// Focus on controls hidden by compaction moves to Mid. Focus on the four retained values stays on its slider.
void BandStrip::setCompact(const bool shouldBeCompact)
{
    if (compact == shouldBeCompact) {
        return;
    }
    juce::Component::SafePointer<juce::Component> focusedControl;
    for (auto* control :
         std::array<juce::Component*, 7> {
             &midSlider,
             &sideSlider,
             &widthSlider,
             &recoverSlider,
             &panSlider,
             &soloButton,
             &linkButton,
         })
    {
        if (control->hasKeyboardFocus(true)) {
            focusedControl = control;
            break;
        }
    }
    for (auto* slider : {&midSlider, &sideSlider, &widthSlider, &recoverSlider, &panSlider}) {
        slider->hideTextBox(false);
        slider->endDrag();
    }
    compact = shouldBeCompact;
    midSlider.setCompactValue(compact ? "M" : "");
    sideSlider.setCompactValue(compact ? "S" : "");
    widthSlider.setCompactValue(compact ? "W" : "");
    panSlider.setCompactValue(compact ? "P" : "");
    for (auto* control :
         std::array<juce::Component*, 10> {
             &nameLabel,
             &rangeLabel,
             &midLabel,
             &sideLabel,
             &widthLabel,
             &recoverLabel,
             &panLabel,
             &recoverSlider,
             &soloButton,
             &linkButton,
         })
    {
        control->setVisible(!compact);
    }
    resized();
    if (focusedControl != nullptr && isShowing()) {
        if (compact && focusedControl.getComponent() != &midSlider && focusedControl.getComponent() != &sideSlider
            && focusedControl.getComponent() != &widthSlider && focusedControl.getComponent() != &panSlider)
        {
            midSlider.grabKeyboardFocus();
        } else {
            focusedControl->grabKeyboardFocus();
        }
    }
}

/// Reserves editor-owned disclosure space without overlapping Solo or Link in the full heading.
void BandStrip::setHeaderDisclosureInset(const int inset)
{
    headerDisclosureInset = std::max(0, inset);
    resized();
}

/// Applies the message-thread editor's shared wrapping requirement without touching numeric drafts or gestures.
void BandStrip::setRangeOnSecondRow(const bool secondRow)
{
    if (rangeOnSecondRow == secondRow) {
        return;
    }
    rangeOnSecondRow = secondRow;
    if (!compact) {
        resized();
    }
}

/// Draws the Solo icon again in the colours of the active theme.
void BandStrip::lookAndFeelChanged()
{
    updateSoloIcons();
}

/// Paints the rounded background of the strip.
void BandStrip::paint(juce::Graphics& graphics)
{
    graphics.setColour(juce::Colour(plugin_shared::activePalette().panel));
    graphics.fillRoundedRectangle(getLocalBounds().toFloat(), plugin_shared::corner_radius::PANEL);
}

/// Uses one compact row of four values, with inline full names only when their worst-case glyphs fit together.
/// Expanded headings share a row only when both full labels fit and the editor permits the shared inline layout.
/// Otherwise the range keeps its own row. A gap takes at most 16 spare pixels before the five fixed-font slider rows,
/// which share the remaining height evenly without interrupting their editors or gestures.
void BandStrip::resized()
{
    if (compact) {
        auto values = getLocalBounds().reduced(COMPACT_MARGIN).removeFromTop(COMPACT_VALUE_HEIGHT);
        const int fieldSpace = std::max(0, values.getWidth() - COMPACT_VALUE_GAP * 3);
        const std::array controls {&midSlider, &sideSlider, &widthSlider, &panSlider};
        std::array<int, controls.size()> fullNameWidths {};
        int fullNameSpace = 0;
        for (std::size_t index = 0; index < controls.size(); ++index) {
            fullNameWidths.at(index) = controls.at(index)->compactValueRequiredWidth(true);
            fullNameSpace += fullNameWidths.at(index);
        }
        // Full names share one band-wide mode and keep worst-case values clear without automation-driven flipping.
        const bool fullNames = fieldSpace >= fullNameSpace;
        for (std::size_t index = 0; index < controls.size(); ++index) {
            const int allocatedWidth = fullNames
                ? fullNameWidths.at(index) + (fieldSpace - fullNameSpace) * fullNameWidths.at(index) / fullNameSpace
                : fieldSpace * COMPACT_FIELD_WEIGHTS.at(index) / COMPACT_TOTAL_FIELD_WEIGHT;
            const int fieldWidth = index + 1 == controls.size() ? values.getWidth() : allocatedWidth;
            auto& slider = *controls.at(index);
            slider.setCompactValueFullNames(fullNames);
            slider.setBounds(values.removeFromLeft(fieldWidth));
            values.removeFromLeft(COMPACT_VALUE_GAP);
        }
        return;
    }
    auto area = getLocalBounds().reduced(MARGIN);
    auto header = area.removeFromTop(HEADER_ROW_HEIGHT).withTrimmedRight(headerDisclosureInset);
    linkButton.setBounds(header.removeFromRight(LINK_WIDTH));
    header.removeFromRight(SOLO_GAP);
    soloButton.setBounds(header.removeFromRight(HEADER_ROW_HEIGHT));
    const int nameWidth = headingLabelWidth(nameLabel);
    const bool inlineRange = !rangeOnSecondRow && canFitInlineRange();
    if (inlineRange) {
        nameLabel.setBounds(header.removeFromLeft(nameWidth));
        header.removeFromLeft(HEADER_TEXT_GAP);
        rangeLabel.setBounds(header.withTrimmedRight(HEADER_TEXT_GAP));
    } else {
        nameLabel.setBounds(header);
        rangeLabel.setBounds(area.removeFromTop(HEADER_ROW_HEIGHT));
    }
    const int spareHeight = area.getHeight() - SLIDER_ROWS * (SLIDER_LABEL_HEIGHT + SLIDER_HEIGHT);
    area.removeFromTop(std::clamp(spareHeight, 0, HEADER_SLIDER_GAP));

    const int rowHeight = area.getHeight() / SLIDER_ROWS;
    const std::array rows {
        std::pair {&midLabel, &midSlider},
        std::pair {&sideLabel, &sideSlider},
        std::pair {&widthLabel, &widthSlider},
        std::pair {&recoverLabel, &recoverSlider},
        std::pair {&panLabel, &panSlider},
    };
    static_assert(rows.size() == SLIDER_ROWS);
    for (const auto& [label, slider] : rows) {
        auto row = area.removeFromTop(rowHeight);
        label->setBounds(row.removeFromTop(SLIDER_LABEL_HEIGHT));
        slider->setBounds(row.removeFromTop(SLIDER_HEIGHT));
    }
}

/// Updates the message-thread range and its measured heading layout only when the crossover text changes.
/// Compact controls, active numeric drafts, and host gestures retain their presentation and ownership.
void BandStrip::setRangeText(const juce::String& text)
{
    if (rangeLabel.getText() == text) {
        return;
    }
    rangeLabel.setText(text, juce::dontSendNotification);
    if (!compact) {
        resized();
    }
}

/// Sets up a full-width horizontal slider with its value box on the right and its label above it.
void BandStrip::configureSlider(plugin_shared::ControlSlider& slider, juce::Label& label, const juce::String& text)
{
    slider.setName(text);
    slider.setTextBoxStyle(juce::Slider::TextBoxRight, false, TEXT_BOX_WIDTH, TEXT_BOX_HEIGHT);
    addAndMakeVisible(slider);
    label.setText(text, juce::dontSendNotification);
    label.setFont(plugin_shared::textFont(LABEL_FONT_HEIGHT));
    label.setJustificationType(juce::Justification::bottomLeft);
    label.setBorderSize({});
    addAndMakeVisible(label);
}

/// Gives the Solo button its headphone icon in the active theme's colours:
/// secondary text while off, the caution colour while soloed, and each emphasised under the pointer.
void BandStrip::updateSoloIcons()
{
    const auto strong = plugin_shared::themeColour(plugin_shared::ColourRole::textStrong);
    const auto soloed = plugin_shared::themeColour(plugin_shared::ColourRole::caution);
    const auto offIcon = headphoneIcon(plugin_shared::themeColour(plugin_shared::ColourRole::textSecondary));
    const auto offHoverIcon = headphoneIcon(strong);
    const auto onIcon = headphoneIcon(soloed);
    const auto onHoverIcon = headphoneIcon(soloed.interpolatedWith(strong, SOLO_HOVER_EMPHASIS));
    soloButton.setImages(
        offIcon.get(), offHoverIcon.get(), onIcon.get(), nullptr, onIcon.get(), onHoverIcon.get(), onHoverIcon.get()
    );
}
}  // namespace esgrove::image_control
