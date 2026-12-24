/// Declares ImageControl's settings as its Settings panel and any other view of them offer them:
/// the crossover Phase and Slope, the spectrogram and history display choices and toggles,
/// and the reset of the display appearance.

#pragma once

#include "plugin-shared/ui/SettingsChoices.h"
#include "plugin-shared/ui/SettingsControls.h"

#include <juce_data_structures/juce_data_structures.h>

#include <vector>

namespace esgrove::image_control
{
/// ImageControl's display settings with a few options.
struct DisplayChoices {
    /// Frequency or phase-coherence colours of the spectrogram.
    plugin_shared::SettingsChoice colour;
    /// Logarithmic or mel frequency spacing of the spectrogram.
    plugin_shared::SettingsChoice frequencyScale;
    /// Particle or solid-layer rendering of the spectrogram.
    plugin_shared::SettingsChoice rendering;
    /// Span of the history graphs.
    plugin_shared::SettingsChoice historySpan;
    /// Level range of the position profile, in dB below its peak.
    plugin_shared::SettingsChoice positionProfileRange;
    /// Readings the history graphs plot.
    plugin_shared::SettingsChoice historyTraces;
    /// A few values of the shared Persistence, for a menu. Settings offers the whole range.
    plugin_shared::SettingsChoice persistence;
    /// A few values of the spectrogram contrast, for a menu. Settings offers the whole range.
    plugin_shared::SettingsChoice contrast;
};

/// ImageControl's display settings that are on or off.
struct DisplayToggles {
    /// Diagnostic frame-rate readout.
    plugin_shared::SettingsToggle frameRate;
    /// Correlation meter of each band.
    plugin_shared::SettingsToggle bandCorrelation;
    /// Correlation and width history of each band.
    plugin_shared::SettingsToggle stereoHistory;
    /// Open full-band panel instead of its rail.
    plugin_shared::SettingsToggle fullBandPanel;
    /// History lane of the open full-band panel.
    plugin_shared::SettingsToggle fullBandHistory;
    /// Smoothed instead of live correlation numbers.
    plugin_shared::SettingsToggle smoothCorrelationReadout;
    /// Stopped spectrogram analysis and drawing.
    plugin_shared::SettingsToggle bypassRendering;
    /// Hidden spectrogram section.
    plugin_shared::SettingsToggle hideSpectrogram;
    /// Expanded spectrogram plot.
    plugin_shared::SettingsToggle maximizeSpectrogram;
    /// Energy at each stereo position beside the spectrogram.
    plugin_shared::SettingsToggle positionProfile;
};

[[nodiscard]] DisplayChoices displayChoices();
[[nodiscard]] DisplayToggles displayToggles();
[[nodiscard]] std::vector<plugin_shared::ProcessingChoice> crossoverChoices();
void resetDisplayAppearance(juce::ValueTree& editorState);
}  // namespace esgrove::image_control
