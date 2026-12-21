/// Implements MSControlEditor: the construction and bindings of its controls, their layout,
/// the band rows that follow the band count, the controls dimmed for mono layouts, Width at or above 1,
/// and the slope of linear-phase or single-band settings, the output meters, and the history shortcuts.

#include "MSControlEditor.h"

#include "MSControlProcessor.h"
#include "Parameters.h"
#include "shared/dsp/LinkwitzRileySplitter.h"
#include "shared/ParameterSupport.h"
#include "shared/state/ParameterHistory.h"
#include "shared/ui/ControlSlider.h"
#include "shared/ui/CorrelationMeter.h"
#include "shared/ui/DesktopOverlay.h"
#include "shared/ui/EditorScale.h"
#include "shared/ui/HistoryAttachments.h"
#include "shared/ui/MeterRange.h"
#include "shared/ui/PeakMeter.h"
#include "shared/ui/PluginLookAndFeel.h"
#include "shared/ui/ProcessingToolbar.h"
#include "shared/ui/RadioChoice.h"
#include "shared/ui/Theme.h"
#include "shared/ui/ThemePreference.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <limits>
#include <memory>
#include <utility>

namespace esgrove::ms_control
{
namespace
{
/// Space around the content and between its sections, in logical pixels.
constexpr int MARGIN {8};
/// Gap between controls in a row.
constexpr int CONTROL_GAP {12};
/// Small gap between related controls, such as Undo and Redo.
constexpr int TIGHT_GAP {4};
/// Height of a caption above a slider, which also holds the Pan law.
constexpr int CAPTION_HEIGHT {20};
/// Height of a slider with its value box.
constexpr int SLIDER_HEIGHT {24};
/// Height of a band row.
constexpr int BAND_ROW_HEIGHT {28};
/// Height of a radio choice row or a toggle button.
constexpr int CHOICE_HEIGHT {24};
/// Width of the product name in the header.
constexpr int TITLE_WIDTH {96};
/// Width of the Undo and Redo buttons.
constexpr int HISTORY_BUTTON_WIDTH {52};
/// Width of the Bypass and Settings buttons.
constexpr int BYPASS_WIDTH {72};
/// Width of the utility column with Swap, Invert L, and Invert R.
constexpr int UTILITY_WIDTH {88};
/// Width of a short caption before a choice, such as "Bands".
constexpr int CHOICE_CAPTION_WIDTH {52};
/// Width of the band count choice.
constexpr int BAND_COUNT_WIDTH {132};
/// Width of the Phase choice.
constexpr int PHASE_WIDTH {160};
/// Width of the Slope choice.
constexpr int SLOPE_WIDTH {184};
/// Width of the Listen choice.
constexpr int LISTEN_WIDTH {300};
/// Width of the measured width readout at the end of the meter row.
constexpr int WIDTH_READOUT_WIDTH {96};
/// Gap between the meters.
constexpr int METER_GAP {8};
/// Number of meters that share the meter row before the width readout.
constexpr int METER_COUNT {3};
/// Longest frame interval the meters advance by, so a stalled display does not jump their ballistics.
constexpr double MAX_FRAME_SECONDS {0.25};
/// Width of the caption of the Pan column before the Pan law choice.
constexpr int PAN_CAPTION_WIDTH {36};
/// Width of the band names in front of the band rows.
constexpr int BAND_NAME_WIDTH {64};
/// Width of the value box of a slider.
constexpr int TEXT_BOX_WIDTH {64};
/// Height of the value box of a slider.
constexpr int TEXT_BOX_HEIGHT {22};
/// Height of caption and product name text.
constexpr float CAPTION_FONT_HEIGHT {14.0F};
/// Height of the product name text.
constexpr float TITLE_FONT_HEIGHT {17.0F};
/// Number of slider columns in each of the two rows of main controls.
constexpr int MAIN_COLUMNS {3};
/// Number of slider columns in a band row: Mid, Side, Width, and the crossover above the band.
constexpr int BAND_COLUMNS {4};
/// Gap between the rows of main controls.
constexpr int MAIN_ROW_GAP {8};
/// Gap between the band rows.
constexpr int BAND_ROW_GAP {0};
/// Maximum length of a parameter name in a history description.
constexpr int HISTORY_NAME_LENGTH {128};
/// Band names for two bands, from the lowest band, with no third band.
constexpr std::array<const char*, MAX_BANDS> TWO_BAND_NAMES {"Low", "High", ""};
/// Band names for three bands, from the lowest band.
constexpr std::array<const char*, MAX_BANDS> THREE_BAND_NAMES {"Low", "Middle", "High"};
/// Themes in the order of the Settings menu items.
constexpr std::array THEME_CHOICES {plugin_shared::Theme::dark, plugin_shared::Theme::light};
/// Menu id of the first theme item, above every editor scale id.
constexpr int THEME_MENU_ID {100};

/// Configures a caption label in the caption font, left aligned without a border.
void configureCaption(juce::Label& label, const juce::String& text, juce::Component& parent)
{
    label.setText(text, juce::dontSendNotification);
    label.setFont(plugin_shared::textFont(CAPTION_FONT_HEIGHT));
    label.setJustificationType(juce::Justification::centredLeft);
    label.setBorderSize({});
    label.setInterceptsMouseClicks(false, false);
    parent.addAndMakeVisible(label);
}

/// Binds a slider to its parameter with its accessible title, tooltip, and value box.
/// The component id is the parameter id, so tests and accessibility tools find the control by its parameter.
void bindSlider(
    ParameterSlider& control,
    juce::Component& parent,
    MSControlProcessor& processor,
    const juce::String& parameterId,
    const juce::String& title,
    const juce::String& tooltip
)
{
    auto& slider = control.slider;
    slider.setComponentID(parameterId);
    slider.setName(title);
    slider.setTitle(title);
    slider.setTooltip(tooltip);
    slider.setTextBoxStyle(juce::Slider::TextBoxRight, false, TEXT_BOX_WIDTH, TEXT_BOX_HEIGHT);
    parent.addAndMakeVisible(slider);
    control.attachment = std::make_unique<plugin_shared::HistorySliderAttachment>(
        processor.getParameters(), parameterId, slider, processor.getHistory()
    );
}

/// Binds a captioned slider to its parameter, with the caption text as its accessible title.
void bindCaptionedSlider(
    CaptionedSlider& control,
    juce::Component& parent,
    MSControlProcessor& processor,
    const juce::String& parameterId,
    const juce::String& caption,
    const juce::String& tooltip
)
{
    configureCaption(control.caption, caption, parent);
    bindSlider(control.control, parent, processor, parameterId, caption, tooltip);
}

/// Binds a toggling text button to a switch parameter.
void bindToggle(
    ParameterToggle& control,
    juce::Component& parent,
    MSControlProcessor& processor,
    const juce::String& parameterId,
    const juce::String& text,
    const juce::String& title,
    const juce::String& tooltip
)
{
    auto& button = control.button;
    button.setButtonText(text);
    button.setComponentID(parameterId);
    button.setTitle(title);
    button.setTooltip(tooltip);
    button.setClickingTogglesState(true);
    button.setWantsKeyboardFocus(true);
    parent.addAndMakeVisible(button);
    control.attachment = std::make_unique<plugin_shared::HistoryButtonAttachment>(
        processor.getParameters(), parameterId, button, processor.getHistory()
    );
}

/// Binds a radio choice to a choice parameter.
void bindChoice(
    ParameterChoice& control,
    juce::Component& parent,
    MSControlProcessor& processor,
    const juce::String& parameterId,
    const juce::String& title,
    const juce::String& tooltip
)
{
    auto& choice = control.choice;
    choice.setComponentID(parameterId);
    choice.setTitle(title);
    choice.setTooltip(tooltip);
    parent.addAndMakeVisible(choice);
    control.attachment = std::make_unique<plugin_shared::HistoryChoiceAttachment>(
        processor.getParameters(), parameterId, choice, processor.getHistory()
    );
}

/// Dims a control that has no effect, without disabling it, so it stays editable for later use.
/// The dimmed property lets tests and tools read the state without pixels.
void setDimmed(juce::Component& component, const bool dimmed)
{
    const float alpha = dimmed ? DIMMED_ALPHA : 1.0F;
    if (!juce::exactlyEqual(component.getAlpha(), alpha)) {
        component.setAlpha(alpha);
    }
    component.getProperties().set(DIMMED_PROPERTY, dimmed);
}

/// Places a caption above a slider in one column.
void placeCaptioned(CaptionedSlider& control, juce::Rectangle<int> column)
{
    control.caption.setBounds(column.removeFromTop(CAPTION_HEIGHT));
    control.control.slider.setBounds(column.removeFromTop(SLIDER_HEIGHT));
}

/// Toggles a switch parameter in one balanced host gesture and one local history edit.
void toggleParameter(juce::RangedAudioParameter& parameter, plugin_shared::ParameterHistory& history)
{
    const auto generation = history.generation();
    history.beginEdit(parameter.getName(HISTORY_NAME_LENGTH));
    history.touch(parameter.paramID);
    parameter.beginChangeGesture();
    if (generation == history.generation()) {
        parameter.setValueNotifyingHost(parameter.getValue() >= 0.5F ? 0.0F : 1.0F);
    }
    parameter.endChangeGesture();
    if (generation == history.generation()) {
        history.endEdit();
    }
}
}  // namespace

/// Formats the measured Side to Mid width for the readout:
/// two decimals, "Side only" when only Side has power, and a dash when the output has no reading.
juce::String widthReadoutText(const float width)
{
    if (std::isnan(width)) {
        return "W -";
    }
    return std::isinf(width) ? juce::String("W Side only") : "W " + juce::String(width, 2);
}

/// Creates the radio buttons of the choice's options.
ParameterChoice::ParameterChoice(const juce::StringArray& options) : choice(options) {}

/// Builds and binds every control, then sizes the editor to the default content size.
MSControlEditor::MSControlEditor(MSControlProcessor& owner) :
    AudioProcessorEditor(owner),
    msControlProcessor(owner),
    editorState(owner.getEditorState()),
    toolbar(owner),
    midMeter("M", plugin_shared::ColourRole::accent, true),
    sideMeter("S", plugin_shared::ColourRole::side, true),
    tooltips(content, plugin_shared::OverlayPlacement::child),
    vblankAttachment(this, [this](const double timestampSeconds) { refreshFrame(timestampSeconds); })
{
    setLookAndFeel(&lookAndFeel);
    setTitle("MS Control");
    // Clicks on controls that take no keyboard focus focus the editor, so its shortcuts work.
    setWantsKeyboardFocus(true);
    content.setComponentID("content");
    content.setFocusContainerType(juce::Component::FocusContainerType::keyboardFocusContainer);
    addAndMakeVisible(content);
    configureControls();
    content.addChildComponent(tooltips);
    owner.setMeteringEnabled(true);
    setResizable(true, true);
    applyEditorState();
    applyMeterRange();
    editorState.addListener(this);
    refresh();
    themePreference->addListener(*this);
    themePreference->refresh();
}

/// Detaches the look and feel before the controls that use it are destroyed.
MSControlEditor::~MSControlEditor()
{
    themePreference->removeListener(*this);
    editorState.removeListener(this);
    msControlProcessor.setMeteringEnabled(false);
    setLookAndFeel(nullptr);
}

/// Returns the content component that holds every control, in logical pixels.
juce::Component& MSControlEditor::getContent() noexcept
{
    return content;
}

/// Returns the tooltip bubble, which the display refresh advances.
plugin_shared::TooltipOverlay& MSControlEditor::getTooltips() noexcept
{
    return tooltips;
}

/// Returns the Settings menu, with the editor scale choices and the themes, the current ones ticked.
/// The scale items take ids from 1, and the theme items follow from THEME_MENU_ID.
juce::PopupMenu MSControlEditor::settingsMenu() const
{
    juce::PopupMenu menu;
    menu.addSectionHeader("Editor scale");
    for (std::size_t choice = 0; choice < EDITOR_SCALES.size(); ++choice) {
        const int percent = EDITOR_SCALES.at(choice);
        menu.addItem(static_cast<int>(choice) + 1, juce::String(percent) + "%", true, percent == scalePercent);
    }
    menu.addSectionHeader("Theme");
    for (std::size_t choice = 0; choice < THEME_CHOICES.size(); ++choice) {
        const auto theme = THEME_CHOICES.at(choice);
        menu.addItem(
            THEME_MENU_ID + static_cast<int>(choice),
            theme == plugin_shared::Theme::dark ? "Dark" : "Light",
            true,
            theme == plugin_shared::activeTheme()
        );
    }
    return menu;
}

/// Returns the applied editor scale in percent.
int MSControlEditor::editorScale() const noexcept
{
    return scalePercent;
}

/// Returns the number of band rows the editor shows, which follows the band count parameter.
int MSControlEditor::shownBandCount() const noexcept
{
    return bandRowsShown;
}

/// Synchronizes the display with the processor once per frame:
/// the toolbar, the history buttons, the band rows, and the dimmed controls.
/// Tests call it directly instead of waiting for a display refresh.
void MSControlEditor::refresh()
{
    toolbar.refresh();
    updateHistoryButtons();
    updateBands();
    updateCrossoverText();
    updateDimming();
}

/// Returns the crossover frequencies the processor applies, its ordering of the requested parameter values.
std::array<float, CROSSOVER_COUNT> MSControlEditor::appliedCrossovers() const
{
    std::array<float, CROSSOVER_COUNT> requested {};
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        requested[crossover]
            = msControlProcessor.getParameters().getRawParameterValue(crossoverParameterId(crossover))->load();
    }
    return orderCrossovers(requested);
}

