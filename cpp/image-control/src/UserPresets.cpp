/// Implements UserPresets, ImageControl's user preset library in its native user folder.

#include "UserPresets.h"

#include "plugin-shared/state/PresetLibrary.h"
#include "ProcessingState.h"

#include <utility>

namespace esgrove::image_control
{
/// Uses ImageControl's native user preset folder, without touching disk.
UserPresets::UserPresets(const juce::AudioProcessorValueTreeState& parameterState) :
    UserPresets(parameterState, defaultDirectory())
{}

/// Allows isolated tests and caller-selected storage without changing process environment or plugin state.
UserPresets::UserPresets(const juce::AudioProcessorValueTreeState& parameterState, juce::File presetDirectory) :
    PresetLibrary(imageControlSoundSchema(), parameterState, std::move(presetDirectory))
{}

/// Chooses ImageControl's native user storage without enumerating or creating it.
juce::File UserPresets::defaultDirectory()
{
    return PresetLibrary::defaultDirectory(imageControlSoundSchema());
}
}  // namespace esgrove::image_control
