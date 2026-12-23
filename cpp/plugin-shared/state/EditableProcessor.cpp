/// Implements EditableProcessor: the parameter tree, local undo, A/B comparison, preset provenance,
/// and the host state save and restore that ImageControl and MS Control share.

#include "plugin-shared/state/EditableProcessor.h"

#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/state/PresetLibrary.h"
#include "plugin-shared/state/ProcessingState.h"
#include "plugin-shared/state/SoundSchema.h"
#include <initializer_list>

#include <algorithm>
#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>
#include <mutex>
#include <optional>
#include <utility>

namespace esgrove::plugin_shared
{
namespace
{
/// Independent optional host-state siblings must never reach the APVTS parameter tree.
constexpr auto COMPARISON_STATE_TAG {"ComparisonState"};
constexpr auto PRESET_PROVENANCE_STATE_TAG {"PresetProvenanceState"};

/// Captures a detached host parameter tree, including defaults for parameters absent from legacy state.
/// Unlike reading atomics, this also sees the complete target during a synchronous reentrant restore save.
ProcessingSnapshot soundFromParameterTree(
    const SoundSchema& schema,
    const juce::ValueTree& state,
    const juce::AudioProcessorValueTreeState& parameters
)
{
    auto snapshot = captureProcessingState(schema, parameters);
    for (auto& [parameterId, value] : snapshot) {
        const auto* parameter = parameters.getParameter(parameterId);
        const auto child = state.getChildWithProperty("id", parameterId);
        value = child.isValid() ? static_cast<float>(child.getProperty("value"))
                                : parameter->convertFrom0to1(parameter->getDefaultValue());
    }
    return snapshot;
}

/// Copies a detached editor tree into plain bytes that can cross threads without sharing a live ValueTree.
juce::MemoryBlock serializeEditorState(const juce::ValueTree& state)
{
    juce::MemoryBlock snapshot;
    {
        juce::MemoryOutputStream stream(snapshot, false);
        state.writeToStream(stream);
    }
    return snapshot;
}

/// Returns whether this is the actual message thread, without creating a MessageManager on a host worker.
bool isMessageThread()
{
    const auto* manager = juce::MessageManager::getInstanceWithoutCreating();
    return manager != nullptr && manager->isThisTheMessageThread();
}

/// Replaces invalid saved numeric values with the current finite value before APVTS normalizes them.
/// Missing parameters are explicitly filled with declared defaults, even when restoring onto an edited instance.
void sanitizeParameterState(
    const SoundSchema& schema,
    juce::ValueTree state,
    const juce::AudioProcessorValueTreeState& parameters
)
{
    for (auto child : state) {
        if (const auto* parameter = parameters.getParameter(child.getProperty("id").toString())) {
            const auto text = child.getProperty("value").toString().trim().toStdString();
            const float value = parseFiniteFloat(text, true).value_or(plainValue(*parameter));
            child.setProperty("value", static_cast<double>(value), nullptr);
        }
    }
    // APVTS preserves current raw values for missing children on a reused instance.
    // Insert declared defaults explicitly.
    for (const auto& [parameterId, unused] : captureProcessingState(schema, parameters, false)) {
        juce::ignoreUnused(unused);
        if (!state.getChildWithProperty("id", parameterId).isValid()) {
            const auto* parameter = parameters.getParameter(parameterId);
            juce::ValueTree child("PARAM");
            child.setProperty("id", parameterId, nullptr);
            child.setProperty(
                "value", static_cast<double>(parameter->convertFrom0to1(parameter->getDefaultValue())), nullptr
            );
            state.appendChild(child, nullptr);
        }
    }
}

/// Returns the sound state version a host parameter tree was saved with, which the tree does not record:
/// the version before the earliest added parameter it lacks, or the current version when it has them all.
/// APVTS writes every parameter, so only a tree of an older version lacks one.
/// It reads the tree as the host saved it, before sanitizeParameterState fills the missing parameters in.
int parameterTreeSoundVersion(const SoundSchema& schema, const juce::ValueTree& state)
{
    int version = schema.soundStateVersion;
    for (const auto& added : schema.addedParameters) {
        if (!state.getChildWithProperty("id", juce::String(added.id)).isValid()) {
            version = std::min(version, added.version - 1);
        }
    }
    return version;
}

/// Applies the schema's migration of older sounds to a sanitized host parameter tree of an older version,
/// so a restored project and a preset of the same age turn into the same current values.
/// The children of a ValueTree are shared handles, so the writes reach the tree of the caller.
void migrateParameterState(
    const SoundSchema& schema,
    const juce::ValueTree& state,
    const juce::AudioProcessorValueTreeState& parameters,
    const int version
)
{
    if (version >= schema.soundStateVersion || schema.migrateOlderSound == nullptr) {
        return;
    }
    auto sound = soundFromParameterTree(schema, state, parameters);
    schema.migrateOlderSound(sound, version);
    for (const auto& [parameterId, value] : sound) {
        if (auto child = state.getChildWithProperty("id", parameterId); child.isValid()) {
            child.setProperty("value", static_cast<double>(value), nullptr);
        }
    }
}

/// Predicts APVTS's accepted raw values without writing any live parameter or sending host notifications.
/// Keep this detached publication separate from the requested tree: skew conversions can round on each recall.
juce::ValueTree acceptedParameterState(
    const juce::ValueTree& requested,
    const juce::AudioProcessorValueTreeState& parameters
)
{
    auto accepted = requested.createCopy();
    for (auto child : accepted) {
        const auto parameterId = child.getProperty("id").toString();
        if (const auto* parameter = parameters.getParameter(parameterId)) {
            const auto current = parameters.getRawParameterValue(parameterId)->load(std::memory_order_relaxed);
            const auto requestedValue = static_cast<float>(child.getProperty("value"));
            auto readback = current;
            // APVTS skips approximately equal writes and retains its existing atomic readback on equal notifications.
            if (!juce::approximatelyEqual(requestedValue, current)) {
                const auto stored = parameter->convertFrom0to1(parameter->convertTo0to1(requestedValue));
                const auto converted = parameter->convertFrom0to1(parameter->convertTo0to1(stored));
                if (!juce::approximatelyEqual(converted, current)) {
                    readback = converted;
                }
            }
            child.setProperty("value", static_cast<double>(readback), nullptr);
        }
    }
    return accepted;
}
}  // namespace

/// Creates the parameter tree from the plugin's layout and the editor settings from its fixed defaults,
/// with A and B both holding the default sound.
EditableProcessor::EditableProcessor(
    const BusesProperties& buses,
    const juce::Identifier& parameterTreeTag,
    juce::AudioProcessorValueTreeState::ParameterLayout layout,
    juce::ValueTree editorDefaults,
    const SoundSchema& soundSchema
) :
    AudioProcessor(buses),
    schema(soundSchema),
    stateTag(parameterTreeTag),
    editorStateDefaults(std::move(editorDefaults)),
    parameters(*this, nullptr, parameterTreeTag, std::move(layout)),
    editorState(editorStateDefaults.createCopy()),
    history(parameters)
{
    editorStateSnapshot = serializeEditorState(editorState);
    history.setStateMutex(stateInformationMutex);
    history.setMetadataChangedCallback([this] { notifyComparisonChanged(); });
    history.setReplayCallback([this](const ProcessingSnapshot& target) {
        auto& provenance = presetProvenance.at(static_cast<std::size_t>(activeComparisonSlot));
        if (provenance) {
            advancePresetRecallBaseline(*provenance, target, parameters);
        }
    });
    comparisonSlots.fill(captureProcessingState(schema, parameters));
    editorState.addListener(this);
    if (parameters.getParameter(PHASE_ID) != nullptr) {
        parameters.addParameterListener(PHASE_ID, this);
        startTimer(LATENCY_POLL_MILLISECONDS);
    }
}

/// Cancels queued editor restores and stops listening to the editor settings.
/// As with the editor and audio callbacks, the host must finish any in-flight callback before destruction.
EditableProcessor::~EditableProcessor()
{
    stopTimer();
    cancelPendingUpdate();
    editorState.removeListener(this);
    parameters.removeParameterListener(PHASE_ID, this);
}

/// Returns the plugin's sound identity and version history.
const SoundSchema& EditableProcessor::getSoundSchema() const noexcept
{
    return schema;
}

/// Returns the parameter tree for reading, such as a derived processor's bypass parameter.
const juce::AudioProcessorValueTreeState& EditableProcessor::getParameters() const
{
    return parameters;
}

/// Returns the parameter tree, for the editor's attachments.
juce::AudioProcessorValueTreeState& EditableProcessor::getParameters()
{
    return parameters;
}

/// Returns the processor-owned history for explicit message-thread control adapters.
ParameterHistory& EditableProcessor::getHistory()
{
    return history;
}

/// Captures the current sound, including headless host automation but excluding audition and editor controls.
ProcessingSnapshot EditableProcessor::getSoundSnapshot()
{
    const std::scoped_lock stateLock(stateInformationMutex);
    return applyingParameterRestore ? soundFromParameterTree(schema, restoredParameterTarget, parameters)
                                    : captureProcessingState(schema, parameters);
}

/// Captures active-slot presentation as one detached unit, without reading the preset library or live editor tree.
PresetPresentation EditableProcessor::getPresetPresentation()
{
    const std::scoped_lock stateLock(stateInformationMutex);
    const auto index = static_cast<std::size_t>(activeComparisonSlot);
    auto sound = applyingParameterRestore ? soundFromParameterTree(schema, restoredParameterTarget, parameters)
                                          : captureProcessingState(schema, parameters);
    const auto& provenance = presetProvenance.at(index);
    const auto modified = provenance
        && (provenance->effectiveBaseline ? !sameProcessingState(sound, *provenance->effectiveBaseline)
                                          : !matchesRecalledProcessingState(sound, provenance->baseline, parameters));
    return {
        .sound = std::move(sound),
        .provenance = provenance,
        .selection = selectedUserPresets.at(index),
        .generation = history.generation(),
        .comparisonSlot = activeComparisonSlot,
        .modified = modified,
    };
}

/// Returns durable active-slot provenance even when its library file is missing or has changed externally.
std::optional<PresetProvenance> EditableProcessor::getPresetProvenance() const
{
    const std::scoped_lock stateLock(stateInformationMutex);
    return presetProvenance.at(static_cast<std::size_t>(activeComparisonSlot));
}

/// Returns only the transient exact library revision, never reconstructed implicitly from host metadata.
std::optional<UserPreset> EditableProcessor::getSelectedUserPreset() const
{
    const std::scoped_lock stateLock(stateInformationMutex);
    return selectedUserPresets.at(static_cast<std::size_t>(activeComparisonSlot));
}

/// Commits an explicit preset save, update, rename, or removal without changing the sound or undo history.
/// True durable metadata changes dirty the host. An exact revision refresh alone does not.
/// The caller's restore generation and slot must still match before any metadata is changed.
bool EditableProcessor::setSelectedUserPreset(
    std::optional<UserPreset> preset,
    const std::uint64_t generation,
    const int comparisonSlot
)
{
    const std::scoped_lock stateLock(stateInformationMutex);
    if (generation != history.generation() || comparisonSlot != activeComparisonSlot || applyingSoundCommand
        || applyingParameterRestore || history.isEditing() || history.isReplaying())
    {
        return false;
    }
    std::optional<PresetProvenance> provenance;
    if (preset) {
        provenance = PresetProvenance {
            .id = preset->id,
            .name = preset->name,
            .baseline = preset->snapshot,
            .effectiveBaseline = processingStateAfterRecall(preset->snapshot, parameters),
        };
        if (!validPresetProvenance(schema, *provenance, parameters)) {
            return false;
        }
    }
    const juce::ScopedValueSetter<bool> guard(applyingSoundCommand, true);
    const auto index = static_cast<std::size_t>(activeComparisonSlot);
    const bool changed = !samePresetProvenance(presetProvenance.at(index), provenance);
    presetProvenance.at(index) = std::move(provenance);
    selectedUserPresets.at(index) = std::move(preset);
    if (changed) {
        notifyComparisonChanged();
    }
    return generation == history.generation();
}

/// Applies an already synchronous explicit selection. Asynchronous completions use the checked overload.
void EditableProcessor::setSelectedUserPreset(std::optional<UserPreset> preset)
{
    const std::scoped_lock stateLock(stateInformationMutex);
    juce::ignoreUnused(setSelectedUserPreset(std::move(preset), history.generation(), activeComparisonSlot));
}

/// Reconnects only an explicitly resolved exact library revision, preserving the saved name and modified baseline.
/// Detaching a stale binding or reconnecting the same UUID never changes sound, history, or host dirty state.
bool EditableProcessor::reconnectSelectedUserPreset(
    std::optional<UserPreset> preset,
    const std::uint64_t generation,
    const int comparisonSlot
)
{
    const std::scoped_lock stateLock(stateInformationMutex);
    if (generation != history.generation() || comparisonSlot != activeComparisonSlot || applyingSoundCommand
        || applyingParameterRestore || history.isEditing() || history.isReplaying())
    {
        return false;
    }
    const auto index = static_cast<std::size_t>(activeComparisonSlot);
    const auto& provenance = presetProvenance.at(index);
    if (preset
        && (!provenance || preset->id != provenance->id
            || !validPresetProvenance(
                schema,
                {
                    .id = preset->id,
                    .name = preset->name,
                    .baseline = preset->snapshot,
                    .effectiveBaseline = std::nullopt,
                },
                parameters
            )))
    {
        return false;
    }
    selectedUserPresets.at(index) = std::move(preset);
    return true;
}

/// Publishes an explicit rename and actual file revision together while retaining the slot's immutable baseline.
/// Requires the same durable identity and current restore/slot context. No sound or history is changed.
bool EditableProcessor::renameSelectedUserPreset(
    const UserPreset& preset,
    const std::uint64_t generation,
    const int comparisonSlot
)
{
    const std::scoped_lock stateLock(stateInformationMutex);
    if (generation != history.generation() || comparisonSlot != activeComparisonSlot || applyingSoundCommand
        || applyingParameterRestore || history.isEditing() || history.isReplaying()
        || !validPresetProvenance(
            schema,
            {.id = preset.id, .name = preset.name, .baseline = preset.snapshot, .effectiveBaseline = std::nullopt},
            parameters
        ))
    {
        return false;
    }
    auto& provenance = presetProvenance.at(static_cast<std::size_t>(activeComparisonSlot));
    if (!provenance || provenance->id != preset.id) {
        return false;
    }
    const juce::ScopedValueSetter<bool> guard(applyingSoundCommand, true);
    const auto changed = provenance->name != preset.name;
    provenance->name = preset.name;
    selectedUserPresets.at(static_cast<std::size_t>(activeComparisonSlot)) = preset;
    if (changed) {
        notifyComparisonChanged();
    }
    return history.generation() == generation;
}

/// Installs durable provenance and the exact selection before any synchronous parameter notification.
/// Only sound deltas enter undo, so undoing recall retains the selected preset's baseline and modified indicator.
/// A restore from a parameter or dirty callback wins and invalidates every remaining part of this command.
bool EditableProcessor::loadUserPreset(
    const UserPreset& preset,
    const std::uint64_t generation,
    const int comparisonSlot
)
{
    const std::scoped_lock stateLock(stateInformationMutex);
    const PresetProvenance provenance {
        .id = preset.id,
        .name = preset.name,
        .baseline = preset.snapshot,
        .effectiveBaseline = processingStateAfterRecall(preset.snapshot, parameters),
    };
    if (generation != history.generation() || comparisonSlot != activeComparisonSlot || applyingSoundCommand
        || applyingParameterRestore || history.isEditing() || history.isReplaying()
        || !validPresetProvenance(schema, provenance, parameters))
    {
        return false;
    }
    const juce::ScopedValueSetter<bool> guard(applyingSoundCommand, true);
    const auto index = static_cast<std::size_t>(activeComparisonSlot);
    const bool changed = !samePresetProvenance(presetProvenance.at(index), provenance);
    presetProvenance.at(index) = provenance;
    selectedUserPresets.at(index) = preset;
    history.beginEdit("Load preset " + preset.name);
    const auto applied = applySoundSnapshot(preset.snapshot, generation);
    history.endEdit();
    if (applied && history.generation() == generation && changed) {
        notifyComparisonChanged();
    }
    return applied && history.generation() == generation;
}

/// Returns the selected persistent comparison slot without touching the message-thread editor tree.
int EditableProcessor::getActiveComparisonSlot() const
{
    const std::scoped_lock stateLock(stateInformationMutex);
    return activeComparisonSlot;
}

/// Switches sounds as one local delta command, refreshing the outgoing slot from live automation first.
/// Metadata is committed before parameter notifications so reentrant host saves observe the new selection.
bool EditableProcessor::selectComparisonSlot(const int slot)
{
    const std::scoped_lock stateLock(stateInformationMutex);
    if (slot < 0 || slot > 1 || slot == activeComparisonSlot || applyingSoundCommand || applyingParameterRestore
        || history.isEditing() || history.isReplaying())
    {
        return false;
    }
    const juce::ScopedValueSetter<bool> guard(applyingSoundCommand, true);
    const auto generation = history.generation();
    const auto previous = activeComparisonSlot;
    comparisonSlots.at(static_cast<std::size_t>(previous)) = captureProcessingState(schema, parameters);
    const auto target = comparisonSlots.at(static_cast<std::size_t>(slot));
    auto& provenance = presetProvenance.at(static_cast<std::size_t>(slot));
    if (provenance) {
        advancePresetRecallBaseline(*provenance, target, parameters);
    }
    history.beginEdit(slot == 0 ? "Switch to A" : "Switch to B");
    history.setMetadataChange([this, previous, slot](const bool undo) {
        comparisonSlots.at(static_cast<std::size_t>(activeComparisonSlot)) = captureProcessingState(schema, parameters);
        activeComparisonSlot = undo ? previous : slot;
    });
    activeComparisonSlot = slot;
    const auto applied = applySoundSnapshot(target, generation);
    history.endEdit();
    return applied && history.generation() == generation;
}

/// Copies the active live sound to the inactive slot without sending any parameter writes.
/// Undo patches only the destination slot, retaining subsequent unrelated sound or editor changes.
bool EditableProcessor::copyComparisonToOtherSlot()
{
    const std::scoped_lock stateLock(stateInformationMutex);
    if (applyingSoundCommand || applyingParameterRestore || history.isEditing() || history.isReplaying()) {
        return false;
    }
    const juce::ScopedValueSetter<bool> guard(applyingSoundCommand, true);
    const auto generation = history.generation();
    const auto source = captureProcessingState(schema, parameters);
    comparisonSlots.at(static_cast<std::size_t>(activeComparisonSlot)) = source;
    const auto destination = static_cast<std::size_t>(1 - activeComparisonSlot);
    const auto previous = comparisonSlots.at(destination);
    if (sameProcessingState(previous, source)) {
        return false;
    }
    history.beginEdit(activeComparisonSlot == 0 ? "Copy A to B" : "Copy B to A");
    history.setMetadataChange([this, destination, previous, source](const bool undo) {
        comparisonSlots.at(destination) = undo ? previous : source;
    });
    comparisonSlots.at(destination) = source;
    history.endEdit();
    return history.generation() == generation;
}

/// Recalls a validated portable sound as one chronological history command, preserving audition and editor settings.
/// A complete finite in-range set is mandatory. Only changed parameters notify the host.
bool EditableProcessor::loadSoundSnapshot(const ProcessingSnapshot& snapshot, const juce::String& description)
{
    const std::scoped_lock stateLock(stateInformationMutex);
    if (applyingSoundCommand || applyingParameterRestore || history.isEditing() || history.isReplaying()) {
        return false;
    }
    const auto document = processingStateToXml(schema, snapshot);
    if (document == nullptr) {
        return false;
    }
    const auto validated = processingStateFromXml(schema, *document, parameters);
    if (!validated) {
        return false;
    }
    if (sameProcessingState(captureProcessingState(schema, parameters), *validated)) {
        return true;
    }
    const juce::ScopedValueSetter<bool> guard(applyingSoundCommand, true);
    const auto generation = history.generation();
    history.beginEdit(description);
    const auto applied = applySoundSnapshot(*validated, generation);
    history.endEdit();
    return applied && history.generation() == generation;
}

/// Sends balanced gestures only for the target's changed IDs, recording each before its first local write.
/// Synchronous host restore aborts remaining writes so its new state cannot be overwritten by stale command work.
bool EditableProcessor::applySoundSnapshot(const ProcessingSnapshot& snapshot, const std::uint64_t generation)
{
    for (const auto& [parameterId, value] : snapshot) {
        if (history.generation() != generation) {
            return false;
        }
        auto* parameter = parameters.getParameter(parameterId);
        if (parameter == nullptr || juce::exactlyEqual(plainValue(*parameter), value)) {
            continue;
        }
        history.touch(parameterId);
        parameter->beginChangeGesture();
        if (history.generation() == generation) {
            parameter->setValueNotifyingHost(parameter->convertTo0to1(value));
        }
        parameter->endChangeGesture();
    }
    return history.generation() == generation;
}

/// Marks persistent A/B metadata dirty after a complete original, undo, or redo command, never from the audio thread.
void EditableProcessor::notifyComparisonChanged()
{
    updateHostDisplay(juce::AudioProcessorListener::ChangeDetails().withNonParameterStateChanged(true));
}

/// Returns the identity-stable editor settings, applying queued restores before message-thread access.
/// The returned tree and every copy or property Value bound to it may only be used on the message thread.
juce::ValueTree& EditableProcessor::getEditorState()
{
    jassert(isMessageThread());
    if (!restoringState) {
        handleUpdateNowIfNeeded();
        // The worker can publish a snapshot immediately before it posts the async notification.
        applyPendingEditorState();
    }
    return editorState;
}

/// Saves the thread-safe parameter copy and detached editor snapshot, including unapplied restores.
/// Host save/restore calls serialize with each other, but never wait for message-thread dispatch.
/// Like APVTS copyState, this allocates and locks and is not suitable for the realtime audio callback.
void EditableProcessor::getStateInformation(juce::MemoryBlock& destinationData)
{
    const std::scoped_lock stateLock(stateInformationMutex);
    const auto state = applyingParameterRestore ? restoredParameterTarget.createCopy() : parameters.copyState();
    comparisonSlots.at(static_cast<std::size_t>(activeComparisonSlot))
        = soundFromParameterTree(schema, state, parameters);
    juce::MemoryBlock snapshot;
    {
        const std::scoped_lock editorLock(editorStateMutex);
        snapshot = editorStateSnapshot;
    }
    if (const auto xml = state.createXml()) {
        const auto editor = juce::ValueTree::readFromData(snapshot.getData(), snapshot.getSize());
        xml->addChildElement(editor.createXml().release());
        xml->addChildElement(
            comparisonStateToXml(schema, {.slots = comparisonSlots, .active = activeComparisonSlot}).release()
        );
        if (presetProvenance[0] || presetProvenance[1]) {
            xml->addChildElement(presetProvenanceStateToXml(schema, presetProvenance).release());
        }
        copyXmlToBinary(*xml, destinationData);
    }
}

/// Restores parameters and publishes detached editor settings on any host thread, ignoring foreign state.
/// Missing editor properties take deterministic defaults, independent of the current instance.
/// The published editor settings and subsequent saves see the restored snapshot before this returns.
/// Only the message thread updates the bound editor tree, synchronously here or through AsyncUpdater.
/// Host calls serialize by stateInformationMutex acquisition. Editor changes order by editorStateMutex publication:
/// an edit after a queued restore overrides only that property, and a later restore replaces the whole snapshot.
void EditableProcessor::setStateInformation(const void* data, const int sizeInBytes)
{
    const auto xml = getXmlFromBinary(data, sizeInBytes);
    if (xml == nullptr || !xml->hasTagName(stateTag)) {
        return;
    }
    auto restoredEditor = editorStateDefaults.createCopy();
    if (const auto* savedEditorState = xml->getChildByName(EDITOR_STATE_TAG)) {
        const auto saved = juce::ValueTree::fromXml(*savedEditorState);
        for (int property = 0; property < saved.getNumProperties(); ++property) {
            const auto name = saved.getPropertyName(property);
            restoredEditor.setProperty(name, saved.getProperty(name), nullptr);
        }
        migrateRestoredEditorSettings(restoredEditor);
    }
    auto snapshot = serializeEditorState(restoredEditor);
    auto comparison = comparisonStateFromXml(schema, *xml, parameters);
    auto provenance = comparison ? presetProvenanceStateFromXml(schema, *xml, parameters) : PresetProvenanceSlots {};
    // Remove every optional root sibling before APVTS conversion, including unsupported and duplicate metadata.
    for (const auto* tag : {EDITOR_STATE_TAG, COMPARISON_STATE_TAG, PRESET_PROVENANCE_STATE_TAG}) {
        while (auto* child = xml->getChildByName(tag)) {
            xml->removeChildElement(child, true);
        }
    }
    const auto restoredParameters = juce::ValueTree::fromXml(*xml);
    {
        const std::scoped_lock stateLock(stateInformationMutex);
        const int savedVersion = parameterTreeSoundVersion(schema, restoredParameters);
        sanitizeParameterState(schema, restoredParameters, parameters);
        migrateParameterState(schema, restoredParameters, parameters, savedVersion);
        const auto acceptedParameters = acceptedParameterState(restoredParameters, parameters);
        const auto restoredSound = soundFromParameterTree(schema, acceptedParameters, parameters);
        if (!comparison) {
            comparison = ComparisonState {};
            comparison->slots.fill(restoredSound);
        }
        comparison->slots.at(static_cast<std::size_t>(comparison->active)) = restoredSound;
        comparisonSlots = std::move(comparison->slots);
        activeComparisonSlot = comparison->active;
        presetProvenance = std::move(provenance);
        auto& activeProvenance = presetProvenance.at(static_cast<std::size_t>(activeComparisonSlot));
        if (activeProvenance) {
            advancePresetRecallBaseline(
                *activeProvenance, soundFromParameterTree(schema, restoredParameters, parameters), parameters
            );
        }
        selectedUserPresets = {};
        // Only atomic history invalidation runs here. Message-thread use later reclaims local command storage.
        history.invalidate();
        {
            const std::scoped_lock editorLock(editorStateMutex);
            editorStateSnapshot = std::move(snapshot);
            editorStatePending = true;
            editorSettingsPublished(restoredEditor);
        }
        restoredParameterRequest = restoredParameters.createCopy();
        restoredParameterTarget = acceptedParameters;
        if (!applyingParameterRestore) {
            const juce::ScopedValueSetter<bool> guard(applyingParameterRestore, true);
            auto generation = history.generation();
            parameters.replaceState(restoredParameters);
            // APVTS must finish reconnecting one tree before starting another connection pass.
            // A nested restore publishes accepted readback, while replay applies its unconverted request only once.
            while (generation != history.generation()) {
                generation = history.generation();
                restoredParameterTarget = acceptedParameterState(restoredParameterRequest, parameters);
                parameters.replaceState(restoredParameterRequest.createCopy());
            }
            comparisonSlots.at(static_cast<std::size_t>(activeComparisonSlot))
                = captureProcessingState(schema, parameters);
        }
    }
    if (isMessageThread() && !restoringState) {
        applyPendingEditorState();
    } else {
        // A restore requested reentrantly by a tree listener must run after the outer tree copy finishes.
        triggerAsyncUpdate();
    }
}

/// Applies the latest detached snapshot without holding any host-state lock across tree listeners.
/// A concurrent restore can publish again while listeners run. It remains pending and its tap stays authoritative.
void EditableProcessor::applyPendingEditorState()
{
    jassert(isMessageThread());
    if (restoringState) {
        return;
    }
    juce::MemoryBlock snapshot;
    {
        const std::scoped_lock editorLock(editorStateMutex);
        if (!editorStatePending) {
            return;
        }
        snapshot = editorStateSnapshot;
        editorStatePending = false;
    }
    const auto restoredEditor = juce::ValueTree::readFromData(snapshot.getData(), snapshot.getSize());
    const juce::ScopedValueSetter<bool> restoring(restoringState, true);
    editorState.copyPropertiesAndChildrenFrom(restoredEditor, nullptr);
}

/// Delivers queued settings exclusively on the message thread, preserving the bound tree's identity.
void EditableProcessor::handleAsyncUpdate()
{
    applyPendingEditorState();
}

/// Returns the latency of a phase mode in samples, which a plugin with a phase mode parameter reports.
/// Called on the message thread while processing may run, so it must read only what preparation sets.
/// The default keeps the reported latency, for a plugin whose latency does not depend on its phase mode.
int EditableProcessor::latencySamplesFor(const PhaseMode /*mode*/) const
{
    return getLatencySamples();
}

/// Publishes the latency of a changed phase mode.
/// Hosts set the parameter from any thread, including the audio thread, where JUCE's VST3 wrapper applies automation,
/// so a change off the message thread only sets an atomic flag, which neither locks nor allocates,
/// and leaves its publication to the message-thread timer.
void EditableProcessor::parameterChanged(const juce::String& /*parameterId*/, const float /*newValue*/)
{
    if (isMessageThread()) {
        publishLatency();
        return;
    }
    latencyPending.store(true, std::memory_order_release);
}

/// Reports the latency of the current phase mode to the host. Runs on the message thread only.
void EditableProcessor::publishLatency()
{
    jassert(isMessageThread());
    latencyPending.store(false, std::memory_order_relaxed);
    const auto* phase = parameters.getRawParameterValue(PHASE_ID);
    if (phase == nullptr) {
        return;
    }
    setLatencySamples(latencySamplesFor(phaseModeFromValue(phase->load(std::memory_order_relaxed))));
}

/// Has the timer report the latency again after a preparation off the message thread.
/// A message-thread publication computed from the previous preparation can land after the preparation reported its own,
/// so the timer republishes the latency of the prepared state within one poll period.
/// Call at the end of prepareToPlay. A preparation on the message thread cannot race a publication, so it needs none.
void EditableProcessor::republishPreparedLatency()
{
    if (!isMessageThread()) {
        latencyPending.store(true, std::memory_order_release);
    }
}

/// Publishes the latency of a phase mode change made on another thread, polled every LATENCY_POLL_MILLISECONDS.
/// Runs on the message thread, so it may notify the host.
void EditableProcessor::timerCallback()
{
    if (latencyPending.load(std::memory_order_acquire)) {
        publishLatency();
    }
}

/// Publishes a message-thread property edit and marks it dirty, without publishing intermediate restore callbacks.
/// Reads the bound tree only on this thread and under the snapshot lock.
/// Patching just the changed property preserves unrelated settings from a restore still queued for this tree.
void EditableProcessor::valueTreePropertyChanged(juce::ValueTree& tree, const juce::Identifier& property)
{
    jassert(isMessageThread());
    if (tree != editorState || restoringState) {
        return;
    }
    {
        const std::scoped_lock editorLock(editorStateMutex);
        auto snapshot = juce::ValueTree::readFromData(editorStateSnapshot.getData(), editorStateSnapshot.getSize());
        if (tree.hasProperty(property)) {
            snapshot.setProperty(property, tree.getProperty(property), nullptr);
        } else {
            snapshot.removeProperty(property, nullptr);
        }
        editorStateSnapshot = serializeEditorState(snapshot);
        editorSettingsPublished(snapshot);
    }
    updateHostDisplay(juce::AudioProcessorListener::ChangeDetails().withNonParameterStateChanged(true));
}

/// Lets a derived processor act on published editor settings, such as choosing its analyzer tap.
/// Runs under the editor-state mutex for every restore and every message-thread edit, so it must not block.
void EditableProcessor::editorSettingsPublished(const juce::ValueTree& /*settings*/) {}

/// Lets a derived processor migrate saved editor settings of older versions before they are published.
void EditableProcessor::migrateRestoredEditorSettings(juce::ValueTree& /*settings*/) {}
}  // namespace esgrove::plugin_shared