/// Updates the crossover sliders' text when the applied frequencies change,
/// because a change of one crossover can move the frequency the other one shows.
void MSControlEditor::updateCrossoverText()
{
    const auto applied = appliedCrossovers();
    if (std::ranges::equal(applied, shownCrossovers, juce::exactlyEqual<float>)) {
        return;
    }
    shownCrossovers = applied;
    for (auto& crossover : crossovers) {
        crossover.slider.updateText();
        crossover.slider.repaint();
    }
}

/// Feeds the output readings since the previous frame to the meters and the width readout.
/// Runs on the message thread once per display refresh with the seconds since the previous refresh.
void MSControlEditor::updateMeters(const double elapsedSeconds)
{
    const auto meters = msControlProcessor.takeOutputMeters();
    midMeter.push(meters.midPeak, elapsedSeconds);
    sideMeter.push(meters.sidePeak, elapsedSeconds);
    if (std::isnan(meters.stereo.correlation)) {
        correlationMeter.clearHistory();
    } else {
        correlationMeter.setCorrelation(meters.stereo.correlation, elapsedSeconds);
    }
    const auto text = widthReadoutText(meters.stereo.width);
    if (widthReadout.getText() != text) {
        widthReadout.setText(text, juce::dontSendNotification);
    }
}

/// Draws the editor in the active theme.
void MSControlEditor::applyTheme()
{
    lookAndFeel.applyTheme();
    plugin_shared::refreshTheme(*this);
}

