/// libFuzzer harness for the versioned sound, comparison, and preset provenance state XML codecs.
/// Each input is XML text, as preset import and host restore read it from untrusted files and hosts.
/// Every accepted state must also serialize and parse again to the same values.

#include "ImageControlProcessor.h"
#include "ProcessingState.h"

#include <juce_core/juce_core.h>
#include <juce_events/juce_events.h>

#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <memory>
#include <optional>
#include <span>

namespace esgrove::image_control::fuzz
{
namespace
{
/// The JUCE runtime and the processor whose parameter layout validates every input.
struct FuzzContext final {
    /// Keeps JUCE initialized for the processor's value trees and parameter notifications.
    juce::ScopedJuceInitialiser_GUI juce;
    /// Supplies the real parameter layout, ranges, and sound parameter set.
    ImageControlProcessor processor;
};

/// Returns the context created on the first input.
/// libFuzzer calls the harness from one thread, so the processor is never shared between threads.
FuzzContext& fuzzContext()
{
    static FuzzContext context;
    return context;
}

/// Aborts when an accepted sound does not serialize and parse again to the same exact values.
void requireSoundRoundTrip(const ProcessingSnapshot& snapshot, const juce::AudioProcessorValueTreeState& parameters)
{
    const auto xml = processingStateToXml(snapshot);
    if (xml == nullptr) {
        std::abort();
    }
    const auto restored = processingStateFromXml(*xml, parameters);
    if (!restored || !sameProcessingState(*restored, snapshot)) {
        std::abort();
    }
}

/// Aborts when an accepted comparison does not serialize and parse again to the same sounds and selection.
void requireComparisonRoundTrip(const ComparisonState& comparison, const juce::AudioProcessorValueTreeState& parameters)
{
    juce::XmlElement root("ImageControl");
    root.addChildElement(comparisonStateToXml(comparison).release());
    const auto restored = comparisonStateFromXml(root, parameters);
    if (!restored || restored->active != comparison.active
        || !sameProcessingState(restored->slots[0], comparison.slots[0])
        || !sameProcessingState(restored->slots[1], comparison.slots[1]))
    {
        std::abort();
    }
}

/// Aborts when accepted provenance is invalid
/// or does not serialize and parse again to the same identities, names, and baselines.
void requireProvenanceRoundTrip(
    const PresetProvenanceSlots& slots,
    const juce::AudioProcessorValueTreeState& parameters
)
{
    juce::XmlElement root("ImageControl");
    root.addChildElement(presetProvenanceStateToXml(slots).release());
    const auto restored = presetProvenanceStateFromXml(root, parameters);
    for (std::size_t index = 0; index < slots.size(); ++index) {
        const auto& original = slots.at(index);
        const auto& reread = restored.at(index);
        if (!samePresetProvenance(original, reread)) {
            std::abort();
        }
        // Equal provenance has both slots filled or both empty.
        if (!original || !reread) {
            continue;
        }
        if (!validPresetProvenance(*original, parameters)
            || original->effectiveBaseline.has_value() != reread->effectiveBaseline.has_value()
            || (original->effectiveBaseline
                && !sameProcessingState(*original->effectiveBaseline, *reread->effectiveBaseline)))
        {
            std::abort();
        }
    }
}

/// Parses one input as XML and runs every state codec on the parsed root.
/// The root is tried both as a sound state and as a host state root with comparison and provenance siblings.
void fuzzStateDocument(const std::span<const std::uint8_t> input)
{
    const auto text = juce::MemoryBlock(input.data(), input.size()).toString();
    const auto xml = juce::parseXML(text);
    if (xml == nullptr) {
        return;
    }
    const auto& parameters = fuzzContext().processor.getParameters();
    if (const auto sound = processingStateFromXml(*xml, parameters)) {
        requireSoundRoundTrip(*sound, parameters);
    }
    if (const auto comparison = comparisonStateFromXml(*xml, parameters)) {
        requireComparisonRoundTrip(*comparison, parameters);
    }
    requireProvenanceRoundTrip(presetProvenanceStateFromXml(*xml, parameters), parameters);
}
}  // namespace
}  // namespace esgrove::image_control::fuzz

extern "C" int LLVMFuzzerTestOneInput(const std::uint8_t* data, std::size_t size);

/// libFuzzer entry point, called once for each generated input.
extern "C" int LLVMFuzzerTestOneInput(const std::uint8_t* data, const std::size_t size)
{
    esgrove::image_control::fuzz::fuzzStateDocument({data, size});
    return 0;
}
