/// Implements the settings pieces both plugins share: the gear icon, the settings callout,
/// the label styles and build information footer of a settings panel, and the Interface and Processing sections.

#include "plugin-shared/ui/SettingsControls.h"

#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/DesktopOverlay.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/HistoryAttachments.h"
#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "plugin-shared/ui/Theme.h"
#include "plugin-shared/ui/ThemePreference.h"

#include <algorithm>
#include <cstddef>
#include <memory>
#include <vector>

namespace esgrove::plugin_shared
{
namespace
{
/// Font height of row and slider captions, which follows the ordinary editor controls, in pixels.
constexpr float LABEL_FONT_HEIGHT {14.0F};
/// Font height of a section heading, in pixels.
constexpr float SECTION_FONT_HEIGHT {18.0F};
/// Opacity of a processing choice while another setting leaves it without effect.
constexpr float INACTIVE_CHOICE_ALPHA {0.45F};
/// Space kept above and below a control that is scrolled into view, in pixels.
constexpr int REVEAL_MARGIN {4};
/// Size of the value box of a slider, which leaves enough room for the unit, in pixels.
constexpr int SLIDER_VALUE_WIDTH {76};
constexpr int SLIDER_VALUE_HEIGHT {22};
/// Step of the Persistence slider, which is the precision it is saved with, in seconds.
constexpr double PERSISTENCE_STEP {0.01};
/// Font height of the build information footer, in pixels.
constexpr float BUILD_INFO_FONT_HEIGHT {12.0F};
/// Room for the word between the two meter range choices, in pixels.
constexpr int METER_RANGE_TO_WIDTH {28};
/// Stroke width of the gear icon, in its own units.
constexpr float GEAR_STROKE_WIDTH {1.5F};
/// Centre of the gear in its own units, which span a 20 by 20 square.
constexpr float GEAR_CENTRE {10.0F};
/// Radius of the tips of the gear's teeth.
constexpr float GEAR_TOOTH_RADIUS {8.0F};
/// Radius of the gear between its teeth.
constexpr float GEAR_ROOT_RADIUS {6.5F};
/// Diameter of the hole in the middle of the gear.
constexpr float GEAR_HOLE_DIAMETER {6.0F};
/// Number of outline points of the gear, four for each of its eight teeth.
constexpr int GEAR_POINT_COUNT {32};
/// Space between the gear and the edges of its button, in pixels.
constexpr int GEAR_EDGE_INDENT {4};

/// Returns the outline of an eight-tooth gear with a round hole.
juce::Path gearPath()
{
    juce::Path gear;
    for (int point = 0; point < GEAR_POINT_COUNT; ++point) {
        const float angle
            = static_cast<float>(point) * juce::MathConstants<float>::twoPi / static_cast<float>(GEAR_POINT_COUNT);
        const float radius = point % 4 < 2 ? GEAR_TOOTH_RADIUS : GEAR_ROOT_RADIUS;
        const auto position = juce::Point<float>(GEAR_CENTRE, GEAR_CENTRE).getPointOnCircumference(radius, angle);
        if (point == 0) {
            gear.startNewSubPath(position);
        } else {
            gear.lineTo(position);
        }
    }
    gear.closeSubPath();
    const float holeInset = GEAR_CENTRE - GEAR_HOLE_DIAMETER * 0.5F;
    gear.addEllipse(holeInset, holeInset, GEAR_HOLE_DIAMETER, GEAR_HOLE_DIAMETER);
    return gear;
}

/// Returns the gear stroked in one colour.
juce::DrawablePath gearIcon(const juce::Colour colour)
{
    juce::DrawablePath icon;
    icon.setPath(gearPath());
    icon.setFill(juce::Colours::transparentBlack);
    icon.setStrokeFill(colour);
    icon.setStrokeThickness(GEAR_STROKE_WIDTH);
    return icon;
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
}  // namespace

/// Sets up the footer of a settings panel with the version, build date, and commit in one compact line,
/// such as "Version 1.0.2 · 2026-12-19 · 1a2b3c4d".
void configureBuildInfoLabel(
    juce::Label& label,
    const juce::String& version,
    const juce::String& buildDate,
    const juce::String& commit
)
{
    const juce::String separator {juce::CharPointer_UTF8(" \xc2\xb7 ")};
    label.setText("Version " + version + separator + buildDate + separator + commit, juce::dontSendNotification);
    label.setFont(textFont(BUILD_INFO_FONT_HEIGHT));
    setThemedColour(label, juce::Label::textColourId, ColourRole::textSecondary);
    label.setBorderSize({});
    label.setJustificationType(juce::Justification::centredLeft);
    identifySettingsControl(label, "buildInfo", "Version, build date, and commit");
    label.setHasFocusOutline(false);
}

/// Sets up the slider of a Persistence setting, with the default in its middle.
/// The caller binds its value, and clears its text conversion before the slider goes.
void configurePersistenceSlider(ControlSlider& slider)
{
    configureSettingsSlider(
        slider, {MIN_PERSISTENCE_SECONDS, MAX_PERSISTENCE_SECONDS, PERSISTENCE_STEP}, DEFAULT_PERSISTENCE_SECONDS, " s"
    );
    slider.setSkewFactorFromMidPoint(DEFAULT_PERSISTENCE_SECONDS);
}

/// Draws the gear on the button that opens a plugin's settings, in the colours of the active theme,
/// brighter while the pointer is over it.
/// Call it again after the theme changes. The caller names the button for assistive technology.
void configureSettingsButton(juce::DrawableButton& button)
{
    const auto normal = gearIcon(themeColour(ColourRole::textSecondary));
    const auto over = gearIcon(themeColour(ColourRole::textStrong));
    button.setImages(&normal, &over, &over);
    button.setEdgeIndent(GEAR_EDGE_INDENT);
    button.setColour(juce::DrawableButton::backgroundColourId, juce::Colours::transparentBlack);
    button.setColour(juce::DrawableButton::backgroundOnColourId, juce::Colours::transparentBlack);
}

/// Fills a drop-down with the options of a setting, names it, and stores a selection in the editor state.
/// The state outlives the control. The caller selects the shown option, without a notification.
void configureSettingsChoice(juce::ComboBox& control, const SettingsChoice& choice, juce::ValueTree& editorState)
{
    for (std::size_t index = 0; index < choice.options.size(); ++index) {
        control.addItem(choice.options.at(index).label, static_cast<int>(index) + 1);
    }
    control.onChange = [&control, choice, &editorState] {
        if (const int selected = control.getSelectedId(); selected > 0) {
            applySettingsChoice(choice, editorState, static_cast<std::size_t>(selected - 1));
        }
    };
    identifySettingsControl(control, choice.property, choice.title);
    control.setTooltip(choice.tooltip);
}

/// Names a radio choice built from the option labels of a setting, and stores a selection in the editor state.
/// The state outlives the control. The caller selects the shown option, without a notification.
void configureSettingsChoice(RadioChoice& control, const SettingsChoice& choice, juce::ValueTree& editorState)
{
    control.onChange
        = [choice, &editorState](const std::size_t index) { applySettingsChoice(choice, editorState, index); };
    identifySettingsControl(control, choice.property, choice.title);
    control.setTooltip(choice.tooltip);
}

/// Sets up a readable section heading or caption without introducing another tab stop.
void configureSettingsLabel(juce::Label& label, const juce::String& text, const SettingsLabelStyle style)
{
    const bool heading = style == SettingsLabelStyle::heading;
    label.setText(text, juce::dontSendNotification);
    label.setFont(heading ? textFont(SECTION_FONT_HEIGHT).boldened() : textFont(LABEL_FONT_HEIGHT));
    if (heading) {
        setThemedColour(label, juce::Label::textColourId, ColourRole::textSecondary);
    }
    label.setBorderSize({});
    // A caption before a choice shares its row with it, so it centres on it like the option text.
    label.setJustificationType(
        style == SettingsLabelStyle::sliderCaption ? juce::Justification::bottomLeft : juce::Justification::centredLeft
    );
}

/// Sets up the slider of a numeric setting, with a value box that accepts only complete numbers with their unit.
/// A double click returns to the default. The caller binds its value,
/// and clears its text conversion before the slider goes.
void configureSettingsSlider(
    ControlSlider& slider,
    const juce::NormalisableRange<double>& range,
    const double defaultValue,
    const juce::String& suffix
)
{
    slider.setTextBoxStyle(juce::Slider::TextBoxRight, false, SLIDER_VALUE_WIDTH, SLIDER_VALUE_HEIGHT);
    slider.setNormalisableRange(range);
    slider.setTextValueSuffix(suffix);
    slider.setDoubleClickReturnValue(true, defaultValue);
    slider.valueFromTextFunction = [&slider, unit = suffix.trim()](const juce::String& text) {
        return settingValueFromText(text, unit, slider.getValue());
    };
}

/// Gives a control a stable automation-test identity and a complete accessible name.
void identifySettingsControl(juce::Component& control, const juce::String& identifier, const juce::String& title)
{
    control.setComponentID(identifier);
    control.setName(title);
    control.setTitle(title);
    control.setHasFocusOutline(true);
}

/// Scrolls a settings panel the minimum distance that exposes a control inside its viewport's content.
void revealSettingsControl(juce::Viewport& viewport, const juce::Component& control)
{
    const auto* content = viewport.getViewedComponent();
    if (content == nullptr) {
        return;
    }
    const auto bounds = content->getLocalArea(&control, control.getLocalBounds()).expanded(0, REVEAL_MARGIN);
    const int top = viewport.getViewPositionY();
    const int height = viewport.getViewHeight();
    if (bounds.getY() < top) {
        viewport.setViewPosition(0, bounds.getY());
    } else if (bounds.getBottom() > top + height) {
        viewport.setViewPosition(0, bounds.getHeight() >= height ? bounds.getY() : bounds.getBottom() - height);
    }
}

/// Dims a choice and its caption while the setting has no effect. The choice stays editable.
void setSettingsRowActive(juce::Label& label, juce::Component& control, const bool active)
{
    const float alpha = active ? 1.0F : INACTIVE_CHOICE_ALPHA;
    label.setAlpha(alpha);
    control.setAlpha(alpha);
}

/// Retains only safe component observers, while the editor owns both this callout and its content.
/// A desktop callout names no parent, so the opener's window owns it.
SettingsCallout::SettingsCallout(
    juce::Component& content,
    juce::Component& target,
    juce::Component& editor,
    const OverlayPlacement placement,
    const juce::String& identifier
) :
    CallOutBox(content, target, placement == OverlayPlacement::child ? &editor : nullptr),
    button(&target),
    owner(&editor)
{
    setComponentID(identifier);
}

/// Matches a desktop callout's scale to the editor's, and leaves a child callout to its parent.
float SettingsCallout::getDesktopScaleFactor() const
{
    if (isOnDesktop() && owner != nullptr) {
        return desktopScaleMatching(*this, *owner) * juce::Desktop::getInstance().getGlobalScaleFactor();
    }
    return CallOutBox::getDesktopScaleFactor();
}

/// Lets only the opener complete its ordinary release-driven toggle while all other controls remain modal-blocked.
bool SettingsCallout::canModalEventBeSentToComponent(const juce::Component* target)
{
    return button != nullptr && (target == button.getComponent() || button->isParentOf(target));
}

/// Creates message-thread bindings to the editor state and the shared theme preference.
InterfaceSettings::InterfaceSettings(juce::ValueTree& editorState) : state(editorState)
{
    setFocusContainerType(juce::Component::FocusContainerType::focusContainer);
    configureSettingsLabel(headingLabel, "Interface", SettingsLabelStyle::heading);
    identifySettingsControl(headingLabel, "interfaceSection", "Interface");
    configureSettingsLabel(themeLabel, choices.theme.caption, SettingsLabelStyle::rowCaption);
    configureSettingsLabel(editorScaleLabel, choices.editorScale.caption, SettingsLabelStyle::rowCaption);
    configureSettingsLabel(meterRangeLabel, choices.meterBottom.caption, SettingsLabelStyle::rowCaption);
    configureSettingsLabel(meterRangeToLabel, "to", SettingsLabelStyle::rowCaption);
    meterRangeToLabel.setJustificationType(juce::Justification::centred);
    for (auto* label : {&headingLabel, &themeLabel, &editorScaleLabel, &meterRangeLabel, &meterRangeToLabel}) {
        addAndMakeVisible(*label);
    }

    configureSettingsChoice(themeChoice, choices.theme, state);
    configureSettingsChoice(editorScaleChoice, choices.editorScale, state);
    configureSettingsChoice(meterMinChoice, choices.meterBottom, state);
    configureSettingsChoice(meterMaxChoice, choices.meterTop, state);
    addAndMakeVisible(themeChoice);
    addAndMakeVisible(editorScaleChoice);
    addAndMakeVisible(meterMinChoice);
    addAndMakeVisible(meterMaxChoice);

    syncChoices();
    state.addListener(this);
    themePreference->addListener(*this);
    setSize(SETTINGS_PANEL_WIDTH, INTERFACE_SETTINGS_HEIGHT);
}

/// Detaches the message-thread listeners before the bound controls are destroyed.
InterfaceSettings::~InterfaceSettings()
{
    themePreference->removeListener(*this);
    state.removeListener(this);
    themeChoice.onChange = nullptr;
    editorScaleChoice.onChange = nullptr;
    meterMinChoice.onChange = nullptr;
    meterMaxChoice.onChange = nullptr;
}

/// Lays out the heading, then one row each for the theme, the editor scale, and the meter range,
/// with the theme options lined up with the first scale options.
void InterfaceSettings::resized()
{
    auto area = getLocalBounds();
    headingLabel.setBounds(area.removeFromTop(SETTINGS_SECTION_HEIGHT));
    area.removeFromTop(SETTINGS_SECTION_BOTTOM_GAP);
    auto themeRow = area.removeFromTop(SETTINGS_ROW_HEIGHT).reduced(0, 2);
    themeLabel.setBounds(themeRow.removeFromLeft(SETTINGS_CHOICE_LABEL_WIDTH));
    themeChoice.setBounds(themeRow);
    auto scaleRow = area.removeFromTop(SETTINGS_ROW_HEIGHT).reduced(0, 2);
    editorScaleLabel.setBounds(scaleRow.removeFromLeft(SETTINGS_CHOICE_LABEL_WIDTH));
    editorScaleChoice.setBounds(scaleRow);
    // The four scale options do not fit in equal columns, so the theme options take the places of the first two.
    themeChoice.setColumnWidth(editorScaleChoice.option(1).getX() - editorScaleChoice.option(0).getX());
    auto meterRow = area.removeFromTop(SETTINGS_ROW_HEIGHT).reduced(0, 2);
    meterRangeLabel.setBounds(meterRow.removeFromLeft(SETTINGS_CHOICE_LABEL_WIDTH));
    const int choiceWidth = std::max(0, meterRow.getWidth() - METER_RANGE_TO_WIDTH) / 2;
    meterMinChoice.setBounds(meterRow.removeFromLeft(choiceWidth));
    meterRangeToLabel.setBounds(meterRow.removeFromLeft(METER_RANGE_TO_WIDTH));
    meterMaxChoice.setBounds(meterRow.removeFromLeft(choiceWidth));
}

/// Reflects the theme, the scale, and the range in the choices without writing them back.
void InterfaceSettings::syncChoices()
{
    themeChoice.setSelectedIndex(choices.theme.selectedIndex(state), juce::dontSendNotification);
    editorScaleChoice.setSelectedIndex(choices.editorScale.selectedIndex(state), juce::dontSendNotification);
    meterMinChoice.setSelectedId(
        static_cast<int>(choices.meterBottom.selectedIndex(state)) + 1, juce::dontSendNotification
    );
    meterMaxChoice.setSelectedId(
        static_cast<int>(choices.meterTop.selectedIndex(state)) + 1, juce::dontSendNotification
    );
}

/// Shows a scale or range that a host restore or another editor of the same instance set.
/// State callbacks are message-thread-only, matching the processor's live editor-tree ownership contract.
void InterfaceSettings::valueTreePropertyChanged(juce::ValueTree& /*tree*/, const juce::Identifier& property)
{
    if (property == juce::Identifier(EDITOR_SCALE_PROPERTY) || property == juce::Identifier(METER_MIN_DB_PROPERTY)
        || property == juce::Identifier(METER_MAX_DB_PROPERTY))
    {
        syncChoices();
    }
}

/// Shows the theme another editor or the other plugin selected in the Theme choice.
void InterfaceSettings::themeChanged()
{
    syncChoices();
}

/// Creates a captioned radio choice for each given choice, identified by its parameter id,
/// and binds it to its parameter through the local undo history.
ProcessingSettings::ProcessingSettings(
    juce::AudioProcessorValueTreeState& parameters,
    ParameterHistory& history,
    const std::vector<ProcessingChoice>& choices
)
{
    configureSettingsLabel(headingLabel, "Processing", SettingsLabelStyle::heading);
    headingLabel.setComponentID("processingSection");
    addAndMakeVisible(headingLabel);
    for (const auto& choice : choices) {
        auto& row = *rows.emplace_back(std::make_unique<ProcessingRow>(choice.options));
        configureSettingsLabel(row.label, choice.caption, SettingsLabelStyle::rowCaption);
        identifySettingsControl(row.choice, choice.parameterId, choice.title);
        row.choice.setTooltip(choice.tooltip);
        row.attachment = std::make_unique<HistoryChoiceAttachment>(parameters, choice.parameterId, row.choice, history);
        addAndMakeVisible(row.label);
        addAndMakeVisible(row.choice);
    }
    setSize(SETTINGS_PANEL_WIDTH, naturalHeight());
}

/// Releases the parameter bindings before the choices they refer to.
ProcessingSettings::~ProcessingSettings()
{
    for (const auto& row : rows) {
        row->attachment.reset();
    }
}

/// Returns the height of the heading and the rows, which does not depend on the width.
int ProcessingSettings::naturalHeight() const noexcept
{
    return SETTINGS_SECTION_HEIGHT + SETTINGS_SECTION_BOTTOM_GAP + SETTINGS_ROW_HEIGHT * static_cast<int>(rows.size());
}

/// Dims the choice of a parameter and its caption while another setting leaves it without effect.
/// The choice stays editable, so it can be set before the setting that gives it effect.
void ProcessingSettings::setChoiceActive(const juce::String& parameterId, const bool active)
{
    for (const auto& row : rows) {
        if (row->choice.getComponentID() == parameterId) {
            setSettingsRowActive(row->label, row->choice, active);
        }
    }
}

/// Lays out the heading, then one row for each choice, with the options of every choice lined up in columns.
void ProcessingSettings::resized()
{
    auto area = getLocalBounds();
    headingLabel.setBounds(area.removeFromTop(SETTINGS_SECTION_HEIGHT));
    area.removeFromTop(SETTINGS_SECTION_BOTTOM_GAP);
    int column = 0;
    for (const auto& row : rows) {
        auto bounds = area.removeFromTop(SETTINGS_ROW_HEIGHT).reduced(0, 2);
        row->label.setBounds(bounds.removeFromLeft(SETTINGS_CHOICE_LABEL_WIDTH));
        row->choice.setBounds(bounds);
        column = std::max(column, row->choice.preferredColumnWidth());
    }
    for (const auto& row : rows) {
        row->choice.setColumnWidth(column);
    }
}
}  // namespace esgrove::plugin_shared