/// Sets the editor scale in percent and stores it in the editor state, keeping the content size.
/// Values other than the scale choices select the default scale.
void MSControlEditor::setEditorScale(const int percent)
{
    editorState.setProperty(EDITOR_SCALE_PROPERTY, plugin_shared::validEditorScale(percent), nullptr);
}

/// Handles undo, redo, Bypass, and Settings shortcuts unless a text editor has the focus.
/// Undo is Command Z, redo is Command Shift Z or Command Y, Bypass is Command B, and Settings is Command comma.
bool MSControlEditor::keyPressed(const juce::KeyPress& key)
{
    const auto* focused = juce::Component::getCurrentlyFocusedComponent();
    if (dynamic_cast<const juce::TextEditor*>(focused) != nullptr) {
        return false;
    }
    const auto modifiers = key.getModifiers();
    if (!modifiers.isCommandDown() || modifiers.isAltDown()) {
        return false;
    }
    const auto letter = juce::CharacterFunctions::toLowerCase(static_cast<juce::juce_wchar>(key.getKeyCode()));
    if ((letter == 'z' && modifiers.isShiftDown()) || (letter == 'y' && !modifiers.isShiftDown())) {
        toolbar.redo();
        updateHistoryButtons();
        return true;
    }
    if (letter == 'z') {
        toolbar.undo();
        updateHistoryButtons();
        return true;
    }
    if (letter == 'b' && !modifiers.isShiftDown()) {
        toggleBypass();
        return true;
    }
    if (letter == ',' && !modifiers.isShiftDown()) {
        openSettings();
        return true;
    }
    return false;
}

