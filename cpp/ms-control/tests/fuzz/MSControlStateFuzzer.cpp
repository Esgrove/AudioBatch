/// MSControlStateFuzzer,
/// the libFuzzer harness of MS Control's versioned sound, comparison, and preset provenance state XML codecs,
/// which the shared state code implements with MS Control's SoundSchema,
/// and of the two entry points that read them from untrusted hosts and files:
/// the host restore of MSControlProcessor and the preset import of its PresetLibrary.
/// Each input is XML text.
/// Every parsed document runs through the codecs, and one with the host state root through setStateInformation.
/// An input that names the preset file element is also written to a scratch file and imported as a preset.
/// Every accepted state must also serialize and parse again to the same values.
/// The state that a restored processor saves runs through the codecs too,
/// and every imported preset must carry the name and the sound of its file.

#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/state/PresetLibrary.h"
#include "plugin-shared/state/ProcessingState.h"
#include "plugin-shared/state/SoundSchema.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_core/juce_core.h>
#include <juce_events/juce_events.h>

#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <memory>
#include <optional>
#include <span>

namespace esgrove::ms_control::fuzz
{
namespace
{
/// A directory of this process below the system's temporary directory,
/// deleted with its contents when the process exits normally.
/// It holds the file that a preset import reads and the folder of the preset library that receives it.
class ScratchDirectory final
{
public:
    /// Creates the directory under a unique name, so concurrent fuzzing processes never share preset files.
    ScratchDirectory() :
        directory(
            juce::File::getSpecialLocation(juce::File::tempDirectory)
                .getChildFile("MSControlStateFuzzer-" + juce::Uuid().toString())
        )
    {
        directory.createDirectory();
    }

    /// Deletes the directory and everything that the imports left in it.
    ~ScratchDirectory()
    {
        directory.deleteRecursively();
    }

    ScratchDirectory(const ScratchDirectory&) = delete;
    ScratchDirectory(ScratchDirectory&&) = delete;
    ScratchDirectory& operator=(const ScratchDirectory&) = delete;
    ScratchDirectory& operator=(ScratchDirectory&&) = delete;

    /// Returns a path directly inside the directory, without creating it.
    [[nodiscard]] juce::File child(const juce::String& name) const
    {
        return directory.getChildFile(name);
    }

private:
    /// Absolute path of the directory.
    juce::File directory;
};

/// The JUCE runtime, the processors, and the scratch files that every input shares.
struct FuzzContext final {
    /// Saves the state of the new restore target, which a host restore resets it to.
    FuzzContext()
    {
        restored.getStateInformation(defaultState);
    }

