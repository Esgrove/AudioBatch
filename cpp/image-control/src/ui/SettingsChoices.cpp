/// Implements ImageControl's setting descriptors and the reset of the display appearance.

#include "ui/SettingsChoices.h"

#include "Parameters.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "plugin-shared/ui/SettingsControls.h"

#include <juce_core/juce_core.h>
#include <juce_data_structures/juce_data_structures.h>

#include <algorithm>
#include <array>
#include <cstddef>
#include <iterator>
#include <span>
#include <vector>

namespace esgrove::image_control
{
namespace
{
/// History trace selections in the order of the History shows options.
constexpr std::array HISTORY_TRACE_CHOICES {HistoryTraces::both, HistoryTraces::correlation, HistoryTraces::width};
/// Persistence values a menu offers, in seconds.
constexpr std::array PERSISTENCE_CHOICES {0.1, 0.3, 0.6, 1.0, 2.0, 3.0};
/// Contrast values a menu offers, in percent.
constexpr std::array CONTRAST_CHOICES {0.0, 20.0, 40.0, 60.0, 80.0, 100.0};

/// Describes a choice between the two states of a boolean property, the first option for false
/// and the second for true, so both alternatives stay visible
/// instead of making the default an unlabeled unchecked state.
plugin_shared::SettingsChoice booleanChoice(
    const char* property,
    const juce::String& caption,
    const juce::String& title,
    const juce::String& offLabel,
    const juce::String& onLabel,
    const juce::String& tooltip
)
{
    return {
        .property = property,
        .caption = caption,
        .title = title,
        .tooltip = tooltip,
        .options = {{.label = offLabel, .value = false}, {.label = onLabel, .value = true}},
        .selectedIndex = [property](const juce::ValueTree& editorState) -> std::size_t {
            return booleanSetting(editorState, property) ? 1 : 0;
        },
        .store = {},
    };
}

/// Describes a few values of a numeric setting that takes any value in its range.
/// A stored value that is none of them selects no option, and a missing one selects the default.
plugin_shared::SettingsChoice presetValueChoice(
    const char* property,
    const juce::String& title,
    const std::span<const double> values,
    const juce::String& unit,
    const double defaultValue
)
{
    std::vector<plugin_shared::SettingsOption> options;
    options.reserve(values.size());
    for (const double value : values) {
        // A whole number prints without its decimal point, such as "1 s" next to "0.6 s".
        const auto whole = juce::roundToInt(value);
        const auto number
            = juce::approximatelyEqual(value, static_cast<double>(whole)) ? juce::String(whole) : juce::String(value);
        options.push_back({.label = number + unit, .value = value});
    }
    return {
        .property = property,
        .caption = title,
        .title = title,
        .tooltip = {},
        .options = options,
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

/// Describes the span of the history graphs, one option per entry of HISTORY_SPAN_CHOICES.
plugin_shared::SettingsChoice historySpanChoice()
{
    std::vector<plugin_shared::SettingsOption> options;
    options.reserve(HISTORY_SPAN_CHOICES.size());
    for (const double seconds : HISTORY_SPAN_CHOICES) {
        options.push_back({.label = juce::String(juce::roundToInt(seconds)) + " s", .value = seconds});
    }
    return {
        .property = HISTORY_SECONDS_PROPERTY,
        .caption = "History span",
        .title = "History span",
        .tooltip = "How many seconds of correlation and width the history graphs show.",
        .options = options,
        .selectedIndex =
            [](const juce::ValueTree& editorState) {
                const double span = historySpanSetting(editorState);
                const auto matches = [span](const double seconds) { return juce::approximatelyEqual(seconds, span); };
                return static_cast<std::size_t>(std::ranges::distance(
                    HISTORY_SPAN_CHOICES.begin(), std::ranges::find_if(HISTORY_SPAN_CHOICES, matches)
                ));
            },
        .store = {},
    };
}

/// Describes the readings the history graphs plot, saved by name.
plugin_shared::SettingsChoice historyTracesChoice()
{
    const std::array<juce::String, HISTORY_TRACE_CHOICES.size()> labels {"Both", "Correlation", "Width"};
    std::vector<plugin_shared::SettingsOption> options;
    options.reserve(HISTORY_TRACE_CHOICES.size());
    for (std::size_t index = 0; index < HISTORY_TRACE_CHOICES.size(); ++index) {
        options.push_back({.label = labels.at(index), .value = historyTracesName(HISTORY_TRACE_CHOICES.at(index))});
    }
    return {
        .property = HISTORY_TRACES_PROPERTY,
        .caption = "History shows",
        .title = "History graph readings",
        .tooltip = "Plot correlation, Side to Mid width, or both in the history graphs.",
        .options = options,
        .selectedIndex =
            [](const juce::ValueTree& editorState) {
                const auto traces = historyTracesSetting(editorState);
                return static_cast<std::size_t>(std::ranges::distance(
                    HISTORY_TRACE_CHOICES.begin(), std::ranges::find(HISTORY_TRACE_CHOICES, traces)
                ));
            },
        .store = {},
    };
}
}  // namespace

/// Returns ImageControl's display choices.
DisplayChoices displayChoices()
{
    return {
        .colour = booleanChoice(
            PHASE_COLOURS_PROPERTY,
            "Colour",
            "Spectrogram colour",
            "Frequency",
            "Phase coherence",
            "Frequency colours run from red bass to blue highs. Phase coherence runs from blue in-phase to red "
            "anti-phase."
        ),
        .frequencyScale = booleanChoice(
            MEL_SCALE_PROPERTY,
            "Frequency scale",
            "Spectrogram frequency scale",
            "Logarithmic",
            "Mel",
            "Logarithmic gives equal room to octaves. Mel devotes relatively less room to bass."
        ),
        .rendering = booleanChoice(
            SOLID_RENDERING_PROPERTY,
            "Rendering",
            "Spectrogram rendering",
            "Particles",
            "Solid layers",
            "Choose individual particles or stacked translucent solid layers with outlines."
        ),
        .historySpan = historySpanChoice(),
        .historyTraces = historyTracesChoice(),
        .persistence = presetValueChoice(
            PERSISTENCE_PROPERTY, "Persistence", PERSISTENCE_CHOICES, " s", DEFAULT_PERSISTENCE_SECONDS
        ),
        .contrast = presetValueChoice(CONTRAST_PROPERTY, "Contrast", CONTRAST_CHOICES, "%", DEFAULT_CONTRAST_PERCENT),
    };
}

/// Returns ImageControl's display toggles.
DisplayToggles displayToggles()
{
    return {
        .frameRate
        = {.property = SHOW_FPS_PROPERTY,
           .label = "Show frame rate",
           .tooltip = "Show the spectrogram refresh rate. This diagnostic does not measure audio performance.",},
        .bandCorrelation
        = {.property = SHOW_BAND_CORRELATION_PROPERTY,
           .label = "Show band correlation",
           .tooltip = "Show each processed band's correlation, independently of the spectrogram.",},
        .stereoHistory
        = {.property = SHOW_STEREO_HISTORY_PROPERTY,
           .label = "Show correlation and width history",
           .tooltip
           = "Show recent correlation and Side to Mid width of each processed band below the correlation row.",},
        .fullBandPanel
        = {.property = SHOW_FULL_BAND_PANEL_PROPERTY,
           .label = "Show full band controls",
           .tooltip = "Open the right-side panel with full-band Mid, Side, and Width, their peak meters, and full-band "
                      "correlation.",},
        .fullBandHistory
        = {.property = SHOW_FULL_BAND_HISTORY_PROPERTY,
           .label = "Show full band history",
           .tooltip = "Show recent correlation and width of the whole output in the full band panel. "
                      "Off gives its height to the peak meters.",},
        .smoothCorrelationReadout
        = {.property = SMOOTH_CORRELATION_READOUT_PROPERTY,
           .label = "Smooth correlation numbers",
           .tooltip = "Use shared Persistence for correlation numbers. Off shows live numbers, without changing "
                      "markers or audio.",},
        .bypassRendering
        = {.property = BYPASS_RENDERING_PROPERTY,
           .label = "Stop spectrogram analysis",
           .tooltip = "Stop spectrogram analysis and drawing to save CPU and GPU work. Audio processing continues. "
                      "Use the main audio Bypass control to bypass the effect.",},
        .hideSpectrogram
        = {.property = HIDE_SPECTROGRAM_PROPERTY,
           .label = "Hide spectrogram",
           .tooltip = "Hide the spectrogram and shrink its section. Sound settings remain unchanged.",},
        .maximizeSpectrogram
        = {.property = MAXIMIZE_SPECTROGRAM_PROPERTY,
           .label = "Maximize spectrogram",
           .tooltip = "Expand the plot near the panel edges and place frequency and stereo-position labels inside it. "
                      "Turn off to restore the outside-axis layout. Window size and sound stay unchanged.",},
        .positionProfile
        = {.property = SHOW_POSITION_PROFILE_PROPERTY,
           .label = "Show position profile",
           .tooltip = "Show how the signal's energy spreads between left and right in a strip at the right edge of the "
                      "spectrogram. Persistence sets how long it averages.",},
    };
}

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

/// Resets display appearance only, leaving sound, links, presets, visibility, layout, and analysis enablement intact.
/// Writes the live editor state, so it runs on the message thread.
void resetDisplayAppearance(juce::ValueTree& editorState)
{
    editorState.setProperty(PERSISTENCE_PROPERTY, DEFAULT_PERSISTENCE_SECONDS, nullptr);
    editorState.setProperty(CONTRAST_PROPERTY, DEFAULT_CONTRAST_PERCENT, nullptr);
    editorState.setProperty(PAN_MIDPOINT_PROPERTY, DEFAULT_PAN_MIDPOINT_DB, nullptr);
    editorState.setProperty(PAN_EDGE_PROPERTY, DEFAULT_PAN_EDGE_DB, nullptr);
    editorState.setProperty(PHASE_COLOURS_PROPERTY, false, nullptr);
    editorState.setProperty(MEL_SCALE_PROPERTY, false, nullptr);
    editorState.setProperty(SOLID_RENDERING_PROPERTY, false, nullptr);
    editorState.setProperty(SHOW_FPS_PROPERTY, false, nullptr);
    editorState.setProperty(SMOOTH_CORRELATION_READOUT_PROPERTY, true, nullptr);
    editorState.setProperty(HISTORY_SECONDS_PROPERTY, DEFAULT_HISTORY_SECONDS, nullptr);
    editorState.setProperty(HISTORY_TRACES_PROPERTY, historyTracesName(HistoryTraces::both), nullptr);
}
}  // namespace esgrove::image_control