/// Fills the background in the window colour of the active theme.
void MSControlEditor::paint(juce::Graphics& graphics)
{
    graphics.fillAll(juce::Colour(plugin_shared::activePalette().window));
}

/// Gives the content the whole editor at the editor scale, lays the controls out in it,
/// and stores the content size in the editor state, so the next editor opens at the same size.
void MSControlEditor::resized()
{
    const int contentWidth = plugin_shared::logicalEditorLength(getWidth(), scalePercent);
    const int contentHeight = plugin_shared::logicalEditorLength(getHeight(), scalePercent);
    content.setTransform(
        juce::AffineTransform::scale(static_cast<float>(plugin_shared::editorScaleFactor(scalePercent)))
    );
    content.setBounds(0, 0, contentWidth, contentHeight);
    layoutContent();
    if (!applyingEditorState) {
        const juce::ScopedValueSetter<bool> guard(applyingEditorState, true);
        editorState.setProperty(EDITOR_WIDTH_PROPERTY, contentWidth, nullptr);
        editorState.setProperty(EDITOR_HEIGHT_PROPERTY, contentHeight, nullptr);
    }
}

/// Shows the meter range of the editor state on both peak meters.
void MSControlEditor::applyMeterRange()
{
    const auto range = plugin_shared::meterRangeSetting(editorState);
    midMeter.setMeterRange(range);
    sideMeter.setMeterRange(range);
}

/// Applies the editor scale and the content size of the editor state.
/// The resize limits follow the scale, and saved sizes are clamped to the content limits.
void MSControlEditor::applyEditorState()
{
    const juce::ScopedValueSetter<bool> guard(applyingEditorState, true);
    scalePercent = plugin_shared::validEditorScale(
        static_cast<int>(editorState.getProperty(EDITOR_SCALE_PROPERTY, DEFAULT_EDITOR_SCALE))
    );
    const int contentWidth = std::clamp(
        static_cast<int>(editorState.getProperty(EDITOR_WIDTH_PROPERTY, EDITOR_DEFAULT_WIDTH)),
        EDITOR_MIN_WIDTH,
        EDITOR_MAX_WIDTH
    );
    const int contentHeight = std::clamp(
        static_cast<int>(editorState.getProperty(EDITOR_HEIGHT_PROPERTY, EDITOR_DEFAULT_HEIGHT)),
        EDITOR_MIN_HEIGHT,
        EDITOR_MAX_HEIGHT
    );
    const auto scaled = [this](const int length) { return plugin_shared::scaledEditorLength(length, scalePercent); };
    setResizeLimits(
        scaled(EDITOR_MIN_WIDTH), scaled(EDITOR_MIN_HEIGHT), scaled(EDITOR_MAX_WIDTH), scaled(EDITOR_MAX_HEIGHT)
    );
    setSize(scaled(contentWidth), scaled(contentHeight));
    resized();
}

/// Opens the Settings menu below its button and applies the chosen editor scale or theme.
/// The theme goes to the shared preference, which tells every editor, this one included.
void MSControlEditor::openSettings()
{
    const juce::Component::SafePointer<MSControlEditor> safeThis(this);
    settingsMenu().showMenuAsync(
        juce::PopupMenu::Options().withTargetComponent(settingsButton), [safeThis](const int result) {
            if (safeThis == nullptr || result <= 0) {
                return;
            }
            if (std::cmp_less_equal(result, EDITOR_SCALES.size())) {
                safeThis->setEditorScale(EDITOR_SCALES.at(static_cast<std::size_t>(result - 1)));
            } else if (
                const int theme = result - THEME_MENU_ID; theme >= 0 && std::cmp_less(theme, THEME_CHOICES.size())
            ) {
                const auto written
                    = safeThis->themePreference->select(THEME_CHOICES.at(static_cast<std::size_t>(theme)));
                juce::ignoreUnused(written);
            }
        }
    );
}

/// Returns the band count of the parameter, from 1 to MAX_BANDS.
int MSControlEditor::parameterBandCount() const
{
    const auto* value = msControlProcessor.getParameters().getRawParameterValue(BAND_COUNT_ID);
    return std::clamp(static_cast<int>(std::lround(value->load())) + 1, 1, static_cast<int>(MAX_BANDS));
}

