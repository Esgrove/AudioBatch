/// Implements the settings pieces both plugins share: the gear icon, the settings callout,
/// the label styles and build information footer of a settings panel, and the Interface and Processing sections.

#include "shared/ui/SettingsControls.h"

#include "shared/state/ParameterHistory.h"
#include "shared/ui/DesktopOverlay.h"
#include "shared/ui/EditorScale.h"
#include "shared/ui/HistoryAttachments.h"
#include "shared/ui/MeterRange.h"
#include "shared/ui/PluginLookAndFeel.h"
#include "shared/ui/RadioChoice.h"
#include "shared/ui/Theme.h"
#include "shared/ui/ThemePreference.h"

#include <algorithm>
#include <array>
#include <cstddef>
#include <iterator>
#include <memory>
#include <optional>
#include <utility>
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
/// Themes in the order of the Theme options.
constexpr std::array THEME_CHOICES {Theme::dark, Theme::light};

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

/// Returns the text of one end of the meter range, signed above 0 dBFS, such as "+6 dB" or "-48 dB".
juce::String meterEndText(const int decibels)
{
    return (decibels > 0 ? "+" : "") + juce::String(decibels) + " dB";
}

/// Returns the level a meter range choice has selected, or nothing while it has no selection.
template<std::size_t Count>
std::optional<int> selectedMeterEnd(const juce::ComboBox& choice, const std::array<int, Count>& levels)
{
    const int selected = choice.getSelectedId();
    if (selected < 1 || std::cmp_greater(selected, levels.size())) {
        return std::nullopt;
    }
    return levels.at(static_cast<std::size_t>(selected - 1));
}

/// Fills a meter range choice with one item for each level.
template<std::size_t Count>
void addMeterEnds(juce::ComboBox& choice, const std::array<int, Count>& levels)
{
    for (std::size_t index = 0; index < levels.size(); ++index) {
        choice.addItem(meterEndText(levels.at(index)), static_cast<int>(index) + 1);
    }
}

/// Selects the item of a meter range choice that shows a level, without writing it back to the settings.
template<std::size_t Count>
void selectMeterEnd(juce::ComboBox& choice, const std::array<int, Count>& levels, const int decibels)
{
    const auto level = std::ranges::find(levels, decibels);
    if (level != levels.end()) {
        choice.setSelectedId(static_cast<int>(std::distance(levels.begin(), level)) + 1, juce::dontSendNotification);
    }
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

/// Gives a control a stable automation-test identity and a complete accessible name.
void identifySettingsControl(juce::Component& control, const juce::String& identifier, const juce::String& title)
{
    control.setComponentID(identifier);
    control.setName(title);
    control.setTitle(title);
    control.setHasFocusOutline(true);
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
    configureSettingsLabel(themeLabel, "Theme", SettingsLabelStyle::rowCaption);
    configureSettingsLabel(editorScaleLabel, "Editor scale", SettingsLabelStyle::rowCaption);
    configureSettingsLabel(meterRangeLabel, "Meter range", SettingsLabelStyle::rowCaption);
    configureSettingsLabel(meterRangeToLabel, "to", SettingsLabelStyle::rowCaption);
    meterRangeToLabel.setJustificationType(juce::Justification::centred);
    for (auto* label : {&headingLabel, &themeLabel, &editorScaleLabel, &meterRangeLabel, &meterRangeToLabel}) {
        addAndMakeVisible(*label);
    }

    themeChoice.onChange = [this](const std::size_t index) {
        if (index < THEME_CHOICES.size()) {
            // A failed write still applies the theme to the running plugin, so there is nothing to report here.
            const auto written = themePreference->select(THEME_CHOICES.at(index));
            juce::ignoreUnused(written);
        }
    };
    identifySettingsControl(themeChoice, "theme", "Theme");
    themeChoice.setTooltip(
        "Colours of the editor. Every ImageControl and MS Control editor uses the same theme, "
        "and the spectrogram plot stays dark."
    );
    editorScaleChoice.onChange = [this](const std::size_t index) {
        if (index < EDITOR_SCALES.size()) {
            state.setProperty(EDITOR_SCALE_PROPERTY, EDITOR_SCALES.at(index), nullptr);
        }
    };
    identifySettingsControl(editorScaleChoice, EDITOR_SCALE_PROPERTY, "Editor scale");
    editorScaleChoice.setTooltip(
        "Scale every control of the editor. The window grows with it, and sound stays unchanged."
    );
    addMeterEnds(meterMinChoice, METER_MIN_DB_CHOICES);
    addMeterEnds(meterMaxChoice, METER_MAX_DB_CHOICES);
    meterMinChoice.onChange = [this] {
        if (const auto level = selectedMeterEnd(meterMinChoice, METER_MIN_DB_CHOICES)) {
            storeMeterRange(state, meterRangeWithMin(meterRangeSetting(state), *level));
        }
    };
    meterMaxChoice.onChange = [this] {
        if (const auto level = selectedMeterEnd(meterMaxChoice, METER_MAX_DB_CHOICES)) {
            storeMeterRange(state, meterRangeWithMax(meterRangeSetting(state), *level));
        }
    };
    identifySettingsControl(meterMinChoice, METER_MIN_DB_PROPERTY, "Meter range bottom");
    identifySettingsControl(meterMaxChoice, METER_MAX_DB_PROPERTY, "Meter range top");
    meterMinChoice.setTooltip(
        "Level at the bottom of the Mid and Side peak meters. The top moves up when it would be closer than 12 dB."
    );
    meterMaxChoice.setTooltip(
        "Level at the top of the Mid and Side peak meters. The bottom moves down when it would be closer than 12 dB."
    );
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
    const auto theme = std::ranges::distance(THEME_CHOICES.begin(), std::ranges::find(THEME_CHOICES, activeTheme()));
    themeChoice.setSelectedIndex(static_cast<std::size_t>(theme), juce::dontSendNotification);
    const int savedScale = validEditorScale(static_cast<int>(state.getProperty(EDITOR_SCALE_PROPERTY)));
    const auto scale = std::ranges::distance(EDITOR_SCALES.begin(), std::ranges::find(EDITOR_SCALES, savedScale));
    editorScaleChoice.setSelectedIndex(static_cast<std::size_t>(scale), juce::dontSendNotification);
    const auto range = meterRangeSetting(state);
    selectMeterEnd(meterMinChoice, METER_MIN_DB_CHOICES, range.minDb);
    selectMeterEnd(meterMaxChoice, METER_MAX_DB_CHOICES, range.maxDb);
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
            const float alpha = active ? 1.0F : INACTIVE_CHOICE_ALPHA;
            row->choice.setAlpha(alpha);
            row->label.setAlpha(alpha);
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
