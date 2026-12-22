/// Implements MSControlEditor: the construction and bindings of its controls, the display refresh,
/// the band rows that follow the band count, the controls dimmed for mono layouts and Width at or above 1,
/// the output meters, the Settings callout, and the keyboard shortcuts.
/// MSControlEditorLayout.cpp lays the controls out, and MSControlEditorMenus.cpp gives them their context menus.

#include "MSControlEditor.h"

#include "MSControlProcessor.h"
#include "Parameters.h"
#include "SettingsPanel.h"
#include "shared/dsp/LinkwitzRileySplitter.h"
#include "shared/ParameterSupport.h"
#include "shared/state/ParameterHistory.h"
#include "shared/ui/ContextMenu.h"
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
#include "shared/ui/SettingsControls.h"
#include "shared/ui/SoloButton.h"
#include "shared/ui/Theme.h"
#include "shared/ui/ThemePreference.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <functional>
#include <limits>
#include <memory>
#include <optional>
#include <span>
#include <utility>

namespace esgrove::ms_control
{
namespace
{
/// Longest frame interval the meters advance by, so a stalled display does not jump their ballistics.
constexpr double MAX_FRAME_SECONDS {0.25};
/// Width of the value box of a slider.
constexpr int TEXT_BOX_WIDTH {64};
/// Height of the value box of a slider.
constexpr int TEXT_BOX_HEIGHT {22};
/// Height of caption text.
constexpr float CAPTION_FONT_HEIGHT {13.0F};
/// Height of the title text of a card.
constexpr float CARD_TITLE_FONT_HEIGHT {14.0F};
/// Height of the product name text.
constexpr float TITLE_FONT_HEIGHT {18.0F};
/// Height of the measured width text.
constexpr float READOUT_FONT_HEIGHT {14.0F};
/// Maximum length of a parameter name in a history description.
constexpr int HISTORY_NAME_LENGTH {128};
/// Names of the Pan laws in the order of the parameter's choices, as Settings shows them.
constexpr std::array<const char*, PAN_LAW_COUNT> PAN_LAW_NAMES {"Transfer", "Balance"};
/// Titles of the cards with the main controls, in the order of the layout.
constexpr std::array<const char*, MAIN_CARD_COUNT> MAIN_CARD_TITLES {"Input", "Levels", "Image", "Output"};
/// Component ids of the titles of the cards with the main controls.
constexpr std::array<const char*, MAIN_CARD_COUNT> MAIN_CARD_TITLE_IDS {
    "input-title",
    "levels-title",
    "image-title",
    "output-title",
};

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

/// Configures the title of a card, in the semibold font and the strong text colour of the active theme.
void configureCardTitle(
    juce::Label& label,
    const juce::String& text,
    const juce::String& componentId,
    juce::Component& parent
)
{
    configureCaption(label, text, parent);
    label.setComponentID(componentId);
    label.setFont(plugin_shared::semiboldTextFont(CARD_TITLE_FONT_HEIGHT));
    plugin_shared::setThemedColour(label, juce::Label::textColourId, plugin_shared::ColourRole::textStrong);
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

/// Names a header icon button for assistive technology, since it shows no text, and makes it a tab stop.
void identifyIconButton(juce::DrawableButton& button, const juce::String& componentId, const juce::String& title)
{
    button.setComponentID(componentId);
    button.setTitle(title);
    button.setDescription(title);
    button.setWantsKeyboardFocus(true);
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
        return "-";
    }
    return std::isinf(width) ? juce::String("Side only") : juce::String(width, 2);
}

/// Creates the radio buttons of the choice's options in the given style.
ParameterChoice::ParameterChoice(const juce::StringArray& options, const plugin_shared::RadioStyle style) :
    choice(options, style)
{}

/// Builds and binds every control, then sizes the editor to the content size of the editor state.
/// The presenter shows the context menus.
MSControlEditor::MSControlEditor(MSControlProcessor& owner, plugin_shared::ContextMenuPresenter menuPresenter) :
    AudioProcessorEditor(owner),
    msControlProcessor(owner),
    editorState(owner.getEditorState()),
    toolbar(owner),
    midMeter("M", plugin_shared::ColourRole::accent, true),
    sideMeter("S", plugin_shared::ColourRole::side, true),
    tooltips(content, plugin_shared::OverlayPlacement::child),
    contextMenus(
        *this,
        content,
        owner,
        // The menu item only opens Settings, so it keeps open ones, which openSettings would close.
        [this] {
            if (settingsCallout == nullptr) {
                openSettings();
            }
        },
        std::move(menuPresenter)
    ),
    bandRowsShown(parameterBandCount()),
    vblankAttachment(this, [this](const double timestampSeconds) { refreshFrame(timestampSeconds); })
{
    setLookAndFeel(&lookAndFeel);
    setTitle("MS Control");
    // Clicks on controls that take no keyboard focus focus the editor, so its shortcuts work.
    setWantsKeyboardFocus(true);
    content.setComponentID("content");
    content.setFocusContainerType(juce::Component::FocusContainerType::keyboardFocusContainer);
    addAndMakeVisible(content);
    configureHeader();
    configureMainControls();
    configureBands();
    configureMeters();
    configureContextMenus();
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

/// Closes Settings, then detaches the look and feel before the controls that use it are destroyed.
MSControlEditor::~MSControlEditor()
{
    settingsCallout.reset();
    settingsPanel.reset();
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

/// Returns the router of the context menus, which listens on the content.
plugin_shared::ContextMenuRouter& MSControlEditor::getContextMenus() noexcept
{
    return contextMenus;
}

/// Returns the tooltip bubble, which the display refresh advances.
plugin_shared::TooltipOverlay& MSControlEditor::getTooltips() noexcept
{
    return tooltips;
}

/// Returns the open Settings, or nothing while they are closed.
/// The editor owns the panel, which stays valid until Settings close.
plugin_shared::OptionalRef<SettingsPanel> MSControlEditor::getSettingsPanel() const noexcept
{
    if (settingsPanel == nullptr) {
        return std::nullopt;
    }
    return std::ref(*settingsPanel);
}

/// Returns the bounds of the cards in the content, from the Input card to the Meters card.
std::span<const juce::Rectangle<int>> MSControlEditor::getCards() const noexcept
{
    return content.getCards();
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

/// Draws the editor, its header and Solo icons, and its open Settings in the active theme.
void MSControlEditor::applyTheme()
{
    lookAndFeel.applyTheme();
    plugin_shared::configureSettingsButton(settingsButton);
    plugin_shared::setHistoryButtonImages(undoButton, redoButton);
    for (auto& row : bandRows) {
        plugin_shared::setSoloButtonImages(row.solo);
    }
    plugin_shared::refreshTheme(*this);
}

/// Opens Settings in a callout below the gear, or closes them when they are open.
/// The callout is a child of the content, so it scales with the editor and closes with it.
/// Closing returns the keyboard focus to the gear unless a click outside has focused another control.
void MSControlEditor::openSettings()
{
    if (settingsCallout != nullptr) {
        settingsCallout->dismiss();
        return;
    }
    settingsPanel = std::make_unique<SettingsPanel>(
        msControlProcessor.getParameters(), msControlProcessor.getHistory(), editorState
    );
    settingsCallout = std::make_unique<plugin_shared::SettingsCallout>(
        *settingsPanel, settingsButton, content, plugin_shared::OverlayPlacement::child, "settings-callout"
    );
    updateDimming();
    updateSettingsBounds();
    const juce::Component::SafePointer<MSControlEditor> safeThis(this);
    const juce::Component::SafePointer<juce::CallOutBox> safeCallout(settingsCallout.get());
    settingsCallout->enterModalState(true, juce::ModalCallbackFunction::create([safeThis, safeCallout](int) {
                                         if (safeThis == nullptr || safeCallout == nullptr
                                             || safeThis->settingsCallout.get() != safeCallout.getComponent())
                                         {
                                             return;
                                         }
                                         const auto* focused = juce::Component::getCurrentlyFocusedComponent();
                                         const bool restoreFocus = focused == nullptr
                                             || focused == safeCallout.getComponent()
                                             || safeCallout->isParentOf(focused) || focused == safeThis.getComponent();
                                         safeThis->settingsCallout.reset();
                                         safeThis->settingsPanel.reset();
                                         if (restoreFocus && safeThis->isShowing()) {
                                             safeThis->settingsButton.grabKeyboardFocus();
                                         }
                                     }));
}

/// Synchronizes the display with the processor once per frame:
/// the toolbar, the history buttons, the Listen controls, the band rows, the Pan tooltip, and the dimmed controls.
/// Tests call it directly instead of waiting for a display refresh.
void MSControlEditor::refresh()
{
    toolbar.refresh();
    updateHistoryButtons();
    updateListen();
    updateBands();
    updateCrossoverText();
    updatePanTooltip();
    updateDimming();
}

/// Sets the editor scale in percent and stores it in the editor state, keeping the content size.
/// Values other than the scale choices select the default scale.
void MSControlEditor::setEditorScale(const int percent)
{
    editorState.setProperty(EDITOR_SCALE_PROPERTY, plugin_shared::validEditorScale(percent), nullptr);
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

/// Handles the context menu key and the undo, redo, Bypass, Delta, and Settings shortcuts,
/// unless a text editor has the focus.
/// Shift+F10 opens the menu of the focused control.
/// Undo is Command Z, redo is Command Shift Z or Command Y, Bypass is Command B, Delta is Command D,
/// and Settings is Command comma.
bool MSControlEditor::keyPressed(const juce::KeyPress& key)
{
    auto* focused = juce::Component::getCurrentlyFocusedComponent();
    if (dynamic_cast<const juce::TextEditor*>(focused) != nullptr) {
        return false;
    }
    if (contextMenus.keyPressed(key, focused)) {
        return true;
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
    if (letter == 'd' && !modifiers.isShiftDown()) {
        toggleDelta();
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

/// Returns the band count of the parameter, from MIN_BANDS to MAX_BANDS. Its choices count from MIN_BANDS.
int MSControlEditor::parameterBandCount() const
{
    const auto* value = msControlProcessor.getParameters().getRawParameterValue(BAND_COUNT_ID);
    return std::clamp(
        static_cast<int>(std::lround(value->load())) + static_cast<int>(MIN_BANDS),
        static_cast<int>(MIN_BANDS),
        static_cast<int>(MAX_BANDS)
    );
}

/// Creates the controls of the Bands card: its backdrop, title, band count, and column captions,
/// the Solo button and the trims of every band, and the crossovers between them.
void MSControlEditor::configureBands()
{
    auto& owner = msControlProcessor;
    // Added before the controls of the card, so it stays behind them.
    bandsBackdrop.setComponentID("bands-card");
    bandsBackdrop.setAccessible(false);
    content.addAndMakeVisible(bandsBackdrop);
    configureCardTitle(bandsTitle, "Bands", "bands-title", content);
    bindChoice(
        bandCount,
        content,
        owner,
        BAND_COUNT_ID,
        "Bands",
        "Number of bands that split Mid and Side for their own trims, "
        "using the crossover Phase and Slope of Settings. Bands at neutral leave the signal untouched"
    );
    constexpr std::array<const char*, 4> columnCaptions {"Mid", "Side", "Width", "Crossover"};
    for (std::size_t column = 0; column < bandColumnCaptions.size(); ++column) {
        configureCaption(bandColumnCaptions.at(column), columnCaptions.at(column), content);
    }
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        auto& row = bandRows.at(band);
        const auto prefix = "Band " + juce::String(band + 1) + " ";
        configureCaption(row.name, prefix.trimEnd(), content);
        plugin_shared::configureSoloButton(row.solo);
        identifyIconButton(row.solo, bandSoloParameterId(band), prefix + "Solo");
        row.solo.setTooltip(
            "Solo: listen to this band only. Solo several bands to hear them together. "
            "With Delta, only what the processing changes in them"
        );
        content.addAndMakeVisible(row.solo);
        row.soloAttachment = std::make_unique<plugin_shared::HistoryButtonAttachment>(
            owner.getParameters(), bandSoloParameterId(band), row.solo, owner.getHistory()
        );
        bindSlider(
            row.mid,
            content,
            owner,
            bandMidParameterId(band),
            prefix + "Mid",
            "Mid trim of this band, on top of the Mid level. Double-click to reset"
        );
        bindSlider(
            row.side,
            content,
            owner,
            bandSideParameterId(band),
            prefix + "Side",
            "Side trim of this band, on top of the Side level. Double-click to reset"
        );
        bindSlider(
            row.width,
            content,
            owner,
            bandWidthParameterId(band),
            prefix + "Width",
            "Width of this band, multiplying the Width of the image. Double-click to reset"
        );
    }
    constexpr std::array<const char*, CROSSOVER_COUNT> crossoverTitles {
        "Low crossover",
        "Mid crossover",
        "High crossover",
    };
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        bindSlider(
            crossovers.at(crossover),
            content,
            owner,
            crossoverParameterId(crossover),
            crossoverTitles.at(crossover),
            "Frequency between this band and the one above it. Double-click to reset"
        );
        // The text shows the frequency the processor applies after ordering, which the other crossovers can move.
        const auto& parameter = *owner.getParameters().getParameter(crossoverParameterId(crossover));
        crossovers.at(crossover).slider.textFromValueFunction = [this, &parameter, crossover](double) {
            return parameter.getText(parameter.convertTo0to1(appliedCrossovers().at(crossover)), 0);
        };
    }
}

/// Creates the controls of the header and the toolbar row: the product name, the Settings gear, Undo and Redo,
/// the Listen segments, Mono, Delta, Bypass, and the A/B and preset toolbar.
void MSControlEditor::configureHeader()
{
    auto& owner = msControlProcessor;
#if JUCE_MAC
    const juce::String shortcutModifier = "Cmd";
#else
    const juce::String shortcutModifier = "Ctrl";
#endif
    titleLabel.setText("MS Control", juce::dontSendNotification);
    titleLabel.setFont(plugin_shared::semiboldTextFont(TITLE_FONT_HEIGHT));
    titleLabel.setJustificationType(juce::Justification::centredLeft);
    titleLabel.setBorderSize({});
    plugin_shared::setThemedColour(titleLabel, juce::Label::textColourId, plugin_shared::ColourRole::textStrong);
    content.addAndMakeVisible(titleLabel);

    identifyIconButton(settingsButton, "settings", "Settings");
    settingsButton.setTooltip("Settings (" + shortcutModifier + "+comma)");
    settingsButton.onClick = [this] { openSettings(); };
    identifyIconButton(undoButton, "undo", "Undo processing edit");
    undoButton.onClick = [this] {
        toolbar.undo();
        updateHistoryButtons();
    };
    identifyIconButton(redoButton, "redo", "Redo processing edit");
    redoButton.onClick = [this] {
        toolbar.redo();
        updateHistoryButtons();
    };
    plugin_shared::configureSettingsButton(settingsButton);
    plugin_shared::setHistoryButtonImages(undoButton, redoButton);
    for (auto* button : {&settingsButton, &undoButton, &redoButton}) {
        content.addAndMakeVisible(button);
    }

    configureCaption(listenCaption, "Listen", content);
    listenCaption.setJustificationType(juce::Justification::centredRight);
    bindChoice(
        listen,
        content,
        owner,
        LISTEN_ID,
        "Listen",
        "Stereo plays the output. Mid plays its Mid and Side its stereo content alone, each on both channels"
    );
    bindToggle(
        mono, content, owner, MONO_ID, "Mono", "Mono", "Folds the final output to mono, after Listen, Delta, and Bypass"
    );
    bindToggle(
        delta,
        content,
        owner,
        DELTA_ID,
        "Delta",
        "Delta",
        "Plays only what the processing changes: the output minus the input. Bypass turns it off (" + shortcutModifier
            + "+D)"
    );
    plugin_shared::setThemedColour(
        delta.button, juce::TextButton::buttonOnColourId, plugin_shared::ColourRole::caution
    );
    plugin_shared::setThemedColour(delta.button, juce::TextButton::textColourOnId, plugin_shared::ColourRole::window);
    // The attachment has already written the click to the Delta switch, so this only leaves the Delta choice.
    delta.button.onClick = [this] { leaveListenDelta(); };
    bindToggle(
        bypass,
        content,
        owner,
        BYPASS_ID,
        "Bypass",
        "Bypass",
        "Passes the input through unchanged, with a short crossfade (" + shortcutModifier + "+B)"
    );
    plugin_shared::setThemedColour(bypass.button, juce::TextButton::buttonOnColourId, plugin_shared::ColourRole::alert);
    content.addAndMakeVisible(toolbar);
}

/// Returns whether the Pan law shapes the sound, which needs a stereo output.
bool MSControlEditor::isPanLawAudible() const
{
    return msControlProcessor.getMainBusNumOutputChannels() != 1;
}

/// Returns whether Slope shapes the sound: only minimum-phase crossovers have a slope.
bool MSControlEditor::isSlopeAudible() const
{
    const auto* phase = msControlProcessor.getParameters().getRawParameterValue(PHASE_ID);
    return plugin_shared::phaseModeFromValue(phase->load()) == plugin_shared::PhaseMode::minimum;
}

/// Creates the controls of the Input, Levels, Image, and Output cards.
void MSControlEditor::configureMainControls()
{
    auto& owner = msControlProcessor;
    for (std::size_t card = 0; card < mainCardTitles.size(); ++card) {
        configureCardTitle(mainCardTitles.at(card), MAIN_CARD_TITLES.at(card), MAIN_CARD_TITLE_IDS.at(card), content);
    }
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
    bindCaptionedSlider(pan, content, owner, PAN_ID, "Pan", {});
    bindCaptionedSlider(output, content, owner, OUTPUT_GAIN_ID, "Gain", "Output level. Double-click to reset");
    output.control.slider.setName("Output gain");
    output.control.slider.setTitle("Output gain");
}

/// Creates the output meters of the Meters card: the Mid and Side peaks above their scale,
/// the correlation, and the measured width.
void MSControlEditor::configureMeters()
{
    midMeter.setComponentID("mid-meter");
    midMeter.setTitle("Output Mid peak");
    sideMeter.setComponentID("side-meter");
    sideMeter.setTitle("Output Side peak");
    meterScale.setComponentID("peak-scale");
    correlationMeter.setComponentID("correlation-meter");
    configureCaption(widthCaption, "Width", content);
    plugin_shared::setThemedColour(widthCaption, juce::Label::textColourId, plugin_shared::ColourRole::textSecondary);
    widthReadout.setComponentID("width-readout");
    widthReadout.setTitle("Output width");
    widthReadout.setTooltip("Measured Side to Mid level ratio of the output");
    widthReadout.setFont(plugin_shared::monoFont(READOUT_FONT_HEIGHT));
    widthReadout.setJustificationType(juce::Justification::centredRight);
    widthCaption.setJustificationType(juce::Justification::centredRight);
    widthReadout.setBorderSize({});
    widthReadout.setText(widthReadoutText(std::numeric_limits<float>::quiet_NaN()), juce::dontSendNotification);
    for (juce::Component* meter :
         std::array<juce::Component*, 5> {&midMeter, &sideMeter, &meterScale, &correlationMeter, &widthReadout})
    {
        content.addAndMakeVisible(meter);
    }
}

/// Shows the meter range of the editor state on both peak meters and their scale.
void MSControlEditor::applyMeterRange()
{
    const auto range = plugin_shared::meterRangeSetting(editorState);
    midMeter.setMeterRange(range);
    sideMeter.setMeterRange(range);
    meterScale.setMeterRange(range);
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

/// Returns Listen from its Delta choice to Stereo in one host gesture, and returns whether it did.
/// The Listen parameter keeps that choice for hosts and saved projects, and it plays what the Delta switch plays,
/// so turning Delta off while it is selected has to leave it.
bool MSControlEditor::leaveListenDelta()
{
    auto& parameter = *msControlProcessor.getParameters().getParameter(LISTEN_ID);
    const auto deltaChoice = static_cast<float>(Listen::delta);
    if (!juce::approximatelyEqual(parameter.convertFrom0to1(parameter.getValue()), deltaChoice)) {
        return false;
    }
    parameter.beginChangeGesture();
    parameter.setValueNotifyingHost(parameter.convertTo0to1(static_cast<float>(Listen::stereo)));
    parameter.endChangeGesture();
    return true;
}

/// Toggles Bypass as one local edit, as the Bypass button does.
void MSControlEditor::toggleBypass()
{
    auto& parameter = *msControlProcessor.getParameters().getParameter(BYPASS_ID);
    toggleParameter(parameter, msControlProcessor.getHistory());
}

/// Toggles Delta as one local edit, as the Delta button does.
/// While the Delta choice of Listen plays, turning Delta off returns Listen to Stereo instead.
void MSControlEditor::toggleDelta()
{
    if (leaveListenDelta()) {
        return;
    }
    auto& parameter = *msControlProcessor.getParameters().getParameter(DELTA_ID);
    toggleParameter(parameter, msControlProcessor.getHistory());
}

/// Shows one band row per band and the crossovers between them when the band count changes,
/// and resizes the editor to the content height of that band count.
void MSControlEditor::updateBands()
{
    const int count = parameterBandCount();
    if (count == bandRowsShown) {
        return;
    }
    bandRowsShown = count;
    applyEditorState();
}

/// Updates the crossover sliders' text when the applied frequencies change,
/// because a change of one crossover can move the frequencies the others show.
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

/// Dims the controls that have no effect in the current bus layout or settings.
/// Mono to mono keeps only Mid, the band Mid trims, Output, and Invert L, which inverts the channel.
/// Mono to stereo copies the input into both channels, so Swap has no effect.
/// With both or neither channel inverted the signal has no Side, so Side, Width, Recover,
/// and the band Side and Width trims have no effect.
/// With one channel inverted it has no Mid, so Mid and the band Mid trims have no effect instead.
/// Recover also has no effect while every shown band's Width, the global Width times its trim, is at or above 1.
/// A mono output has nothing to fold, so Mono has no effect.
/// The open Settings show the same for the Pan law, which needs a stereo output,
/// and for Slope, which only shapes minimum-phase crossovers between bands.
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
        const float trim = parameters.getRawParameterValue(bandWidthParameterId(band))->load();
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
    for (auto& row : bandRows) {
        setDimmed(row.mid.slider, noMid);
        setDimmed(row.side.slider, noSide);
        setDimmed(row.width.slider, noSide);
    }
    for (juce::Component* control :
         std::array<juce::Component*, 8> {
             &pan.control.slider,
             &pan.caption,
             &invertRight.button,
             &mono.button,
             &sideMeter,
             &correlationMeter,
             &widthCaption,
             &widthReadout,
         })
    {
        setDimmed(*control, monoOutput);
    }
    if (settingsPanel != nullptr) {
        settingsPanel->setPanLawActive(isPanLawAudible());
        settingsPanel->setSlopeActive(isSlopeAudible());
    }
}

/// Shows the Delta choice of Listen, which hosts and projects saved before the Delta switch can hold,
/// as what it plays: the Stereo segment with the Delta button lit.
/// The Delta button otherwise follows its own parameter.
void MSControlEditor::updateListen()
{
    const auto& parameters = msControlProcessor.getParameters();
    const auto& listenParameter = *parameters.getParameter(LISTEN_ID);
    const bool listenDelta = juce::approximatelyEqual(
        listenParameter.convertFrom0to1(listenParameter.getValue()), static_cast<float>(Listen::delta)
    );
    if (listenDelta && listen.choice.selectedIndex() != 0) {
        listen.choice.setSelectedIndex(0, juce::dontSendNotification);
    }
    const bool lit = listenDelta || parameters.getRawParameterValue(DELTA_ID)->load() >= 0.5F;
    if (delta.button.getToggleState() != lit) {
        delta.button.setToggleState(lit, juce::dontSendNotification);
    }
}

/// Keeps the availability and tooltips of Undo and Redo in step with the processor-owned history.
void MSControlEditor::updateHistoryButtons()
{
    const auto& history = msControlProcessor.getHistory();
    const bool canUndo = history.canUndo() && !history.isEditing();
    const bool canRedo = history.canRedo() && !history.isEditing();
    const auto undoTooltip = canUndo ? "Undo " + history.undoDescription() : juce::String("No processing edit to undo");
    const auto redoTooltip = canRedo ? "Redo " + history.redoDescription() : juce::String("No processing edit to redo");
    if (undoButton.isEnabled() != canUndo) {
        undoButton.setEnabled(canUndo);
    }
    if (redoButton.isEnabled() != canRedo) {
        redoButton.setEnabled(canRedo);
    }
    if (undoButton.getTooltip() != undoTooltip) {
        undoButton.setTooltip(undoTooltip);
    }
    if (redoButton.getTooltip() != redoTooltip) {
        redoButton.setTooltip(redoTooltip);
    }
}

/// Names the Pan law of Settings in the tooltip of Pan, since the law is not shown beside the slider.
void MSControlEditor::updatePanTooltip()
{
    const auto* value = msControlProcessor.getParameters().getRawParameterValue(PAN_LAW_ID);
    const int law = std::clamp(static_cast<int>(std::lround(value->load())), 0, PAN_LAW_COUNT - 1);
    if (law == panLawShown) {
        return;
    }
    panLawShown = law;
    pan.control.slider.setTooltip(
        "Moves the image left or right, after Width and Recover, with the "
        + juce::String(PAN_LAW_NAMES.at(static_cast<std::size_t>(law))) + " pan law of Settings. Double-click to centre"
    );
}

/// Keeps the open Settings callout below the gear, inside the content.
void MSControlEditor::updateSettingsBounds()
{
    if (settingsCallout == nullptr) {
        return;
    }
    const auto anchor = content.getLocalArea(&settingsButton, settingsButton.getLocalBounds());
    settingsCallout->updatePosition(anchor, content.getLocalBounds().withTrimmedTop(anchor.getBottom()));
}

/// Applies an editor scale, width, or meter range from Settings, a host restore,
/// or another editor of the same instance.
void MSControlEditor::valueTreePropertyChanged(juce::ValueTree& tree, const juce::Identifier& property)
{
    if (applyingEditorState || tree != editorState) {
        return;
    }
    if (property == juce::Identifier(EDITOR_SCALE_PROPERTY) || property == juce::Identifier(EDITOR_WIDTH_PROPERTY)) {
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
}  // namespace esgrove::ms_control