/// Creates, names, and binds every control and adds it to the content.
void MSControlEditor::configureControls()
{
    auto& owner = msControlProcessor;
    titleLabel.setText("MS Control", juce::dontSendNotification);
    titleLabel.setFont(plugin_shared::semiboldTextFont(TITLE_FONT_HEIGHT));
    titleLabel.setJustificationType(juce::Justification::centredLeft);
    titleLabel.setBorderSize({});
    content.addAndMakeVisible(titleLabel);
    undoButton.setComponentID("undo");
    undoButton.setTitle("Undo processing edit");
    undoButton.onClick = [this] {
        toolbar.undo();
        updateHistoryButtons();
    };
    redoButton.setComponentID("redo");
    redoButton.setTitle("Redo processing edit");
    redoButton.onClick = [this] {
        toolbar.redo();
        updateHistoryButtons();
    };
    undoButton.setWantsKeyboardFocus(true);
    redoButton.setWantsKeyboardFocus(true);
    content.addAndMakeVisible(undoButton);
    content.addAndMakeVisible(redoButton);
    content.addAndMakeVisible(toolbar);
    settingsButton.setComponentID("settings");
    settingsButton.setTitle("Settings");
    settingsButton.setTooltip("Editor scale");
    settingsButton.setWantsKeyboardFocus(true);
    settingsButton.onClick = [this] { openSettings(); };
    content.addAndMakeVisible(settingsButton);
    bindToggle(
        bypass,
        content,
        owner,
        BYPASS_ID,
        "Bypass",
        "Bypass",
        "Passes the input through unchanged, with a short crossfade"
    );
    plugin_shared::setThemedColour(bypass.button, juce::TextButton::buttonOnColourId, plugin_shared::ColourRole::alert);

    bindCaptionedSlider(mid, content, owner, MID_ID, "Mid", "Level of the Mid, before Width. Double-click to reset");
    bindCaptionedSlider(
        side,
        content,
        owner,
        SIDE_ID,
        "Side",
        "Level of the Side, before Width. Off makes the output mono. Double-click to reset"
    );
    bindCaptionedSlider(
        width,
        content,
        owner,
        WIDTH_ID,
        "Width",
        "Side multiplier: 0 is mono, 1 is unchanged, and 2 doubles Side. Double-click to reset"
    );
    bindCaptionedSlider(
        recover,
        content,
        owner,
        RECOVER_ID,
        "Recover",
        "Below Width 1, adds a 90 degree rotated share of the removed Side to Mid, keeping its energy"
    );
    bindCaptionedSlider(
        pan,
        content,
        owner,
        PAN_ID,
        "Pan",
        "Moves the image left or right, after Width and Recover. Double-click to centre"
    );
    bindCaptionedSlider(output, content, owner, OUTPUT_GAIN_ID, "Output", "Output level. Double-click to reset");
    bindChoice(
        panLaw,
        content,
        owner,
        PAN_LAW_ID,
        "Pan law",
        "Transfer moves signal into the receiving channel. Balance only attenuates the other channel"
    );
    bindToggle(
        swap, content, owner, SWAP_ID, "Swap L/R", "Swap L/R", "Swaps the input channels before the other processing"
    );
    bindToggle(
        invertLeft,
        content,
        owner,
        INVERT_LEFT_ID,
        "Invert L",
        "Invert left polarity",
        "Inverts the polarity of the left input"
    );
    bindToggle(
        invertRight,
        content,
        owner,
        INVERT_RIGHT_ID,
        "Invert R",
        "Invert right polarity",
        "Inverts the polarity of the right input"
    );

    configureCaption(bandsCaption, "Bands", content);
    bindChoice(
        bandCount,
        content,
        owner,
        BAND_COUNT_ID,
        "Bands",
        "Splits Mid and Side into bands with their own trims, using the crossovers of the chosen Phase"
    );
    configureCaption(phaseCaption, "Phase", content);
    bindChoice(
        phase,
        content,
        owner,
        PHASE_ID,
        "Crossover phase",
        "Linear-phase crossovers keep every band in phase with a latency of about 90 ms. "
        "Minimum-phase crossovers have no latency and shift the phase around each crossover"
    );
    configureCaption(slopeCaption, "Slope", content);
    bindChoice(
        slope,
        content,
        owner,
        SLOPE_ID,
        "Crossover slope",
        "Slope of the minimum-phase crossovers. Linear-phase crossovers always use one octave"
    );
    constexpr std::array<const char*, 4> columnCaptions {"Mid", "Side", "Width", "Crossover"};
    for (std::size_t column = 0; column < bandColumnCaptions.size(); ++column) {
        configureCaption(bandColumnCaptions.at(column), columnCaptions.at(column), content);
    }
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        auto& row = bandRows.at(band);
        const auto prefix = "Band " + juce::String(band + 1) + " ";
        configureCaption(row.name, prefix.trimEnd(), content);
        bindSlider(
            row.mid,
            content,
            owner,
            bandMidParameterId(band),
            prefix + "Mid",
            "Mid trim of this band, on top of the global Mid. Double-click to reset"
        );
        bindSlider(
            row.side,
            content,
            owner,
            bandSideParameterId(band),
            prefix + "Side",
            "Side trim of this band, on top of the global Side. Double-click to reset"
        );
        bindSlider(
            row.width,
            content,
            owner,
            bandWidthParameterId(band),
            prefix + "Width",
            "Width of this band, multiplying the global Width. Double-click to reset"
        );
    }
    constexpr std::array<const char*, CROSSOVER_COUNT> crossoverTitles {"Low crossover", "High crossover"};
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        bindSlider(
            crossovers.at(crossover),
            content,
            owner,
            crossoverParameterId(crossover),
            crossoverTitles.at(crossover),
            "Frequency between this band and the one above it. Double-click to reset"
        );
        // The text shows the frequency the processor applies after ordering, which the other crossover can move.
        const auto& parameter = *owner.getParameters().getParameter(crossoverParameterId(crossover));
        crossovers.at(crossover).slider.textFromValueFunction = [this, &parameter, crossover](double) {
            return parameter.getText(parameter.convertTo0to1(appliedCrossovers().at(crossover)), 0);
        };
    }

    midMeter.setComponentID("mid-meter");
    midMeter.setTitle("Output Mid peak");
    sideMeter.setComponentID("side-meter");
    sideMeter.setTitle("Output Side peak");
    correlationMeter.setComponentID("correlation-meter");
    widthReadout.setComponentID("width-readout");
    widthReadout.setTitle("Output width");
    widthReadout.setTooltip("Measured Side to Mid level ratio of the output");
    widthReadout.setFont(plugin_shared::monoFont(CAPTION_FONT_HEIGHT));
    widthReadout.setJustificationType(juce::Justification::centredRight);
    widthReadout.setBorderSize({});
    widthReadout.setText(widthReadoutText(std::numeric_limits<float>::quiet_NaN()), juce::dontSendNotification);
    for (juce::Component* meter :
         std::array<juce::Component*, 4> {&midMeter, &sideMeter, &correlationMeter, &widthReadout})
    {
        content.addAndMakeVisible(meter);
    }

    configureCaption(listenCaption, "Listen", content);
    bindChoice(
        listen,
        content,
        owner,
        LISTEN_ID,
        "Listen",
        "Stereo plays the output. Mid checks mono compatibility, Side solos the stereo content, "
        "and Delta plays only what the processing changes"
    );
}

