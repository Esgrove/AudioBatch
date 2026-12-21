/// Shares the headless host automation, state, and detached preset helpers of the A/B comparison tests.

#pragma once

#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "UserPresets.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_core/juce_core.h>

#include <functional>
#include <utility>

namespace esgrove::image_control::test
{
/// Runs one host request synchronously from a real parameter notification.
class ComparisonCallback final : public juce::AudioProcessorValueTreeState::Listener
{
public:
    /// Consumes the action before invoking it so nested save-triggered notifications cannot repeat it.
    void parameterChanged(const juce::String& /*parameterId*/, float /*value*/) override
    {
        if (auto const action = std::exchange(callback, {})) {
            action();
        }
    }

    /// One-shot host request owned by the enclosing test.
    std::function<void()> callback;
};

/// Applies unrecorded host-style output automation to a headless processor.
inline void setComparisonGain(ImageControlProcessor& processor, const float value)
{
    auto& parameter = *processor.getParameters().getParameter(OUTPUT_GAIN_ID);
    parameter.setValueNotifyingHost(parameter.convertTo0to1(value));
}

/// Returns the current output control in plain units.
inline float comparisonGain(ImageControlProcessor& processor)
{
    return processor.getParameters().getRawParameterValue(OUTPUT_GAIN_ID)->load();
}

/// Makes binary host state without opening an editor or traversing its bound settings tree.
inline juce::MemoryBlock comparisonState(ImageControlProcessor& processor)
{
    juce::MemoryBlock state;
    processor.getStateInformation(state);
    return state;
}

/// Creates a detached selection pointing at an absent file, proving host state never depends on library access.
inline UserPreset comparisonPreset(ImageControlProcessor& processor, const juce::String& name, const float gain)
{
    auto snapshot = processor.getSoundSnapshot();
    snapshot.at(OUTPUT_GAIN_ID) = gain;
    return {
        .file
        = juce::File::getSpecialLocation(juce::File::tempDirectory).getChildFile(juce::Uuid().toString() + ".xml"),
        .fingerprint = "detached-exact-revision",
        .id = juce::Uuid().toString(),
        .name = name,
        .snapshot = std::move(snapshot),
    };
}

/// Loads an explicit detached preset using one coherent restore generation and comparison slot.
inline bool loadComparisonPreset(ImageControlProcessor& processor, const UserPreset& preset)
{
    const auto presentation = processor.getPresetPresentation();
    return processor.loadUserPreset(preset, presentation.generation, presentation.comparisonSlot);
}
}  // namespace esgrove::image_control::test
