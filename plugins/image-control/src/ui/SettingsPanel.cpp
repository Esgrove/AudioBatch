/// Implements compact display settings, strict numeric entry, scoped reset, and a separate shortcuts action.

#include "ui/SettingsPanel.h"

#include "BuildInfo.h"
#include "Parameters.h"
#include "shared/ui/ControlSlider.h"
#include "shared/ui/RadioChoice.h"
#include "shared/ui/SettingsControls.h"
#include "shared/ui/Theme.h"

#include <algorithm>
#include <array>
#include <cstddef>
#include <functional>
#include <iterator>
#include <optional>
#include <utility>
#include <vector>

namespace esgrove::image_control
{
namespace
{
/// Space above the first section, in pixels.
constexpr int TOP_INSET {4};
/// Height of the caption above a slider, in pixels.
constexpr int SLIDER_LABEL_HEIGHT {18};
/// Value boxes leave enough room for the explicit units.
constexpr int VALUE_BOX_WIDTH {76};
constexpr int VALUE_BOX_HEIGHT {22};
/// Settings use their persisted precision rather than arbitrary keyboard-only increments.
constexpr double PERSISTENCE_STEP {0.01};
constexpr double CONTRAST_STEP_PERCENT {1.0};
/// History trace selections in the order of the History shows options.
constexpr std::array HISTORY_TRACE_CHOICES {HistoryTraces::both, HistoryTraces::correlation, HistoryTraces::width};

/// Returns the Phase and Slope choices of the crossovers for the Processing section.
std::vector<plugin_shared::ProcessingChoice> crossoverChoices()
{
    return {
        {
            .parameterId = PHASE_ID,
            .caption = "Phase",
            .title = "Crossover Phase",
            .options = {"Linear", "Minimum"},
            .tooltip = "Linear-phase crossovers keep every band in phase with a latency of about 90 ms. "
                       "Minimum-phase crossovers have no latency and shift the phase around each crossover",
        },
        {
            .parameterId = SLOPE_ID,
            .caption = "Slope",
            .title = "Crossover Slope",
            .options = {"24 dB/oct", "48 dB/oct"},
            .tooltip = "Slope of the minimum-phase crossovers. Linear-phase crossovers always use one octave",
        },
    };
}

/// Accepts a finite, full numeric token and at most one matching optional suffix.
/// Returning the current value prevents malformed edits from silently becoming zero or a partial number.
double settingValueFromText(const juce::String& text, const juce::String& suffix, const double currentValue)
{
    auto token = text.trim();
    if (token.endsWithIgnoreCase(suffix)) {
        token = token.dropLastCharacters(suffix.length()).trimEnd();
    }
    const auto number = token.toStdString();
    return parseFiniteDouble(number, true).value_or(currentValue);
}

/// Binds a numeric setting while keeping JUCE's inline text editor strict and unit-aware.
void configureSlider(
    plugin_shared::ControlSlider& slider,
    const juce::Value& value,
    const double minimum,
    const double maximum,
    const double interval,
    const double defaultValue,
    const juce::String& suffix
)
{
    slider.setTextBoxStyle(juce::Slider::TextBoxRight, false, VALUE_BOX_WIDTH, VALUE_BOX_HEIGHT);
    slider.setRange(minimum, maximum, interval);
    slider.setTextValueSuffix(suffix == "%" ? suffix : " " + suffix);
    slider.setDoubleClickReturnValue(true, defaultValue);
    slider.valueFromTextFunction
        = [&slider, suffix](const juce::String& text) { return settingValueFromText(text, suffix, slider.getValue()); };
    slider.getValueObject().referTo(value);
}

/// Binds a two-option radio choice to a boolean setting, the first option for false and the second for true,
/// so both alternatives stay visible instead of making the default an unlabeled unchecked state.
void configureChoice(plugin_shared::RadioChoice& choice, juce::ValueTree& state, const juce::Identifier& property)
{
    choice.setSelectedIndex(static_cast<bool>(state.getProperty(property)) ? 1 : 0, juce::dontSendNotification);
    choice.onChange = [&state, property](const std::size_t index) { state.setProperty(property, index == 1, nullptr); };
}
}  // namespace

/// Creates message-thread setting bindings and caps the visible height without clipping any controls.
SettingsPanel::SettingsPanel(
    juce::AudioProcessorValueTreeState& parameters,
    plugin_shared::ParameterHistory& history,
    juce::ValueTree& editorState,
    const std::optional<int> maximumHeight
) :
    state(editorState),
    processingSettings(parameters, history, crossoverChoices()),
    interfaceSettings(editorState)
{
    plugin_shared::identifySettingsControl(*this, "displaySettings", "Settings");
    setFocusContainerType(juce::Component::FocusContainerType::keyboardFocusContainer);
    plugin_shared::identifySettingsControl(content, "displaySettingsContent", "Preferences");
    plugin_shared::identifySettingsControl(viewport, "displaySettingsViewport", "Scrollable settings");
    viewport.setViewedComponent(&content, false);
    viewport.setScrollBarsShown(true, false);
    viewport.setScrollOnDragMode(juce::Viewport::ScrollOnDragMode::never);
    addAndMakeVisible(viewport);

    plugin_shared::configureSettingsLabel(appearanceLabel, "Appearance", plugin_shared::SettingsLabelStyle::heading);
    plugin_shared::configureSettingsLabel(
        stereoPositionLabel, "Stereo position", plugin_shared::SettingsLabelStyle::heading
    );
    plugin_shared::configureSettingsLabel(correlationLabel, "Correlation", plugin_shared::SettingsLabelStyle::heading);
    plugin_shared::configureSettingsLabel(displayLabel, "Display behavior", plugin_shared::SettingsLabelStyle::heading);
    plugin_shared::identifySettingsControl(appearanceLabel, "displayAppearanceSection", "Spectrogram appearance");
    plugin_shared::identifySettingsControl(
        stereoPositionLabel, "displayStereoPositionSection", "Stereo position display mapping"
    );
    plugin_shared::identifySettingsControl(correlationLabel, "displayCorrelationSection", "Correlation display");
    plugin_shared::identifySettingsControl(displayLabel, "displayBehaviorSection", "Display behavior");
    plugin_shared::configureSettingsLabel(
        persistenceLabel, "Persistence", plugin_shared::SettingsLabelStyle::sliderCaption
    );
    plugin_shared::configureSettingsLabel(contrastLabel, "Contrast", plugin_shared::SettingsLabelStyle::sliderCaption);
    plugin_shared::configureSettingsLabel(
        panMidpointLabel, "Midpoint (50%)", plugin_shared::SettingsLabelStyle::sliderCaption
    );
    plugin_shared::configureSettingsLabel(panEdgeLabel, "Edge (99%)", plugin_shared::SettingsLabelStyle::sliderCaption);
    plugin_shared::configureSettingsLabel(colourLabel, "Colour", plugin_shared::SettingsLabelStyle::rowCaption);
    plugin_shared::configureSettingsLabel(
        frequencyLabel, "Frequency scale", plugin_shared::SettingsLabelStyle::rowCaption
    );
    plugin_shared::configureSettingsLabel(renderingLabel, "Rendering", plugin_shared::SettingsLabelStyle::rowCaption);
    plugin_shared::configureSettingsLabel(
        historySpanLabel, "History span", plugin_shared::SettingsLabelStyle::rowCaption
    );
    plugin_shared::configureSettingsLabel(
        historyTracesLabel, "History shows", plugin_shared::SettingsLabelStyle::rowCaption
    );
    for (auto* label :
         {
             &appearanceLabel,
             &stereoPositionLabel,
             &correlationLabel,
             &displayLabel,
             &persistenceLabel,
             &contrastLabel,
             &panMidpointLabel,
             &panEdgeLabel,
             &colourLabel,
             &frequencyLabel,
             &renderingLabel,
             &historySpanLabel,
             &historyTracesLabel,
         })
    {
        content.addAndMakeVisible(*label);
    }

    const std::array toggles {
        std::pair<juce::ToggleButton*, const char*> {&showFpsButton, SHOW_FPS_PROPERTY},
        std::pair<juce::ToggleButton*, const char*> {&showBandCorrelationButton, SHOW_BAND_CORRELATION_PROPERTY},
        std::pair<juce::ToggleButton*, const char*> {&showStereoHistoryButton, SHOW_STEREO_HISTORY_PROPERTY},
        std::pair<juce::ToggleButton*, const char*> {&showFullBandPanelButton, SHOW_FULL_BAND_PANEL_PROPERTY},
        std::pair<juce::ToggleButton*, const char*> {&showFullBandHistoryButton, SHOW_FULL_BAND_HISTORY_PROPERTY},
        std::pair<juce::ToggleButton*, const char*> {
            &smoothCorrelationReadoutButton, SMOOTH_CORRELATION_READOUT_PROPERTY
        },
        std::pair<juce::ToggleButton*, const char*> {&bypassRenderingButton, BYPASS_RENDERING_PROPERTY},
        std::pair<juce::ToggleButton*, const char*> {&hideSpectrogramButton, HIDE_SPECTROGRAM_PROPERTY},
        std::pair<juce::ToggleButton*, const char*> {&maximizeSpectrogramButton, MAXIMIZE_SPECTROGRAM_PROPERTY},
    };
    for (const auto& [button, property] : toggles) {
        plugin_shared::identifySettingsControl(*button, property, button->getButtonText());
        button->getToggleStateValue().referTo(state.getPropertyAsValue(property, nullptr));
        content.addAndMakeVisible(*button);
    }
    showFpsButton.setTooltip("Show the spectrogram refresh rate. This diagnostic does not measure audio performance.");
    showBandCorrelationButton.setTooltip("Show each processed band's correlation, independently of the spectrogram.");
    showFullBandPanelButton.setTooltip(
        "Open the right-side panel with full-band Mid, Side, and Width, their peak meters, and full-band "
        "correlation."
    );
    showFullBandHistoryButton.setTooltip(
        "Show recent correlation and width of the whole output in the full band panel. "
        "Off gives its height to the peak meters."
    );
    showStereoHistoryButton.setTooltip(
        "Show recent correlation and Side to Mid width of each processed band below the correlation row."
    );
    smoothCorrelationReadoutButton.setTooltip(
        "Use shared Persistence for correlation numbers. Off shows live numbers, without changing markers or audio."
    );
    bypassRenderingButton.setTooltip(
        "Stop spectrogram analysis and drawing to save CPU and GPU work. Audio processing continues. "
        "Use the main audio Bypass control to bypass the effect."
    );
    hideSpectrogramButton.setTooltip("Hide the spectrogram and shrink its section. Sound settings remain unchanged.");
    maximizeSpectrogramButton.setTooltip(
        "Expand the plot near the panel edges and place frequency and stereo-position labels inside it. "
        "Turn off to restore the outside-axis layout. Window size and sound stay unchanged."
    );

    configureChoice(colourChoice, state, PHASE_COLOURS_PROPERTY);
    configureChoice(frequencyChoice, state, MEL_SCALE_PROPERTY);
    configureChoice(renderingChoice, state, SOLID_RENDERING_PROPERTY);
    plugin_shared::identifySettingsControl(colourChoice, PHASE_COLOURS_PROPERTY, "Spectrogram colour");
    plugin_shared::identifySettingsControl(frequencyChoice, MEL_SCALE_PROPERTY, "Spectrogram frequency scale");
    plugin_shared::identifySettingsControl(renderingChoice, SOLID_RENDERING_PROPERTY, "Spectrogram rendering");
    colourChoice.setTooltip(
        "Frequency colours run from red bass to blue highs. Phase coherence runs from blue in-phase to red "
        "anti-phase."
    );
    frequencyChoice.setTooltip("Logarithmic gives equal room to octaves. Mel devotes relatively less room to bass.");
    renderingChoice.setTooltip("Choose individual particles or stacked translucent solid layers with outlines.");
    for (std::size_t index = 0; index < HISTORY_SPAN_CHOICES.size(); ++index) {
        historySpanChoice.addItem(
            juce::String(juce::roundToInt(HISTORY_SPAN_CHOICES.at(index))) + " s", static_cast<int>(index) + 1
        );
    }
    historySpanChoice.onChange = [this] {
        const int selected = historySpanChoice.getSelectedId();
        if (selected >= 1 && std::cmp_less_equal(selected, HISTORY_SPAN_CHOICES.size())) {
            state.setProperty(
                HISTORY_SECONDS_PROPERTY, HISTORY_SPAN_CHOICES.at(static_cast<std::size_t>(selected - 1)), nullptr
            );
        }
    };
    plugin_shared::identifySettingsControl(historySpanChoice, HISTORY_SECONDS_PROPERTY, "History span");
    historySpanChoice.setTooltip("How many seconds of correlation and width the history graphs show.");
    historyTracesChoice.onChange = [this](const std::size_t index) {
        if (index < HISTORY_TRACE_CHOICES.size()) {
            state.setProperty(HISTORY_TRACES_PROPERTY, historyTracesName(HISTORY_TRACE_CHOICES.at(index)), nullptr);
        }
    };
    plugin_shared::identifySettingsControl(historyTracesChoice, HISTORY_TRACES_PROPERTY, "History graph readings");
    historyTracesChoice.setTooltip("Plot correlation, Side to Mid width, or both in the history graphs.");
    content.addAndMakeVisible(historySpanChoice);
    for (auto* choice : {&colourChoice, &frequencyChoice, &renderingChoice, &historyTracesChoice}) {
        content.addAndMakeVisible(*choice);
    }

    configureSlider(
        persistenceSlider,
        state.getPropertyAsValue(PERSISTENCE_PROPERTY, nullptr),
        MIN_PERSISTENCE_SECONDS,
        MAX_PERSISTENCE_SECONDS,
        PERSISTENCE_STEP,
        DEFAULT_PERSISTENCE_SECONDS,
        "s"
    );
    persistenceSlider.setSkewFactorFromMidPoint(DEFAULT_PERSISTENCE_SECONDS);
    configureSlider(
        contrastSlider,
        state.getPropertyAsValue(CONTRAST_PROPERTY, nullptr),
        0.0,
        MAX_CONTRAST_PERCENT,
        CONTRAST_STEP_PERCENT,
        DEFAULT_CONTRAST_PERCENT,
        "%"
    );
    configureSlider(
        panMidpointSlider,
        state.getPropertyAsValue(PAN_MIDPOINT_PROPERTY, nullptr),
        MIN_PAN_MIDPOINT_DB,
        MAX_PAN_MIDPOINT_DB,
        PAN_CURVE_STEP_DB,
        DEFAULT_PAN_MIDPOINT_DB,
        "dB"
    );
    configureSlider(
        panEdgeSlider,
        state.getPropertyAsValue(PAN_EDGE_PROPERTY, nullptr),
        MIN_PAN_EDGE_DB,
        MAX_PAN_EDGE_DB,
        PAN_CURVE_STEP_DB,
        DEFAULT_PAN_EDGE_DB,
        "dB"
    );
    plugin_shared::identifySettingsControl(persistenceSlider, PERSISTENCE_PROPERTY, "Shared Persistence");
    plugin_shared::identifySettingsControl(contrastSlider, CONTRAST_PROPERTY, "Spectrogram contrast");
    plugin_shared::identifySettingsControl(panMidpointSlider, PAN_MIDPOINT_PROPERTY, "Display position midpoint (50%)");
    plugin_shared::identifySettingsControl(panEdgeSlider, PAN_EDGE_PROPERTY, "Display position edge (99%)");
    persistenceSlider.setTooltip(
        "Particle fade time, correlation trend smoothing, and recent correlation range duration, in seconds."
    );
    contrastSlider.setTooltip(
        "Make stronger sound stand out against quieter sound, especially in the highs. Display only."
    );
    panMidpointSlider.setTooltip(
        "Left/right level difference drawn halfway from centre to edge. Display only, not audio Pan."
    );
    panEdgeSlider.setTooltip(
        "Left/right level difference drawn 99% of the way to the edge. Display only, not audio Pan."
    );
    for (auto* slider : {&persistenceSlider, &contrastSlider, &panMidpointSlider, &panEdgeSlider}) {
        content.addAndMakeVisible(*slider);
    }
    // A colliding edit pushes the peer while retaining the same minimum curve gap.
    panMidpointSlider.onValueChange = [this] {
        const double lowestEdge = panMidpointSlider.getValue() + MIN_PAN_CURVE_GAP_DB;
        if (panEdgeSlider.getValue() < lowestEdge) {
            panEdgeSlider.setValue(lowestEdge);
        }
    };
    panEdgeSlider.onValueChange = [this] {
        const double highestMidpoint = panEdgeSlider.getValue() - MIN_PAN_CURVE_GAP_DB;
        if (panMidpointSlider.getValue() > highestMidpoint) {
            panMidpointSlider.setValue(highestMidpoint);
        }
    };

    plugin_shared::identifySettingsControl(resetAppearanceButton, "resetDisplayAppearance", "Reset display appearance");
    resetAppearanceButton.setTooltip(
        "Reset colours, frequency scale, rendering, contrast, display position, Persistence, "
        "frame-rate readout, smooth correlation numbers, and history span and readings. "
        "Keep sound, Link, presets, visibility, layout, and stopped analysis."
    );
    resetAppearanceButton.onClick = [this] { resetDisplayAppearance(); };
    content.addAndMakeVisible(resetAppearanceButton);

    plugin_shared::identifySettingsControl(keyboardShortcutsButton, "showKeyboardShortcuts", "Show keyboard shortcuts");
    keyboardShortcutsButton.setTooltip("Open the keyboard and pointer shortcuts submenu. F1.");
    keyboardShortcutsButton.onClick = [this] { showKeyboardShortcuts(); };
    content.addAndMakeVisible(keyboardShortcutsButton);

    plugin_shared::configureBuildInfoLabel(
        buildInfoLabel, build_info::VERSION, build_info::BUILD_DATE, build_info::COMMIT
    );
    content.addAndMakeVisible(processingSettings);
    content.addAndMakeVisible(interfaceSettings);
    setSlopeActive(false);
    content.addAndMakeVisible(buildInfoLabel);

    plugin_shared::identifySettingsControl(backButton, "keyboardShortcutsBack", "Back to Settings");
    backButton.onClick = [this] { showPreferences(); };
    addChildComponent(backButton);
    addChildComponent(shortcutsPanel);

    syncChoices();
    state.addListener(this);
    juce::Desktop::getInstance().addFocusChangeListener(this);
    layoutPreferences(plugin_shared::SETTINGS_PANEL_WIDTH);
    setSize(
        plugin_shared::SETTINGS_PANEL_WIDTH,
        std::clamp(maximumHeight.value_or(getNaturalHeight()), 1, getNaturalHeight())
    );
}

/// Detaches message-thread listeners before the settings bindings and viewport content are destroyed.
SettingsPanel::~SettingsPanel()
{
    juce::Desktop::getInstance().removeFocusChangeListener(this);
    state.removeListener(this);
    colourChoice.onChange = nullptr;
    frequencyChoice.onChange = nullptr;
    renderingChoice.onChange = nullptr;
    historySpanChoice.onChange = nullptr;
    historyTracesChoice.onChange = nullptr;
    panMidpointSlider.onValueChange = nullptr;
    panEdgeSlider.onValueChange = nullptr;
    for (auto* slider : {&persistenceSlider, &contrastSlider, &panMidpointSlider, &panEdgeSlider}) {
        slider->valueFromTextFunction = nullptr;
    }
}

/// Measures the laid-out build information footer plus the bottom inset,
/// so the preferred height always matches the real controls.
int SettingsPanel::getNaturalHeight() const
{
    return buildInfoLabel.getBottom() + plugin_shared::SETTINGS_MARGIN;
}

/// Resets display appearance only, leaving sound, links, presets, visibility, layout, and analysis enablement intact.
void SettingsPanel::resetDisplayAppearance()
{
    persistenceSlider.setValue(DEFAULT_PERSISTENCE_SECONDS, juce::sendNotificationSync);
    contrastSlider.setValue(DEFAULT_CONTRAST_PERCENT, juce::sendNotificationSync);
    panMidpointSlider.setValue(DEFAULT_PAN_MIDPOINT_DB, juce::sendNotificationSync);
    panEdgeSlider.setValue(DEFAULT_PAN_EDGE_DB, juce::sendNotificationSync);
    state.setProperty(PHASE_COLOURS_PROPERTY, false, nullptr);
    state.setProperty(MEL_SCALE_PROPERTY, false, nullptr);
    state.setProperty(SOLID_RENDERING_PROPERTY, false, nullptr);
    state.setProperty(SHOW_FPS_PROPERTY, false, nullptr);
    state.setProperty(SMOOTH_CORRELATION_READOUT_PROPERTY, true, nullptr);
    state.setProperty(HISTORY_SECONDS_PROPERTY, DEFAULT_HISTORY_SECONDS, nullptr);
    state.setProperty(HISTORY_TRACES_PROPERTY, historyTracesName(HistoryTraces::both), nullptr);
}

/// Replaces preferences with the nested shortcuts reference inside the existing callout.
void SettingsPanel::showKeyboardShortcuts()
{
    showingShortcuts = true;
    viewport.setVisible(false);
    shortcutsPanel.setVisible(true);
    backButton.setVisible(true);
    resized();
    if (isShowing()) {
        backButton.grabKeyboardFocus();
    }
}

/// Returns to preferences, retaining their scroll position and all bound control values.
void SettingsPanel::showPreferences()
{
    showingShortcuts = false;
    shortcutsPanel.setVisible(false);
    backButton.setVisible(false);
    viewport.setVisible(true);
    resized();
    if (isShowing()) {
        keyboardShortcutsButton.grabKeyboardFocus();
    }
}

/// Escape or Alt+Left goes back one submenu level before a subsequent Escape dismisses Settings.
bool SettingsPanel::keyPressed(const juce::KeyPress& key)
{
    const auto modifiers = key.getModifiers();
    if (showingShortcuts
        && (key.getKeyCode() == juce::KeyPress::escapeKey
            || (key.getKeyCode() == juce::KeyPress::leftKey && modifiers.isAltDown())))
    {
        showPreferences();
        return true;
    }
    return false;
}

/// Keeps a newly focused control visible, including a slider's nested inline text editor.
void SettingsPanel::globalFocusChanged(juce::Component* focusedComponent)
{
    if (focusedComponent != nullptr && content.isParentOf(focusedComponent)) {
        revealControl(*focusedComponent);
    }
}

/// Scrolls the minimum distance needed to expose a descendant within the viewport.
void SettingsPanel::revealControl(juce::Component& control)
{
    const auto bounds = content.getLocalArea(&control, control.getLocalBounds()).expanded(0, 4);
    const int top = viewport.getViewPositionY();
    const int height = viewport.getViewHeight();
    if (bounds.getY() < top) {
        viewport.setViewPosition(0, bounds.getY());
    } else if (bounds.getBottom() > top + height) {
        viewport.setViewPosition(0, bounds.getHeight() >= height ? bounds.getY() : bounds.getBottom() - height);
    }
}

/// Reflects live state recalls in explicit choices without writing those updates back into the tree.
void SettingsPanel::syncChoices()
{
    colourChoice.setSelectedIndex(booleanSetting(state, PHASE_COLOURS_PROPERTY) ? 1 : 0, juce::dontSendNotification);
    frequencyChoice.setSelectedIndex(booleanSetting(state, MEL_SCALE_PROPERTY) ? 1 : 0, juce::dontSendNotification);
    renderingChoice.setSelectedIndex(
        booleanSetting(state, SOLID_RENDERING_PROPERTY) ? 1 : 0, juce::dontSendNotification
    );
    const auto traces = std::ranges::distance(
        HISTORY_TRACE_CHOICES.begin(), std::ranges::find(HISTORY_TRACE_CHOICES, historyTracesSetting(state))
    );
    historyTracesChoice.setSelectedIndex(static_cast<std::size_t>(traces), juce::dontSendNotification);
    const double span = historySpanSetting(state);
    for (std::size_t index = 0; index < HISTORY_SPAN_CHOICES.size(); ++index) {
        if (juce::approximatelyEqual(HISTORY_SPAN_CHOICES.at(index), span)) {
            historySpanChoice.setSelectedId(static_cast<int>(index) + 1, juce::dontSendNotification);
        }
    }
}

/// Dims the Slope choice while linear-phase mode leaves the slope without effect.
/// The choice stays editable, so a slope can be chosen before switching to minimum-phase mode.
void SettingsPanel::setSlopeActive(const bool active)
{
    processingSettings.setChoiceActive(SLOPE_ID, active);
}

/// State callbacks are message-thread-only, matching the processor's live editor-tree ownership contract.
void SettingsPanel::valueTreePropertyChanged(juce::ValueTree& /*tree*/, const juce::Identifier& property)
{
    if (property == juce::Identifier(PHASE_COLOURS_PROPERTY) || property == juce::Identifier(MEL_SCALE_PROPERTY)
        || property == juce::Identifier(SOLID_RENDERING_PROPERTY)
        || property == juce::Identifier(HISTORY_SECONDS_PROPERTY)
        || property == juce::Identifier(HISTORY_TRACES_PROPERTY))
    {
        syncChoices();
    }
}

/// Fills the panel background underneath its transparent viewport content.
void SettingsPanel::paint(juce::Graphics& graphics)
{
    graphics.fillAll(juce::Colour(plugin_shared::activePalette().panel));
}

/// Lays out the full content independently of its bounded scrolling viewport.
void SettingsPanel::resized()
{
    viewport.setBounds(getLocalBounds());
    content.setSize(getWidth(), getNaturalHeight());
    const int width = std::max(1, viewport.getViewWidth());
    layoutPreferences(width);
    content.setSize(width, getNaturalHeight());
    if (showingShortcuts) {
        auto area = getLocalBounds().reduced(plugin_shared::SETTINGS_MARGIN);
        backButton.setBounds(area.removeFromTop(plugin_shared::SETTINGS_ROW_HEIGHT));
        area.removeFromTop(plugin_shared::SETTINGS_FOOTER_GAP);
        shortcutsPanel.setBounds(area);
    }
}

/// Positions each preference row once, leaving the final footer bounds as the source of natural content height.
void SettingsPanel::layoutPreferences(const int width)
{
    int nextY = TOP_INSET;
    const auto takeRow = [width, &nextY](const int height) {
        const juce::Rectangle<int> row(
            plugin_shared::SETTINGS_MARGIN, nextY, std::max(1, width - plugin_shared::SETTINGS_MARGIN * 2), height
        );
        nextY += height;
        return row;
    };
    const auto placeHeading = [&nextY, &takeRow](juce::Label& heading) {
        if (nextY != TOP_INSET) {
            nextY += plugin_shared::SETTINGS_SECTION_TOP_GAP;
        }
        heading.setBounds(takeRow(plugin_shared::SETTINGS_SECTION_HEIGHT));
        nextY += plugin_shared::SETTINGS_SECTION_BOTTOM_GAP;
    };
    processingSettings.setBounds(takeRow(processingSettings.naturalHeight()));
    placeHeading(appearanceLabel);
    for (const auto& [label, choice] :
         std::array {
             std::pair<juce::Label*, plugin_shared::RadioChoice*> {&colourLabel, &colourChoice},
             std::pair<juce::Label*, plugin_shared::RadioChoice*> {&frequencyLabel, &frequencyChoice},
             std::pair<juce::Label*, plugin_shared::RadioChoice*> {&renderingLabel, &renderingChoice},
         })
    {
        auto row = takeRow(plugin_shared::SETTINGS_ROW_HEIGHT).reduced(0, 2);
        label->setBounds(row.removeFromLeft(plugin_shared::SETTINGS_CHOICE_LABEL_WIDTH));
        choice->setBounds(row);
    }
    plugin_shared::alignRadioColumns({colourChoice, frequencyChoice, renderingChoice});
    contrastLabel.setBounds(takeRow(SLIDER_LABEL_HEIGHT));
    contrastSlider.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    placeHeading(stereoPositionLabel);
    panMidpointLabel.setBounds(takeRow(SLIDER_LABEL_HEIGHT));
    panMidpointSlider.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    panEdgeLabel.setBounds(takeRow(SLIDER_LABEL_HEIGHT));
    panEdgeSlider.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    placeHeading(correlationLabel);
    showBandCorrelationButton.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    smoothCorrelationReadoutButton.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    showStereoHistoryButton.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    auto historyRow = takeRow(plugin_shared::SETTINGS_ROW_HEIGHT).reduced(0, 2);
    historySpanLabel.setBounds(historyRow.removeFromLeft(plugin_shared::SETTINGS_CHOICE_LABEL_WIDTH));
    historySpanChoice.setBounds(historyRow);
    auto tracesRow = takeRow(plugin_shared::SETTINGS_ROW_HEIGHT).reduced(0, 2);
    historyTracesLabel.setBounds(tracesRow.removeFromLeft(plugin_shared::SETTINGS_CHOICE_LABEL_WIDTH));
    historyTracesChoice.setBounds(tracesRow);
    showFullBandPanelButton.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    showFullBandHistoryButton.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    placeHeading(displayLabel);
    persistenceLabel.setBounds(takeRow(SLIDER_LABEL_HEIGHT));
    persistenceSlider.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    maximizeSpectrogramButton.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    hideSpectrogramButton.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    bypassRenderingButton.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    showFpsButton.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    nextY += plugin_shared::SETTINGS_SECTION_TOP_GAP;
    interfaceSettings.setBounds(takeRow(plugin_shared::INTERFACE_SETTINGS_HEIGHT));
    nextY += plugin_shared::SETTINGS_FOOTER_GAP;
    resetAppearanceButton.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    nextY += plugin_shared::SETTINGS_FOOTER_GAP;
    keyboardShortcutsButton.setBounds(takeRow(plugin_shared::SETTINGS_ROW_HEIGHT));
    nextY += plugin_shared::SETTINGS_FOOTER_GAP;
    buildInfoLabel.setBounds(takeRow(plugin_shared::SETTINGS_BUILD_INFO_HEIGHT));
}
}  // namespace esgrove::image_control