/// Lays out the band count with the crossover Phase and Slope, the column captions, and one row per shown band,
/// with the crossover at the top of each band but the highest.
void MSControlEditor::layoutBands(juce::Rectangle<int> area)
{
    auto header = area.removeFromTop(CHOICE_HEIGHT);
    bandsCaption.setBounds(header.removeFromLeft(CHOICE_CAPTION_WIDTH));
    bandCount.choice.setBounds(header.removeFromLeft(BAND_COUNT_WIDTH));
    header.removeFromLeft(CONTROL_GAP);
    phaseCaption.setBounds(header.removeFromLeft(CHOICE_CAPTION_WIDTH));
    phase.choice.setBounds(header.removeFromLeft(PHASE_WIDTH));
    header.removeFromLeft(CONTROL_GAP);
    slopeCaption.setBounds(header.removeFromLeft(CHOICE_CAPTION_WIDTH));
    slope.choice.setBounds(header.removeFromLeft(SLOPE_WIDTH));
    area.removeFromTop(TIGHT_GAP);

    const int shown = bandRowsShown;
    const bool banded = shown > 1;
    auto captions = area.removeFromTop(CAPTION_HEIGHT);
    captions.removeFromLeft(BAND_NAME_WIDTH + CONTROL_GAP);
    const int columnWidth = (captions.getWidth() - CONTROL_GAP * (BAND_COLUMNS - 1)) / BAND_COLUMNS;
    for (auto& caption : bandColumnCaptions) {
        caption.setBounds(captions.removeFromLeft(columnWidth));
        captions.removeFromLeft(CONTROL_GAP);
        caption.setVisible(banded);
    }

    const auto& names = std::cmp_equal(shown, MAX_BANDS) ? THREE_BAND_NAMES : TWO_BAND_NAMES;
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        auto& row = bandRows.at(band);
        const bool visible = std::cmp_less(band, shown) && banded;
        auto line = area.removeFromTop(BAND_ROW_HEIGHT).withSizeKeepingCentre(area.getWidth(), SLIDER_HEIGHT);
        area.removeFromTop(BAND_ROW_GAP);
        row.name.setText(names.at(band), juce::dontSendNotification);
        row.name.setBounds(line.removeFromLeft(BAND_NAME_WIDTH));
        line.removeFromLeft(CONTROL_GAP);
        for (auto* trim : {&row.mid.slider, &row.side.slider, &row.width.slider}) {
            trim->setBounds(line.removeFromLeft(columnWidth));
            line.removeFromLeft(CONTROL_GAP);
            trim->setVisible(visible);
        }
        row.name.setVisible(visible);
        if (band < CROSSOVER_COUNT) {
            auto& crossover = crossovers.at(band).slider;
            crossover.setBounds(line.removeFromLeft(columnWidth));
            crossover.setVisible(std::cmp_less(band, shown - 1));
        }
    }
}

