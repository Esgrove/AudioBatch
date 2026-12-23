/// Declares ImageControl's SoundSchema and the sound state codecs that read and write it,
/// and re-exports the shared sound snapshot vocabulary that ImageControl uses.
/// The codecs forward to the shared implementations in shared/state/ProcessingState.h with ImageControl's schema.

#pragma once

#include "plugin-shared/state/ProcessingState.h"
#include "plugin-shared/state/SoundSchema.h"

#include <juce_audio_processors/juce_audio_processors.h>

#include <memory>
#include <optional>

namespace esgrove::image_control
{
using plugin_shared::advancePresetRecallBaseline;
using plugin_shared::ComparisonState;
using plugin_shared::matchesRecalledProcessingState;
using plugin_shared::PresetProvenance;
using plugin_shared::PresetProvenanceSlots;
using plugin_shared::ProcessingSnapshot;
using plugin_shared::processingStateAfterRecall;
using plugin_shared::samePresetProvenance;
using plugin_shared::sameProcessingState;

[[nodiscard]] const plugin_shared::SoundSchema& imageControlSoundSchema();

[[nodiscard]] std::unique_ptr<juce::XmlElement> comparisonStateToXml(const ComparisonState& comparison);
[[nodiscard]] std::optional<ComparisonState> comparisonStateFromXml(
    const juce::XmlElement& root,
    const juce::AudioProcessorValueTreeState& parameters
);
[[nodiscard]] std::unique_ptr<juce::XmlElement> presetProvenanceStateToXml(const PresetProvenanceSlots& slots);
[[nodiscard]] PresetProvenanceSlots presetProvenanceStateFromXml(
    const juce::XmlElement& root,
    const juce::AudioProcessorValueTreeState& parameters
);
[[nodiscard]] bool validPresetProvenance(
    const PresetProvenance& provenance,
    const juce::AudioProcessorValueTreeState& parameters
);

[[nodiscard]] ProcessingSnapshot captureProcessingState(
    const juce::AudioProcessorValueTreeState& parameters,
    bool soundOnly = true
);
[[nodiscard]] std::unique_ptr<juce::XmlElement> processingStateToXml(const ProcessingSnapshot& snapshot);
[[nodiscard]] std::optional<ProcessingSnapshot> processingStateFromXml(
    const juce::XmlElement& xml,
    const juce::AudioProcessorValueTreeState& parameters
);
}  // namespace esgrove::image_control
