/// Implements the editor setting descriptors: the interface settings both plugins offer,
/// and reading and applying a choice or a toggle.

#include "plugin-shared/ui/SettingsChoices.h"

#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/Theme.h"
#include "plugin-shared/ui/ThemePreference.h"

#include <juce_core/juce_core.h>
#include <juce_data_structures/juce_data_structures.h>
#include <juce_events/juce_events.h>

#include <algorithm>
#include <array>
#include <cstddef>
#include <iterator>
#include <span>
#include <vector>

namespace esgrove::plugin_shared
{
namespace
{
/// Themes in the order of the Theme options.
constexpr std::array THEME_CHOICES {Theme::dark, Theme::light};

/// Returns the position of a value among the values of a choice.
template<typename Value, std::size_t Count>
std::size_t indexOf(const std::array<Value, Count>& values, const Value value)
{
    return static_cast<std::size_t>(std::ranges::distance(values.begin(), std::ranges::find(values, value)));
}

/// Returns one option for each level of a meter end, signed above 0 dBFS, such as "+6 dB" or "-48 dB".
template<std::size_t Count>
std::vector<SettingsOption> meterOptions(const std::array<int, Count>& levels)
{
    std::vector<SettingsOption> options;
    options.reserve(Count);
    for (const int level : levels) {
        options.push_back({.label = (level > 0 ? "+" : "") + juce::String(level) + " dB", .value = level});
    }
    return options;
}

/// Describes the theme, which lives in the preference every editor of both plugins shares,
/// so it ignores the editor state.
SettingsChoice themeChoice()
{
    return {
        .property = "theme",
        .caption = "Theme",
        .title = "Theme",
        .tooltip = "Colours of the editor. Every ImageControl and MS Control editor uses the same theme, "
                   "and the spectrogram plot stays dark.",
        .options = {
            {.label = "Dark", .value = static_cast<int>(Theme::dark)},
            {.label = "Light", .value = static_cast<int>(Theme::light)},
        },
        .selectedIndex = [](const juce::ValueTree&) { return indexOf(THEME_CHOICES, activeTheme()); },
        .store =
            [](juce::ValueTree&, const juce::var& value) {
                const juce::SharedResourcePointer<ThemePreference> preference;
                // A failed write still applies the theme to the running plugin, so there is nothing to report here.
                const auto written = preference->select(static_cast<Theme>(static_cast<int>(value)));
                juce::ignoreUnused(written);
            },
    };
}

/// Describes the editor scale, one option per entry of EDITOR_SCALES.
/// A scale that is not one of them selects the default.
SettingsChoice editorScaleChoice()
{
    std::vector<SettingsOption> options;
    options.reserve(EDITOR_SCALES.size());
    for (const int scale : EDITOR_SCALES) {
        options.push_back({.label = juce::String(scale) + "%", .value = scale});
    }
    return {
        .property = EDITOR_SCALE_PROPERTY,
        .caption = "Editor scale",
        .title = "Editor scale",
        .tooltip = "Scale every control of the editor. The window grows with it, and sound stays unchanged.",
        .options = options,
        .selectedIndex =
            [](const juce::ValueTree& editorState) {
                const int saved = static_cast<int>(editorState.getProperty(EDITOR_SCALE_PROPERTY));
                return indexOf(EDITOR_SCALES, validEditorScale(saved));
            },
        .store = {},
    };
}

/// Describes the level at the bottom of the peak meters.
/// Storing it moves the top up when the ends would be closer than MIN_METER_SPAN_DB.
SettingsChoice meterBottomChoice()
{
    return {
        .property = METER_MIN_DB_PROPERTY,
        .caption = "Meter range",
        .title = "Meter range bottom",
        .tooltip = "Level at the bottom of the Mid and Side peak meters. "
                   "The top moves up when it would be closer than 12 dB.",
        .options = meterOptions(METER_MIN_DB_CHOICES),
        .selectedIndex = [](
                             const juce::ValueTree& editorState
                         ) { return indexOf(METER_MIN_DB_CHOICES, meterRangeSetting(editorState).minDb); },
        .store =
            [](juce::ValueTree& editorState, const juce::var& value) {
                const auto range = meterRangeWithMin(meterRangeSetting(editorState), static_cast<double>(value));
                storeMeterRange(editorState, range);
            },
    };
}

/// Describes the level at the top of the peak meters.
/// Storing it moves the bottom down when the ends would be closer than MIN_METER_SPAN_DB.
SettingsChoice meterTopChoice()
{
    return {
        .property = METER_MAX_DB_PROPERTY,
        .caption = "Meter range",
        .title = "Meter range top",
        .tooltip = "Level at the top of the Mid and Side peak meters. "
                   "The bottom moves down when it would be closer than 12 dB.",
        .options = meterOptions(METER_MAX_DB_CHOICES),
        .selectedIndex = [](
                             const juce::ValueTree& editorState
                         ) { return indexOf(METER_MAX_DB_CHOICES, meterRangeSetting(editorState).maxDb); },
        .store =
            [](juce::ValueTree& editorState, const juce::var& value) {
                const auto range = meterRangeWithMax(meterRangeSetting(editorState), static_cast<double>(value));
                storeMeterRange(editorState, range);
            },
    };
}
}  // namespace

/// Returns one option for each number. A whole number has no decimal point, such as "1 s" next to "0.6 s".
std::vector<SettingsOption> numberOptions(const std::span<const double> values, const juce::String& unit)
{
    std::vector<SettingsOption> options;
    options.reserve(values.size());
    for (const double value : values) {
        const int whole = juce::roundToInt(value);
        const auto number
            = juce::approximatelyEqual(value, static_cast<double>(whole)) ? juce::String(whole) : juce::String(value);
        options.push_back({.label = number + unit, .value = value});
    }
    return options;
}

/// Describes a few values of a numeric setting that takes any value in its range.
/// A stored value that is none of them selects no option, and a missing one selects the default.
/// The values must outlive the choice.
SettingsChoice presetValueChoice(
    const char* property,
    const juce::String& title,
    const std::span<const double> values,
    const juce::String& unit,
    const double defaultValue
)
{
    return {
        .property = property,
        .caption = title,
        .title = title,
        .tooltip = {},
        .options = numberOptions(values, unit),
        .selectedIndex =
            [property, values, defaultValue](const juce::ValueTree& editorState) {
                const auto stored = static_cast<double>(editorState.getProperty(property, defaultValue));
                const auto matches = [stored](const double value) { return juce::approximatelyEqual(value, stored); };
                return static_cast<std::size_t>(
                    std::ranges::distance(values.begin(), std::ranges::find_if(values, matches))
                );
            },
        .store = {},
    };
}

/// Returns the settings of the Interface section of both plugins.
InterfaceChoices interfaceChoices()
{
    return {
        .theme = themeChoice(),
        .editorScale = editorScaleChoice(),
        .meterBottom = meterBottomChoice(),
        .meterTop = meterTopChoice(),
    };
}

/// Returns the option texts of a choice, in their order.
juce::StringArray settingsOptionLabels(const SettingsChoice& choice)
{
    juce::StringArray labels;
    for (const auto& option : choice.options) {
        labels.add(option.label);
    }
    return labels;
}

/// Returns whether a toggle is on for an editor state. A missing property is off.
bool settingsToggleState(const SettingsToggle& toggle, const juce::ValueTree& editorState)
{
    return static_cast<bool>(editorState.getProperty(juce::Identifier(toggle.property)));
}

/// Stores the option at an index of a choice, on the message thread. An index without an option changes nothing.
void applySettingsChoice(const SettingsChoice& choice, juce::ValueTree& editorState, const std::size_t index)
{
    if (index >= choice.options.size()) {
        return;
    }
    const auto& value = choice.options.at(index).value;
    if (choice.store) {
        choice.store(editorState, value);
    } else {
        editorState.setProperty(juce::Identifier(choice.property), value, nullptr);
    }
}

/// Stores a toggle in an editor state, on the message thread.
void applySettingsToggle(const SettingsToggle& toggle, juce::ValueTree& editorState, const bool enabled)
{
    editorState.setProperty(juce::Identifier(toggle.property), enabled, nullptr);
}
}  // namespace esgrove::plugin_shared
