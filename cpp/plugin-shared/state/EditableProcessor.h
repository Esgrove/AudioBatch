/// Declares EditableProcessor, the audio processor base that ImageControl
/// and MS Control share for everything they save and edit apart from their audio processing:
/// the parameter tree, the editor settings saved with the plugin state, plugin-local undo,
/// the A/B comparison slots, the user preset provenance of each slot, and host state save and restore.
/// A plugin supplies its parameter layout, its default editor settings, and its SoundSchema.

#pragma once

#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/state/PresetLibrary.h"
#include "plugin-shared/state/ProcessingState.h"
#include "plugin-shared/state/SoundSchema.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_events/juce_events.h>

#include <array>
#include <atomic>
#include <cstdint>
#include <mutex>
#include <optional>

namespace esgrove::plugin_shared
{
/// Tag of the editor settings element inside the saved state, which every plugin's editor defaults must use.
constexpr auto EDITOR_STATE_TAG {"EditorState"};
/// Period of the message-thread timer that publishes the latency of a phase mode change made on another thread.
/// Posting a message from the audio thread would lock and allocate there, so the message thread polls instead.
constexpr int LATENCY_POLL_MILLISECONDS {50};

/// One detached active-slot presentation, captured under the processor's host-state mutex without disk access.
struct PresetPresentation final {
    /// Current sound, including headless automation.
    ProcessingSnapshot sound;
    /// Persistent identity, name, and baseline, even when the library entry is unavailable.
    std::optional<PresetProvenance> provenance;
    /// Exact library revision, present only after an explicit successful preset operation or reconnection.
    std::optional<UserPreset> selection;
    /// Restore generation that asynchronous commands must still match when they complete.
    std::uint64_t generation {0};
    /// Active comparison slot paired with all other fields.
    int comparisonSlot {0};
    /// Whether the sound differs exactly from its retained effective recall reference, with a legacy mapping fallback.
    bool modified {false};
};

/// The editing and persistence half of a plugin processor.
/// The state is the XML of the parameter tree with the editor settings, the comparison state,
/// and the optional preset provenance as child elements.
/// Host save and restore serialize with local commands on one recursive mutex and never wait for the message thread.
/// The live editor tree belongs to the message thread, which receives restores through a detached snapshot.
/// A plugin with a phase mode parameter reports the latency of the selected mode through latencySamplesFor,
/// which the base publishes at once for a change on the message thread,
/// and for a change on another thread, such as host automation on the audio thread,
/// within one LATENCY_POLL_MILLISECONDS period, from a message-thread timer that polls an atomic flag.
class EditableProcessor :
    public juce::AudioProcessor,
    private juce::AudioProcessorValueTreeState::Listener,
    private juce::ValueTree::Listener,
    private juce::AsyncUpdater,
    private juce::Timer
{
public:
    EditableProcessor(
        const BusesProperties& buses,
        const juce::Identifier& parameterTreeTag,
        juce::AudioProcessorValueTreeState::ParameterLayout layout,
        juce::ValueTree editorDefaults,
        const SoundSchema& soundSchema
    );

    ~EditableProcessor() override;

    EditableProcessor(const EditableProcessor&) = delete;
    EditableProcessor(EditableProcessor&&) = delete;
    EditableProcessor& operator=(const EditableProcessor&) = delete;
    EditableProcessor& operator=(EditableProcessor&&) = delete;

    [[nodiscard]] const SoundSchema& getSoundSchema() const noexcept;
    [[nodiscard]] const juce::AudioProcessorValueTreeState& getParameters() const;
    [[nodiscard]] juce::AudioProcessorValueTreeState& getParameters();
    [[nodiscard]] juce::ValueTree& getEditorState();

    [[nodiscard]] ParameterHistory& getHistory();
    [[nodiscard]] ProcessingSnapshot getSoundSnapshot();
    [[nodiscard]] PresetPresentation getPresetPresentation();
    [[nodiscard]] std::optional<PresetProvenance> getPresetProvenance() const;
    [[nodiscard]] std::optional<UserPreset> getSelectedUserPreset() const;
    [[nodiscard]] int getActiveComparisonSlot() const;
    [[nodiscard]] bool copyComparisonToOtherSlot();
    [[nodiscard]] bool loadSoundSnapshot(const ProcessingSnapshot& snapshot, const juce::String& description);
    [[nodiscard]] bool loadUserPreset(const UserPreset& preset, std::uint64_t generation, int comparisonSlot);
    [[nodiscard]] bool reconnectSelectedUserPreset(
        std::optional<UserPreset> preset,
        std::uint64_t generation,
        int comparisonSlot
    );
    [[nodiscard]] bool renameSelectedUserPreset(const UserPreset& preset, std::uint64_t generation, int comparisonSlot);
    [[nodiscard]] bool selectComparisonSlot(int slot);
    [[nodiscard]] bool setSelectedUserPreset(
        std::optional<UserPreset> preset,
        std::uint64_t generation,
        int comparisonSlot
    );
    void setSelectedUserPreset(std::optional<UserPreset> preset);

    void getStateInformation(juce::MemoryBlock& destinationData) override;
    void setStateInformation(const void* data, int sizeInBytes) override;

protected:
    [[nodiscard]] virtual int latencySamplesFor(PhaseMode mode) const;

    virtual void editorSettingsPublished(const juce::ValueTree& settings);
    virtual void migrateRestoredEditorSettings(juce::ValueTree& settings);

    void republishPreparedLatency();

private:
    void handleAsyncUpdate() override;
    void parameterChanged(const juce::String& parameterId, float newValue) override;
    void valueTreePropertyChanged(juce::ValueTree& tree, const juce::Identifier& property) override;
    void timerCallback() override;

    void applyPendingEditorState();
    void publishLatency();

    [[nodiscard]] bool applySoundSnapshot(const ProcessingSnapshot& snapshot, std::uint64_t generation);
    void notifyComparisonChanged();

    /// Identity and version history of the plugin's sound, owned by the plugin and valid for the whole program.
    const SoundSchema& schema;
    /// Tag of the parameter tree, and the root element of the saved state.
    juce::Identifier stateTag;
    /// Fixed editor defaults, which a restore starts from before applying the saved settings.
    juce::ValueTree editorStateDefaults;
    /// Owns the parameters, which derived processors bind raw value references to.
    juce::AudioProcessorValueTreeState parameters;
    /// Message-thread-only settings, kept in one tree so the editor's bindings survive state restores.
    juce::ValueTree editorState;
    /// Detached latest requested parameter tree, retained to finish a reentrant restore authoritatively.
    /// Protected by stateInformationMutex and never shared with the APVTS-owned tree.
    juce::ValueTree restoredParameterRequest;
    /// Detached accepted raw readback of the complete restore, published before live parameter notifications.
    /// Kept separate from the request so saving cannot add another skew conversion to the applied parameter values.
    juce::ValueTree restoredParameterTarget;
    /// Detached binary editor settings, copied under editorStateMutex and never shared as a live tree.
    juce::MemoryBlock editorStateSnapshot;
    /// Protects the snapshot, the pending flag, and the derived processor's publication of editor settings.
    std::mutex editorStateMutex;
    /// Serializes host save/restore and local history commands, never the audio callback or live editor tree.
    /// Recursive because parameter listeners can synchronously request a save during a restore or local command.
    mutable std::recursive_mutex stateInformationMutex;
    /// Explicit local history outlives editors and never observes incoming parameter automation.
    ParameterHistory history;
    /// Persistent sound slots, protected by stateInformationMutex. The selected slot is refreshed from live parameters.
    std::array<ProcessingSnapshot, 2> comparisonSlots;
    /// Selected comparison slot. Zero is A and one is B, protected by stateInformationMutex.
    int activeComparisonSlot {0};
    /// Persistent per-slot identity and recall baseline, independent of library availability and history replay.
    PresetProvenanceSlots presetProvenance;
    /// Transient exact file revisions, cleared on every accepted host restore and never serialized.
    std::array<std::optional<UserPreset>, 2> selectedUserPresets;
    /// Prevents reentrant toolbar commands while a local command is notifying parameter listeners.
    bool applyingSoundCommand {false};
    /// Prevents nested APVTS connection passes. Reentrant restores publish their target for the outer pass to apply.
    bool applyingParameterRestore {false};
    /// Whether a phase mode change set off the message thread waits for the timer to publish its latency.
    std::atomic<bool> latencyPending {false};
    /// Whether the message-thread tree needs the latest snapshot. Protected by editorStateMutex.
    bool editorStatePending {false};
    /// Message-thread-only guard suppressing snapshot, editor-setting, and dirty updates during tree restores.
    bool restoringState {false};
};
}  // namespace esgrove::plugin_shared