/// Lays the content out from the top: the header, the main controls, the bands, and the Listen row at the bottom.
void MSControlEditor::layoutContent()
{
    auto area = content.getLocalBounds().reduced(MARGIN);
    layoutHeader(area.removeFromTop(plugin_shared::PROCESSING_TOOLBAR_HEIGHT));
    area.removeFromTop(MARGIN);
    layoutFooter(area.removeFromBottom(CHOICE_HEIGHT));
    area.removeFromBottom(CONTROL_GAP);
    layoutMainControls(area.removeFromTop(2 * (CAPTION_HEIGHT + SLIDER_HEIGHT) + MAIN_ROW_GAP));
    area.removeFromTop(CONTROL_GAP);
    layoutBands(area);
}

/// Lays out the bottom row: the Listen choice, the Mid and Side peak meters, the correlation meter,
/// and the width readout at the end. The meters share the width after the Listen choice.
void MSControlEditor::layoutFooter(juce::Rectangle<int> area)
{
    listenCaption.setBounds(area.removeFromLeft(CHOICE_CAPTION_WIDTH));
    listen.choice.setBounds(area.removeFromLeft(LISTEN_WIDTH));
    area.removeFromLeft(CONTROL_GAP);
    widthReadout.setBounds(area.removeFromRight(WIDTH_READOUT_WIDTH));
    area.removeFromRight(METER_GAP);
    const int meterWidth = (area.getWidth() - METER_GAP * (METER_COUNT - 1)) / METER_COUNT;
    for (juce::Component* meter : std::array<juce::Component*, METER_COUNT> {&midMeter, &sideMeter, &correlationMeter})
    {
        meter->setBounds(area.removeFromLeft(meterWidth));
        area.removeFromLeft(METER_GAP);
    }
}

/// Lays out the header: the product name, Undo and Redo, the A/B and preset toolbar, and Bypass at the end.
/// The toolbar takes the remaining width within its inline limits.
void MSControlEditor::layoutHeader(juce::Rectangle<int> area)
{
    titleLabel.setBounds(area.removeFromLeft(TITLE_WIDTH));
    const auto buttonArea
        = [](juce::Rectangle<int> slot) { return slot.withSizeKeepingCentre(slot.getWidth(), CHOICE_HEIGHT); };
    undoButton.setBounds(buttonArea(area.removeFromLeft(HISTORY_BUTTON_WIDTH)));
    area.removeFromLeft(TIGHT_GAP);
    redoButton.setBounds(buttonArea(area.removeFromLeft(HISTORY_BUTTON_WIDTH)));
    area.removeFromLeft(CONTROL_GAP);
    bypass.button.setBounds(buttonArea(area.removeFromRight(BYPASS_WIDTH)));
    area.removeFromRight(TIGHT_GAP);
    settingsButton.setBounds(buttonArea(area.removeFromRight(BYPASS_WIDTH)));
    area.removeFromRight(CONTROL_GAP);
    const int toolbarWidth = std::min(area.getWidth(), plugin_shared::PROCESSING_TOOLBAR_MAX_WIDTH);
    toolbar.setBounds(area.removeFromLeft(toolbarWidth));
}

/// Lays out the main controls in two rows of three columns, Mid, Side, and Width above Output, Pan, and Recover,
/// so Recover sits beneath Width, with the utility switches in a column at the right.
void MSControlEditor::layoutMainControls(juce::Rectangle<int> area)
{
    auto utility = area.removeFromRight(UTILITY_WIDTH);
    area.removeFromRight(CONTROL_GAP);
    for (auto* toggle : {&swap.button, &invertLeft.button, &invertRight.button}) {
        toggle->setBounds(utility.removeFromTop(CHOICE_HEIGHT));
        utility.removeFromTop(TIGHT_GAP);
    }
    const int columnWidth = (area.getWidth() - CONTROL_GAP * (MAIN_COLUMNS - 1)) / MAIN_COLUMNS;
    const auto layoutRow
        = [columnWidth](juce::Rectangle<int> row, const std::array<CaptionedSlider*, MAIN_COLUMNS>& controls) {
              for (auto* control : controls) {
                  placeCaptioned(*control, row.removeFromLeft(columnWidth));
                  row.removeFromLeft(CONTROL_GAP);
              }
          };
    layoutRow(area.removeFromTop(CAPTION_HEIGHT + SLIDER_HEIGHT), {&mid, &side, &width});
    area.removeFromTop(MAIN_ROW_GAP);
    layoutRow(area.removeFromTop(CAPTION_HEIGHT + SLIDER_HEIGHT), {&output, &pan, &recover});
    auto panCaption = pan.caption.getBounds();
    pan.caption.setBounds(panCaption.removeFromLeft(PAN_CAPTION_WIDTH));
    panLaw.choice.setBounds(panCaption);
}

/// Refreshes the controls and advances the meters and the tooltip bubble by the time since the previous frame.
/// The first frame and long stalls advance them by at most MAX_FRAME_SECONDS.
void MSControlEditor::refreshFrame(const double timestampSeconds)
{
    const double elapsed = previousFrameSeconds > 0.0
        ? std::clamp(timestampSeconds - previousFrameSeconds, 0.0, MAX_FRAME_SECONDS)
        : 0.0;
    previousFrameSeconds = timestampSeconds;
    refresh();
    updateMeters(elapsed);
    tooltips.advance(elapsed);
}

