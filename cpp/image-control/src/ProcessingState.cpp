/// Defines ImageControl's SoundSchema, its plugin identity, sound state versions, audition controls,
/// and preset library identity, and forwards ImageControl's sound state codecs to the shared ones with it.

#include "ProcessingState.h"

#include "Parameters.h"
#include "plugin-shared/state/ProcessingState.h"
#include "plugin-shared/state/SoundSchema.h"

#include <cstddef>
#include <memory>
#include <optional>
#include <utility>
#include <vector>

namespace esgrove::image_control
{
namespace
{
/// Sound state version written by this version, which added band routing.
constexpr int SOUND_STATE_VERSION {4};
/// First sound version with per-band channel routing.
constexpr int ROUTING_SOUND_STATE_VERSION {4};
/// First sound state version with the full-band parameters.
constexpr int FULL_BAND_SOUND_STATE_VERSION {2};
/// First sound state version with the phase mode and slope parameters.
constexpr int PHASE_SOUND_STATE_VERSION {3};

/// Builds the schema once, with the audition controls that never enter a stored sound.
plugin_shared::SoundSchema makeSoundSchema()
{
    std::vector<juce::String> audition {BYPASS_ID, DELTA_ID};
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        audition.push_back(soloParameterId(band));
    }
    plugin_shared::SoundSchema schema {
        .pluginIdentity = "com.esgrove.imagecontrol",
        .soundStateVersion = SOUND_STATE_VERSION,
        // Version-one states lack the full-band stage, which the unity gains and Width leave unchanged.
        .addedParameters = {
            {.id = FULL_MID_ID, .neutralValue = 0.0F, .version = FULL_BAND_SOUND_STATE_VERSION},
            {.id = FULL_SIDE_ID, .neutralValue = 0.0F, .version = FULL_BAND_SOUND_STATE_VERSION},
            {.id = FULL_WIDTH_ID, .neutralValue = 1.0F, .version = FULL_BAND_SOUND_STATE_VERSION},
            // Older states sound as linear-phase mode, whose slope is unused.
            {.id = PHASE_ID, .neutralValue = 0.0F, .version = PHASE_SOUND_STATE_VERSION},
            {.id = SLOPE_ID, .neutralValue = 0.0F, .version = PHASE_SOUND_STATE_VERSION},
        },
        .auditionParameters = std::move(audition),
        .presets = {
            .fileTag = "ImageControlPreset",
            .productName = "ImageControl",
            .libraryFolder = "esgrove/ImageControl/Presets",
            .lockName = "com.esgrove.imagecontrol.UserPresets.v1",
            .lockFolder = "Library/Caches/com.esgrove.imagecontrol",
        },
    };
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        for (const auto& parameterId :
             {swapParameterId(band), invertLeftParameterId(band), invertRightParameterId(band)})
        {
            schema.addedParameters.push_back(
                {.id = parameterId, .neutralValue = 0.0F, .version = ROUTING_SOUND_STATE_VERSION}
            );
        }
    }
    return schema;
}
}  // namespace

/// Returns ImageControl's sound identity and version history, built on first use and valid for the whole program.
const plugin_shared::SoundSchema& imageControlSoundSchema()
{
    static const auto schema = makeSoundSchema();
    return schema;
}

/// Writes ImageControl's version-one comparison state.
std::unique_ptr<juce::XmlElement> comparisonStateToXml(const ComparisonState& comparison)
{
    return plugin_shared::comparisonStateToXml(imageControlSoundSchema(), comparison);
}

/// Reads ImageControl's comparison state, validating both sounds against the parameters.
std::optional<ComparisonState> comparisonStateFromXml(
    const juce::XmlElement& root,
    const juce::AudioProcessorValueTreeState& parameters
)
{
    return plugin_shared::comparisonStateFromXml(imageControlSoundSchema(), root, parameters);
}

/// Writes ImageControl's preset provenance of both comparison slots.
std::unique_ptr<juce::XmlElement> presetProvenanceStateToXml(const PresetProvenanceSlots& slots)
{
    return plugin_shared::presetProvenanceStateToXml(imageControlSoundSchema(), slots);
}

/// Reads ImageControl's preset provenance, dropping slots that fail validation.
PresetProvenanceSlots presetProvenanceStateFromXml(
    const juce::XmlElement& root,
    const juce::AudioProcessorValueTreeState& parameters
)
{
    return plugin_shared::presetProvenanceStateFromXml(imageControlSoundSchema(), root, parameters);
}

/// Checks a provenance identity, name, and baselines against ImageControl's sound format.
bool validPresetProvenance(const PresetProvenance& provenance, const juce::AudioProcessorValueTreeState& parameters)
{
    return plugin_shared::validPresetProvenance(imageControlSoundSchema(), provenance, parameters);
}

/// Captures ImageControl's sound controls, or every parameter when soundOnly is false.
ProcessingSnapshot captureProcessingState(const juce::AudioProcessorValueTreeState& parameters, const bool soundOnly)
{
    return plugin_shared::captureProcessingState(imageControlSoundSchema(), parameters, soundOnly);
}

/// Writes an ImageControl sound state with the current version, or null for non-finite values.
std::unique_ptr<juce::XmlElement> processingStateToXml(const ProcessingSnapshot& snapshot)
{
    return plugin_shared::processingStateToXml(imageControlSoundSchema(), snapshot);
}

/// Reads an ImageControl sound state of any supported version as a complete validated sound.
std::optional<ProcessingSnapshot> processingStateFromXml(
    const juce::XmlElement& xml,
    const juce::AudioProcessorValueTreeState& parameters
)
{
    return plugin_shared::processingStateFromXml(imageControlSoundSchema(), xml, parameters);
}
}  // namespace esgrove::image_control