    /// Keeps JUCE initialized for the processors' value trees and parameter notifications.
    juce::ScopedJuceInitialiser_GUI juce;
    /// Supplies the real parameter layout, ranges, and sound parameter set. No input changes it.
    MSControlProcessor processor;
    /// Receives every host restore.
    MSControlProcessor restored;
    /// Saved host state of a new processor.
    juce::MemoryBlock defaultState;
    /// Holds the preset import source and the preset library folder.
    ScratchDirectory scratch;
};

/// Returns the context created on the first input.
/// libFuzzer calls the harness from one thread, so the processors are never shared between threads.
FuzzContext& fuzzContext()
{
    static FuzzContext context;
    return context;
}

/// Aborts when an accepted sound does not serialize and parse again to the same exact values.
void requireSoundRoundTrip(
    const plugin_shared::ProcessingSnapshot& snapshot,
    const juce::AudioProcessorValueTreeState& parameters
)
{
    const auto xml = plugin_shared::processingStateToXml(msControlSoundSchema(), snapshot);
    if (xml == nullptr) {
        std::abort();
    }
    const auto restored = plugin_shared::processingStateFromXml(msControlSoundSchema(), *xml, parameters);
    if (!restored || !plugin_shared::sameProcessingState(*restored, snapshot)) {
        std::abort();
    }
}

/// Aborts when an accepted comparison does not serialize and parse again to the same sounds and selection.
void requireComparisonRoundTrip(
    const plugin_shared::ComparisonState& comparison,
    const juce::AudioProcessorValueTreeState& parameters
)
{
    juce::XmlElement root("MSControl");
    root.addChildElement(plugin_shared::comparisonStateToXml(msControlSoundSchema(), comparison).release());
    const auto restored = plugin_shared::comparisonStateFromXml(msControlSoundSchema(), root, parameters);
    if (!restored || restored->active != comparison.active
        || !plugin_shared::sameProcessingState(restored->slots[0], comparison.slots[0])
        || !plugin_shared::sameProcessingState(restored->slots[1], comparison.slots[1]))
    {
        std::abort();
    }
}

/// Aborts when accepted provenance is invalid
/// or does not serialize and parse again to the same identities, names, and baselines.
void requireProvenanceRoundTrip(
    const plugin_shared::PresetProvenanceSlots& slots,
    const juce::AudioProcessorValueTreeState& parameters
)
{
    juce::XmlElement root("MSControl");
    root.addChildElement(plugin_shared::presetProvenanceStateToXml(msControlSoundSchema(), slots).release());
    const auto restored = plugin_shared::presetProvenanceStateFromXml(msControlSoundSchema(), root, parameters);
    for (std::size_t index = 0; index < slots.size(); ++index) {
        const auto& original = slots.at(index);
        const auto& reread = restored.at(index);
        if (!plugin_shared::samePresetProvenance(original, reread)) {
            std::abort();
        }
        // Equal provenance has both slots filled or both empty.
        if (!original || !reread) {
            continue;
        }
        if (!plugin_shared::validPresetProvenance(msControlSoundSchema(), *original, parameters)
            || original->effectiveBaseline.has_value() != reread->effectiveBaseline.has_value()
            || (original->effectiveBaseline
                && !plugin_shared::sameProcessingState(*original->effectiveBaseline, *reread->effectiveBaseline)))
        {
            std::abort();
        }
    }
}

/// Restores a saved host state as a host does. The harness thread owns the JUCE runtime,
/// so the restore also applies the editor settings before it returns.
void restoreHostState(MSControlProcessor& processor, const juce::MemoryBlock& state)
{
    processor.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
}

/// Runs every state codec on one parsed document.
/// The root is tried both as a sound state and as a host state root with comparison and provenance siblings.
void fuzzStateCodecs(const juce::XmlElement& xml)
{
    const auto& parameters = fuzzContext().processor.getParameters();
    if (const auto sound = plugin_shared::processingStateFromXml(msControlSoundSchema(), xml, parameters)) {
        requireSoundRoundTrip(*sound, parameters);
    }
    if (const auto comparison = plugin_shared::comparisonStateFromXml(msControlSoundSchema(), xml, parameters)) {
        requireComparisonRoundTrip(*comparison, parameters);
    }
    requireProvenanceRoundTrip(
        plugin_shared::presetProvenanceStateFromXml(msControlSoundSchema(), xml, parameters), parameters
    );
}

/// Saves the host state of the restore target and runs the state codecs on it, as on a fuzzed document.
/// Aborts when the saved state does not decode to the host state root.
juce::MemoryBlock saveHostState()
{
    auto& context = fuzzContext();
    juce::MemoryBlock saved;
    context.restored.getStateInformation(saved);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(saved.getData(), static_cast<int>(saved.getSize()));
    if (xml == nullptr || !xml->hasTagName(context.restored.getParameters().state.getType().toString())) {
        std::abort();
    }
    fuzzStateCodecs(*xml);
    return saved;
}

/// Runs one document with the host state root through the real host restore, in the binary form that hosts keep.
/// A restore of the default state comes first, to limit what the documents before this one leave behind.
/// The processor then saves its state and restores that state again, as a host does with a project.
/// The two saved states are not compared,
/// because a restore rounds a changed parameter through its normalized value.
void fuzzHostRestore(const juce::XmlElement& xml)
{
    auto& context = fuzzContext();
    juce::MemoryBlock state;
    juce::AudioProcessor::copyXmlToBinary(xml, state);
    restoreHostState(context.restored, context.defaultState);
    restoreHostState(context.restored, state);
    const auto saved = saveHostState();
    restoreHostState(context.restored, context.defaultState);
    restoreHostState(context.restored, saved);
    saveHostState();
}

/// Imports one input as a preset file through the real preset library, which reads it from disk.
/// An imported preset must carry the name and the sound of the document.
/// The library then removes it again, so every input meets an empty library.
/// A busy library lock or an unwritable scratch file says nothing about the input, so both only skip it.
void fuzzPresetImport(const std::span<const std::uint8_t> input, const juce::String& text)
{
    auto& context = fuzzContext();
    const auto& parameters = context.processor.getParameters();
    const auto source = context.scratch.child("import.xml");
    if (!source.replaceWithData(input.data(), input.size())) {
        return;
    }
    const auto folder = context.scratch.child("library");
    const plugin_shared::PresetLibrary library(msControlSoundSchema(), parameters, folder);
    const auto imported = library.importPreset(source);
    if (!imported) {
        return;
    }
    // The library reads the same text without the blanks around it.
    const auto xml = juce::parseXML(text.trim());
    if (xml == nullptr || xml->getNumChildElements() != 1) {
        std::abort();
    }
    const auto sound
        = plugin_shared::processingStateFromXml(msControlSoundSchema(), *xml->getChildElement(0), parameters);
    if (!sound || !plugin_shared::sameProcessingState(*sound, imported->snapshot)
        || imported->name != xml->getStringAttribute("name"))
    {
        std::abort();
    }
    if (library.remove(*imported).failed()) {
        folder.deleteRecursively();
    }
}

/// Parses one input as XML and runs every state codec on the parsed root.
/// A host state root also runs through the host restore,
/// and an input that names the preset file element through the preset import, whether or not it parses.
void fuzzStateDocument(const std::span<const std::uint8_t> input)
{
    const auto text = juce::MemoryBlock(input.data(), input.size()).toString();
    if (text.contains("<" + msControlSoundSchema().presets.fileTag)) {
        fuzzPresetImport(input, text);
    }
    const auto xml = juce::parseXML(text);
    if (xml == nullptr) {
        return;
    }
    fuzzStateCodecs(*xml);
    if (xml->hasTagName(fuzzContext().processor.getParameters().state.getType().toString())) {
        fuzzHostRestore(*xml);
    }
}
}  // namespace
}  // namespace esgrove::ms_control::fuzz

extern "C" int LLVMFuzzerTestOneInput(const std::uint8_t* data, std::size_t size);

/// libFuzzer entry point, called once for each generated input.
extern "C" int LLVMFuzzerTestOneInput(const std::uint8_t* data, const std::size_t size)
{
    esgrove::ms_control::fuzz::fuzzStateDocument({data, size});
    return 0;
}