/// Toggles Bypass as one local edit, as the Bypass button does.
void MSControlEditor::toggleBypass()
{
    auto& parameter = *msControlProcessor.getParameters().getParameter(BYPASS_ID);
    toggleParameter(parameter, msControlProcessor.getHistory());
}

/// Shows one band row per band and the crossovers between them when the band count changes.
/// With one band, the trims are hidden, because they have no effect.
void MSControlEditor::updateBands()
{
    const int count = parameterBandCount();
    if (count == bandRowsShown) {
        return;
    }
    bandRowsShown = count;
    layoutContent();
}

/// Dims the controls that have no effect in the current bus layout or settings.
/// Mono to mono keeps only Mid, the band Mid trims, Output, and Invert L, which inverts the channel.
/// Mono to stereo copies the input into both channels, so Swap has no effect.
/// With both or neither channel inverted the signal has no Side, so Side, Width, Recover,
/// and the band Side and Width trims have no effect.
/// With one channel inverted it has no Mid, so Mid and the band Mid trims have no effect instead.
/// Recover also has no effect while every shown band's Width, the global Width times its trim, is at or above 1.
/// Slope only shapes the minimum-phase crossovers, so it has no effect in linear-phase mode or with one band.
void MSControlEditor::updateDimming()
{
    const bool monoInput = msControlProcessor.getMainBusNumInputChannels() == 1;
    const bool monoOutput = msControlProcessor.getMainBusNumOutputChannels() == 1;
    const auto& parameters = msControlProcessor.getParameters();
    const bool oneInverted = (parameters.getRawParameterValue(INVERT_LEFT_ID)->load() >= 0.5F)
        != (parameters.getRawParameterValue(INVERT_RIGHT_ID)->load() >= 0.5F);
    const bool noSide = monoInput && (monoOutput || !oneInverted);
    const bool noMid = monoInput && !monoOutput && oneInverted;
    const float globalWidth = parameters.getRawParameterValue(WIDTH_ID)->load();
    const int count = parameterBandCount();
    bool recoveryPossible = false;
    for (std::size_t band = 0; std::cmp_less(band, count); ++band) {
        const float trim = count > 1 ? parameters.getRawParameterValue(bandWidthParameterId(band))->load() : 1.0F;
        recoveryPossible = recoveryPossible || globalWidth * trim < 1.0F;
    }
    for (juce::Component* control :
         std::array<juce::Component*, 4> {
             &side.caption,
             &side.control.slider,
             &width.caption,
             &width.control.slider,
         })
    {
        setDimmed(*control, noSide);
    }
    setDimmed(swap.button, monoInput);
    setDimmed(mid.caption, noMid);
    setDimmed(mid.control.slider, noMid);
    setDimmed(recover.control.slider, noSide || !recoveryPossible);
    setDimmed(recover.caption, noSide || !recoveryPossible);
    const bool slopeAudible = count > 1
        && plugin_shared::phaseModeFromValue(parameters.getRawParameterValue(PHASE_ID)->load())
            == plugin_shared::PhaseMode::minimum;
    setDimmed(slope.choice, !slopeAudible);
    setDimmed(slopeCaption, !slopeAudible);
    for (auto& row : bandRows) {
        setDimmed(row.mid.slider, noMid);
        setDimmed(row.side.slider, noSide);
        setDimmed(row.width.slider, noSide);
    }
    for (juce::Component* control :
         std::array<juce::Component*, 7> {
             &pan.control.slider,
             &pan.caption,
             &panLaw.choice,
             &invertRight.button,
             &sideMeter,
             &correlationMeter,
             &widthReadout,
         })
    {
        setDimmed(*control, monoOutput);
    }
}

/// Applies an editor scale, size, or meter range from the Settings menu, a host restore,
/// or another editor of the same instance.
void MSControlEditor::valueTreePropertyChanged(juce::ValueTree& tree, const juce::Identifier& property)
{
    if (applyingEditorState || tree != editorState) {
        return;
    }
    if (property == juce::Identifier(EDITOR_SCALE_PROPERTY) || property == juce::Identifier(EDITOR_WIDTH_PROPERTY)
        || property == juce::Identifier(EDITOR_HEIGHT_PROPERTY))
    {
        applyEditorState();
    } else if (
        property == juce::Identifier(plugin_shared::METER_MAX_DB_PROPERTY)
        || property == juce::Identifier(plugin_shared::METER_MIN_DB_PROPERTY)
    )
    {
        applyMeterRange();
    }
}

/// Applies the theme another editor of this plugin chose, or the one read from the shared preference file.
void MSControlEditor::themeChanged()
{
    applyTheme();
}

/// Keeps the availability and tooltips of Undo and Redo in step with the processor-owned history.
void MSControlEditor::updateHistoryButtons()
{
    const auto& history = msControlProcessor.getHistory();
    const bool canUndo = history.canUndo() && !history.isEditing();
    const bool canRedo = history.canRedo() && !history.isEditing();
    if (undoButton.isEnabled() != canUndo) {
        undoButton.setEnabled(canUndo);
        undoButton.setTooltip(canUndo ? "Undo " + history.undoDescription() : "No processing edit to undo");
    }
    if (redoButton.isEnabled() != canRedo) {
        redoButton.setEnabled(canRedo);
        redoButton.setTooltip(canRedo ? "Redo " + history.redoDescription() : "No processing edit to redo");
    }
}
}  // namespace esgrove::ms_control
