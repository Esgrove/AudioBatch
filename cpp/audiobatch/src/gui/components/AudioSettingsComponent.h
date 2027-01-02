/// Audio settings content combining JUCE device selection with the application's preview preferences.
/// The main view remains the preference authority, while this panel forwards view, checkbox, and loudness-axis changes
/// and reflects updates made through the Options menu.

#pragma once

#include "analysis/CacheLimits.h"
#include "gui/AudioBatchComponentState.h"
#include "serato/SeratoTagTypes.h"
#include "utils/OptionalRef.h"

#include <JuceHeader.h>

#include <functional>
#include <memory>

namespace audiobatch
{
[[nodiscard]] AudioPreviewPreferences loadAudioPreviewPreferences(const juce::PropertiesFile& settings);

[[nodiscard]] bool isValidLoudnessGraphLimitInput(const juce::String& text);
[[nodiscard]] bool isValidLoudnessGraphRange(double minimum, double maximum);
bool saveAudioPreviewPreferences(juce::PropertiesFile& settings, const AudioPreviewPreferences& preferences);
[[nodiscard]] bool shouldContinuePreviewPlayback(
    const AudioPreviewPreferences& preferences,
    bool wasPlaying,
    bool userSelection
);

[[nodiscard]] double getPreviewStartPositionSeconds(
    const AudioPreviewPreferences& preferences,
    utils::OptionalRef<const serato::Markers> markers,
    double durationSeconds
);

/// Scrollable settings content whose device controls can change height when the interface changes.
class AudioSettingsComponent final : public juce::Component, private juce::ComponentListener
{
public:
    explicit AudioSettingsComponent(juce::AudioDeviceManager& manager);

    ~AudioSettingsComponent() override;

    AudioSettingsComponent(const AudioSettingsComponent&) = delete;
    AudioSettingsComponent& operator=(const AudioSettingsComponent&) = delete;
    AudioSettingsComponent(AudioSettingsComponent&&) = delete;
    AudioSettingsComponent& operator=(AudioSettingsComponent&&) = delete;

    void setCacheLimits(const CacheLimits& limits);
    void setCacheLimitsChangedCallback(std::function<void(const CacheLimits&)> callback);
    void setPreferences(const AudioPreviewPreferences& preferences);
    void setPreferencesChangedCallback(std::function<void(const AudioPreviewPreferences&)> callback);

    // juce::Component
    void lookAndFeelChanged() override;
    void resized() override;

private:
    void applyThemeColours();
    void cacheLimitsChanged();
    void preferencesChanged();

    // juce::ComponentListener
    void componentMovedOrResized(juce::Component& component, bool moved, bool resized) override;

    /// Preferences reflected by the controls.
    AudioPreviewPreferences displayedPreferences;

    /// Cache limits reflected by the controls.
    CacheLimits displayedCacheLimits;

    /// Output device, rate and buffer size selector.
    juce::AudioDeviceSelectorComponent deviceSelector;
    /// Parent content outlives its borrowing viewport.
    juce::Component content;
    /// Frame of the theme setting.
    juce::GroupComponent appearanceGroup {"appearanceSettings", "Appearance"};
    /// Frame of the cache limits.
    juce::GroupComponent cacheGroup {"cacheSettings", "Cache"};
    /// Frame of the output device settings.
    juce::GroupComponent deviceGroup {"deviceSettings", "Audio interface and playback"};
    /// Frame of the source overload indicator settings.
    juce::GroupComponent overloadGroup {"overloadSettings", "Source overload indicators"};
    /// Frame of the preview preferences.
    juce::GroupComponent previewGroup {"previewSettings", "Preview preferences"};

    /// Source visualization and arrangement, synchronized with the Options menu.
    juce::ComboBox previewView;
    /// Caption of the source visualization selector.
    juce::Label previewViewLabel {"previewView", "Preview view"};
    /// Theme of the interface, synchronized with the Options menu.
    juce::ComboBox themeSelector;
    /// Caption of the theme selector.
    juce::Label themeLabel {"theme", "Theme"};

    /// Limit of the cached spectrograms, which the shared database stores instead of the preferences.
    juce::ComboBox spectrogramLimit;
    /// Caption of the spectrogram limit.
    juce::Label spectrogramLimitLabel {"spectrogramLimit", "Spectrograms"};
    /// Limit of the whole cache database.
    juce::ComboBox totalLimit;
    /// Caption of the limit of the whole cache.
    juce::Label totalLimitLabel {"totalLimit", "Total size"};

    /// Caption of the loudness axis top.
    juce::Label loudnessMaximumLabel {"loudnessMaximum", "Max (LUFS)"};
    /// Caption of the loudness axis bottom.
    juce::Label loudnessMinimumLabel {"loudnessMinimum", "Min (LUFS)"};
    /// Invalid-range explanation, empty while valid.
    juce::Label loudnessRangeError;
    /// Top of the loudness axis, in whole LUFS.
    juce::TextEditor loudnessMaximum;
    /// Bottom of the loudness axis, in whole LUFS.
    juce::TextEditor loudnessMinimum;

    /// Whether the Serato overview colours the waveform.
    juce::ToggleButton coloursToggle {"Serato waveform colours"};
    /// Whether processed audio is aligned with the file position by skipping the plugin chain latency.
    juce::ToggleButton compensationToggle {"Compensate plugin latency"};
    /// Whether playback carries over to a newly selected file, and to the next file when one ends.
    juce::ToggleButton continuationToggle {"Continue playback when changing files"};
    /// Whether the information panel shows estimates at the custom gain.
    juce::ToggleButton gainAdjustedMetricsToggle {"Show custom gain estimates"};
    /// Whether the preview shows the short-term loudness graph.
    juce::ToggleButton loudnessGraphToggle {"Show loudness graph"};
    /// Whether playback starts at a first cue point in the first half of the file.
    juce::ToggleButton playFromFirstCuePointToggle {"Play from first cue point"};
    /// Whether the preview plays through the plugin chain.
    juce::ToggleButton pluginToggle {"Preview plugin chain"};

    /// Whether enabled overload indicators extend as vertical lines across the preview.
    juce::ToggleButton overloadLinesToggle {"Overload vertical lines"};
    /// Whether the preview marks source sample overloads.
    juce::ToggleButton sampleOverloadsToggle {"Peak overloads"};
    /// Whether the preview marks source true peak overloads.
    juce::ToggleButton truePeakOverloadsToggle {"True-peak overloads"};

    /// Borrows the content while the dialog is shorter than its settings.
    juce::Viewport viewport;
    /// Receives user changes to the cache limits.
    std::function<void(const CacheLimits&)> onCacheLimitsChanged;
    /// Receives user changes to the preferences.
    std::function<void(const AudioPreviewPreferences&)> onPreferencesChanged;
    /// Independent native-window tooltips.
    std::unique_ptr<juce::TooltipWindow> tooltipWindow;

    /// Suppresses recursive layout notifications from the selector.
    bool layingOut {false};
};
}  // namespace audiobatch
