/// Declares UserPresets, ImageControl's user preset library,
/// which is the shared PresetLibrary with ImageControl's SoundSchema and default folder.

#pragma once

#include "plugin-shared/state/PresetLibrary.h"

#include <juce_audio_processors/juce_audio_processors.h>

namespace esgrove::image_control
{
using plugin_shared::UserPreset;
using plugin_shared::UserPresetIssue;
using plugin_shared::UserPresetListing;

/// ImageControl's sound preset library.
/// The immutable APVTS parameter layout must outlive the library and its operations.
class UserPresets final : public plugin_shared::PresetLibrary
{
public:
    explicit UserPresets(const juce::AudioProcessorValueTreeState& parameterState);
    UserPresets(const juce::AudioProcessorValueTreeState& parameterState, juce::File presetDirectory);

    static juce::File defaultDirectory();
};
}  // namespace esgrove::image_control
