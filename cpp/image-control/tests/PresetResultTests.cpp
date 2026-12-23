/// Exercises restored provenance, explicit reconnection, optimistic revisions, and stale preset completion results.

#include "Parameters.h"
#include "plugin-shared/ui/ProcessingToolbarContent.h"
#include "ProcessingState.h"
#include "tests/PresetWorkflowTestSupport.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>
#include <juce_gui_basics/juce_gui_basics.h>

namespace esgrove::image_control::test
{
namespace
{
/// Save rejects a draft invalidated by host restore even before the toolbar observes that restore in refresh.
TEST_F(PresetWorkflowTest, SaveBeforeRefreshAfterHostRestoreCannotWriteOrBindStaleDraft)
{
    const auto preset = saveAndLoad();
    openToolbar();
    for (const auto action : {plugin_shared::PresetMenuAction::rename, plugin_shared::PresetMenuAction::saveAs}) {
        SCOPED_TRACE(static_cast<int>(action));
        ASSERT_TRUE(processor.loadUserPreset(preset, processor.getHistory().generation(), 0));
        toolbar->refresh();
        PresetWorkflowTestAccess(*toolbar).action(action);
        enterName("Stale name must not be written");
        restore();
        const auto restoredSound = processor.getSoundSnapshot();
        ASSERT_FALSE(processor.getSelectedUserPreset());
        ASSERT_TRUE(PresetWorkflowTestAccess(*toolbar).hasDraft());
        EXPECT_FALSE(PresetWorkflowTestAccess(*toolbar).canSave());
        PresetWorkflowTestAccess(*toolbar).action(plugin_shared::PresetMenuAction::update);
        EXPECT_FALSE(PresetWorkflowTestAccess(*toolbar).busy());
        EXPECT_FALSE(PresetWorkflowTestAccess(*toolbar).hasDraft());
        EXPECT_FALSE(PresetWorkflowTestAccess(*toolbar).selector().isNameEditing());
        waitForPreset(*toolbar, [&] { return !PresetWorkflowTestAccess(*toolbar).busy(); });
        EXPECT_FALSE(processor.getSelectedUserPreset());
        EXPECT_EQ(provenance().id, preset.id);
        EXPECT_EQ(provenance().name, preset.name);
        EXPECT_TRUE(sameProcessingState(provenance().baseline, preset.snapshot));
        EXPECT_TRUE(sameProcessingState(processor.getSoundSnapshot(), restoredSound));
        const auto original = library.load(preset);
        ASSERT_TRUE(original);
        EXPECT_EQ(original->fingerprint, preset.fingerprint);
        const auto listing = library.list();
        ASSERT_TRUE(listing);
        ASSERT_EQ(listing->presets.size(), 1U);
        EXPECT_EQ(listing->presets.front().id, preset.id);
        EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).dialog(), nullptr);
    }
}

TEST_F(PresetWorkflowTest, RestoredNameAndBaselineRemainVisibleWithoutBindingOrLibraryFile)
{
    const auto name = juce::String::repeatedString("Full preset name ", 6).trim();
    const auto preset = saveAndLoad(name);
    setOutput(-6.0F);
    restore();
    ASSERT_FALSE(processor.getSelectedUserPreset());
    ASSERT_TRUE(preset.file.deleteFile());
    openToolbar();
    auto& selector = PresetWorkflowTestAccess(*toolbar).selector();
    EXPECT_EQ(selector.getText(), name + " *");
    EXPECT_TRUE(selector.getTitle().contains(name));
    EXPECT_TRUE(selector.getTooltip().contains(name));
    EXPECT_TRUE(selector.getDescription().contains("differs from the stored baseline"));
    EXPECT_TRUE(selector.getTooltip().contains("Unlinked"));
    EXPECT_TRUE(sameProcessingState(provenance().baseline, preset.snapshot));
    EXPECT_FALSE(processor.getSelectedUserPreset());
    PresetWorkflowTestAccess(*toolbar).action(plugin_shared::PresetMenuAction::saveAs);
    EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).dialog(), nullptr);
    const auto* input = PresetWorkflowTestAccess(*toolbar).nameInput();
    ASSERT_NE(input, nullptr);
    EXPECT_TRUE(input->isVisible());
    EXPECT_EQ(input->getText(), name);
}

TEST_F(PresetWorkflowTest, LibraryWarningsAndProgressNeverHideModifiedSoundStatus)
{
    const auto preset = saveAndLoad();
    setOutput(-3.0F);
    ASSERT_TRUE(directory.getChildFile("invalid.xml").replaceWithText("not XML"));
    openToolbar();
    auto& selector = PresetWorkflowTestAccess(*toolbar).selector();
    EXPECT_EQ(selector.getText(), preset.name + " *");
    EXPECT_TRUE(selector.getTooltip().contains("1 invalid"));
    expectPresetMenuEnabled(*toolbar, plugin_shared::PresetMenuAction::issues, true);
    PresetWorkflowTestAccess(*toolbar).action(plugin_shared::PresetMenuAction::refresh);
    EXPECT_TRUE(selector.getTooltip().contains("Scanning..."));
    EXPECT_EQ(selector.getText(), preset.name + " *");
    waitForPreset(*toolbar, [&] { return !PresetWorkflowTestAccess(*toolbar).busy(); });
    EXPECT_EQ(selection().fingerprint, preset.fingerprint);
    EXPECT_TRUE(sameProcessingState(provenance().baseline, preset.snapshot));
}

TEST_F(PresetWorkflowTest, ScanNeverSilentlyAdoptsNewLibraryRevisionOrBaseline)
{
    const auto preset = saveAndLoad();
    auto changed = preset.snapshot;
    changed.at(OUTPUT_GAIN_ID) = -12.0F;
    const auto updated = library.update(preset, changed);
    ASSERT_TRUE(updated);
    openToolbar();
    EXPECT_EQ(selection().fingerprint, preset.fingerprint);
    EXPECT_TRUE(sameProcessingState(provenance().baseline, preset.snapshot));
    EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).selector().getText(), preset.name);
    EXPECT_TRUE(PresetWorkflowTestAccess(*toolbar).selector().getTooltip().contains("File changed"));
}

TEST_F(PresetWorkflowTest, ExplicitUuidReconnectionBindsFreshRevisionWithoutLoadingOrChangingBaseline)
{
    const auto preset = saveAndLoad();
    setOutput(-6.0F);
    restore();
    auto changed = preset.snapshot;
    changed.at(OUTPUT_GAIN_ID) = -12.0F;
    const auto updated = library.update(preset, changed);
    ASSERT_TRUE(updated);
    const auto sound = processor.getSoundSnapshot();
    openToolbar();
    EXPECT_FALSE(processor.getSelectedUserPreset());
    PresetWorkflowTestAccess(*toolbar).action(plugin_shared::PresetMenuAction::reconnect);
    EXPECT_FALSE(processor.getSelectedUserPreset());
    const auto* confirmation = PresetWorkflowTestAccess(*toolbar).dialog();
    ASSERT_NE(confirmation, nullptr);
    EXPECT_TRUE(confirmation->getDescription().contains("differs from the project's stored preset baseline"));
    acceptDialog();
    waitForPreset(*toolbar, [&] { return !PresetWorkflowTestAccess(*toolbar).busy(); });
    ASSERT_TRUE(processor.getSelectedUserPreset());
    EXPECT_EQ(selection().fingerprint, updated->fingerprint);
    EXPECT_TRUE(sameProcessingState(processor.getSoundSnapshot(), sound));
    EXPECT_TRUE(sameProcessingState(provenance().baseline, preset.snapshot));
    EXPECT_EQ(provenance().name, preset.name);
    EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).selector().getText(), preset.name + " *");
    EXPECT_FALSE(processor.getHistory().canUndo());
}

TEST_F(PresetWorkflowTest, SameNameDifferentUuidCannotReconnect)
{
    const auto preset = saveAndLoad();
    restore();
    ASSERT_TRUE(library.remove(preset).wasOk());
    const auto replacement = library.saveAs(preset.name, preset.snapshot);
    ASSERT_TRUE(replacement);
    ASSERT_NE(replacement->id, preset.id);
    openToolbar();
    PresetWorkflowTestAccess(*toolbar).action(plugin_shared::PresetMenuAction::reconnect);
    ASSERT_NE(PresetWorkflowTestAccess(*toolbar).dialog(), nullptr);
    EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).dialog()->getNumButtons(), 1);
    EXPECT_FALSE(processor.getSelectedUserPreset());
    EXPECT_EQ(provenance().id, preset.id);
}

TEST_F(PresetWorkflowTest, ReconnectionChecksExactRevisionAgainAfterConfirmation)
{
    const auto preset = saveAndLoad();
    restore();
    openToolbar();
    PresetWorkflowTestAccess(*toolbar).action(plugin_shared::PresetMenuAction::reconnect);
    ASSERT_NE(PresetWorkflowTestAccess(*toolbar).dialog(), nullptr);
    ASSERT_TRUE(library.update(preset, preset.snapshot));
    acceptDialog();
    waitForPreset(*toolbar, [&] { return !PresetWorkflowTestAccess(*toolbar).busy(); });
    EXPECT_FALSE(processor.getSelectedUserPreset());
    EXPECT_EQ(provenance().id, preset.id);
    EXPECT_TRUE(sameProcessingState(provenance().baseline, preset.snapshot));
    ASSERT_NE(PresetWorkflowTestAccess(*toolbar).dialog(), nullptr);
    EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).dialog()->getNumButtons(), 1);
}

/// A direct Save still validates its captured revision and retains failed input without a popup.
TEST_F(PresetWorkflowTest, SaveRejectsChangedRevisionAndKeepsNameDraftInline)
{
    const auto preset = saveAndLoad("Explicit save target");
    setOutput(-6.0F);
    openToolbar();
    PresetWorkflowTestAccess(*toolbar).action(plugin_shared::PresetMenuAction::rename);
    enterName("Pending renamed target");
    acceptName();
    const auto external = library.update(preset, preset.snapshot);
    ASSERT_TRUE(external);
    PresetWorkflowTestAccess(*toolbar).action(plugin_shared::PresetMenuAction::update);
    EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).dialog(), nullptr);
    waitForPreset(*toolbar, [&] { return !PresetWorkflowTestAccess(*toolbar).busy(); });
    const auto current = library.load(*external);
    ASSERT_TRUE(current);
    EXPECT_TRUE(sameProcessingState(current->snapshot, preset.snapshot));
    EXPECT_EQ(current->name, preset.name);
    EXPECT_EQ(selection().fingerprint, preset.fingerprint);
    EXPECT_EQ(provenance().name, preset.name);
    EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).draft(), "Pending renamed target");
    EXPECT_TRUE(PresetWorkflowTestAccess(*toolbar).selector().isNameEditing());
    EXPECT_TRUE(PresetWorkflowTestAccess(*toolbar).nameError().isNotEmpty());
    EXPECT_TRUE(PresetWorkflowTestAccess(*toolbar).selector().getTooltip().contains(
        PresetWorkflowTestAccess(*toolbar).nameError()
    ));
    EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).dialog(), nullptr);
}

/// Explicit Save publishes the current sound baseline immediately, independently of chronological sound undo.
TEST_F(PresetWorkflowTest, DirectSaveCapturesNewBaselineAndUndoDoesNotRewindIt)
{
    const auto preset = saveAndLoad();
    auto sound = processor.getSoundSnapshot();
    sound.at(OUTPUT_GAIN_ID) = -6.0F;
    ASSERT_TRUE(processor.loadSoundSnapshot(sound, "Local sound change"));
    const auto savedSound = processor.getSoundSnapshot();
    openToolbar();
    PresetWorkflowTestAccess(*toolbar).action(plugin_shared::PresetMenuAction::update);
    EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).dialog(), nullptr);
    waitForPreset(*toolbar, [&] { return !PresetWorkflowTestAccess(*toolbar).busy(); });
    ASSERT_TRUE(processor.getSelectedUserPreset());
    EXPECT_EQ(selection().id, preset.id);
    EXPECT_EQ(selection().file, preset.file);
    EXPECT_NE(selection().fingerprint, preset.fingerprint);
    EXPECT_TRUE(sameProcessingState(provenance().baseline, savedSound));
    EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).selector().getText(), preset.name);
    toolbar->undo();
    EXPECT_TRUE(sameProcessingState(provenance().baseline, savedSound));
    EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).selector().getText(), preset.name + " *");
}

TEST_F(PresetWorkflowTest, DeleteDetachesFileButRetainsPersistentNameAndLatestBaseline)
{
    const auto preset = saveAndLoad();
    setOutput(-6.0F);
    const auto sound = processor.getSoundSnapshot();
    openToolbar();
    PresetWorkflowTestAccess(*toolbar).action(plugin_shared::PresetMenuAction::remove);
    acceptDialog();
    waitForPreset(*toolbar, [&] { return !PresetWorkflowTestAccess(*toolbar).busy(); });
    EXPECT_FALSE(preset.file.exists());
    EXPECT_FALSE(processor.getSelectedUserPreset());
    ASSERT_TRUE(processor.getPresetProvenance());
    EXPECT_EQ(provenance().name, preset.name);
    EXPECT_TRUE(sameProcessingState(provenance().baseline, preset.snapshot));
    EXPECT_TRUE(sameProcessingState(processor.getSoundSnapshot(), sound));
    EXPECT_EQ(PresetWorkflowTestAccess(*toolbar).selector().getText(), preset.name + " *");
}

TEST_F(PresetWorkflowTest, StaleCompletionsCannotReplaceRestoredSlotsOrNewerBaselines)
{
    const auto preset = saveAndLoad();
    openToolbar();
    const auto request = PresetWorkflowTestAccess(*toolbar).request(plugin_shared::PresetOperation::update);
    auto modified = preset;
    modified.name = "Stale result";
    modified.snapshot.at(OUTPUT_GAIN_ID) = -12.0F;
    restore();
    PresetWorkflowTestAccess(*toolbar).complete(request, modified);
    EXPECT_EQ(provenance().name, preset.name);
    EXPECT_FALSE(processor.getSelectedUserPreset());
    const auto slotRequest = PresetWorkflowTestAccess(*toolbar).request(plugin_shared::PresetOperation::saveAs);
    ASSERT_TRUE(processor.selectComparisonSlot(1));
    PresetWorkflowTestAccess(*toolbar).complete(slotRequest, modified);
    EXPECT_FALSE(processor.getPresetProvenance());
    ASSERT_TRUE(processor.selectComparisonSlot(0));
    const auto baselineRequest = PresetWorkflowTestAccess(*toolbar).request(plugin_shared::PresetOperation::saveAs);
    processor.setSelectedUserPreset(modified);
    PresetWorkflowTestAccess(*toolbar).complete(baselineRequest, preset);
    EXPECT_EQ(provenance().name, modified.name);
    EXPECT_TRUE(sameProcessingState(provenance().baseline, modified.snapshot));
    const auto bindingRequest = PresetWorkflowTestAccess(*toolbar).request(plugin_shared::PresetOperation::saveAs);
    auto rebound = modified;
    rebound.fingerprint = "different exact library revision";
    ASSERT_TRUE(processor.reconnectSelectedUserPreset(
        rebound, processor.getHistory().generation(), processor.getActiveComparisonSlot()
    ));
    PresetWorkflowTestAccess(*toolbar).complete(bindingRequest, preset);
    EXPECT_EQ(selection().fingerprint, rebound.fingerprint);
    EXPECT_EQ(provenance().name, modified.name);
}

/// Completed writes remain pending during a local gesture, then publish their exact revision without changing sound.
TEST_F(PresetWorkflowTest, SuccessfulMetadataCompletionsWaitForActiveGesture)
{
    const auto preset = saveAndLoad();
    openToolbar();
    for (const auto operation :
         {
             plugin_shared::PresetOperation::saveAs,
             plugin_shared::PresetOperation::update,
             plugin_shared::PresetOperation::rename,
             plugin_shared::PresetOperation::reconnect,
             plugin_shared::PresetOperation::remove,
         })
    {
        SCOPED_TRACE(static_cast<int>(operation));
        const auto request = PresetWorkflowTestAccess(*toolbar).request(operation);
        auto result = selection();
        if (operation == plugin_shared::PresetOperation::saveAs) {
            result.id = juce::Uuid().toString();
            result.name = "Saved during gesture";
        } else if (operation == plugin_shared::PresetOperation::rename) {
            result.name = "Renamed during gesture";
        }
        if (operation != plugin_shared::PresetOperation::reconnect) {
            result.fingerprint += "-new-revision";
        }
        const auto previous = processor.getPresetPresentation();
        processor.getHistory().beginEdit("Active sound gesture");
        setOutput(-3.0F);
        const auto sound = processor.getSoundSnapshot();
        PresetWorkflowTestAccess(*toolbar).publish(request, result);
        EXPECT_TRUE(PresetWorkflowTestAccess(*toolbar).busy());
        EXPECT_EQ(selection().fingerprint, previous.selection.value_or(UserPreset {}).fingerprint);
        EXPECT_EQ(provenance().name, previous.provenance.value_or(PresetProvenance {}).name);
        toolbar->refresh();
        EXPECT_TRUE(PresetWorkflowTestAccess(*toolbar).busy());
        processor.getHistory().endEdit();
        toolbar->refresh();
        EXPECT_FALSE(PresetWorkflowTestAccess(*toolbar).busy());
        EXPECT_TRUE(sameProcessingState(processor.getSoundSnapshot(), sound));
        if (operation == plugin_shared::PresetOperation::remove) {
            EXPECT_FALSE(processor.getSelectedUserPreset());
            EXPECT_EQ(provenance().name, previous.provenance.value_or(PresetProvenance {}).name);
        } else {
            EXPECT_EQ(selection().fingerprint, result.fingerprint);
            EXPECT_EQ(
                provenance().name,
                operation == plugin_shared::PresetOperation::reconnect
                    ? previous.provenance.value_or(PresetProvenance {}).name
                    : result.name
            );
        }
    }
    EXPECT_TRUE(preset.file.exists());
}

/// A deferred successful write cannot replace a later host restore, even after the local gesture is invalidated.
TEST_F(PresetWorkflowTest, DeferredMetadataCompletionRevalidatesHostRestore)
{
    const auto preset = saveAndLoad();
    openToolbar();
    const auto request = PresetWorkflowTestAccess(*toolbar).request(plugin_shared::PresetOperation::rename);
    auto renamed = preset;
    renamed.name = "Stale deferred rename";
    renamed.fingerprint += "-new-revision";
    processor.getHistory().beginEdit("Active gesture");
    PresetWorkflowTestAccess(*toolbar).publish(request, renamed);
    EXPECT_TRUE(PresetWorkflowTestAccess(*toolbar).busy());
    restore();
    toolbar->refresh();
    EXPECT_FALSE(PresetWorkflowTestAccess(*toolbar).busy());
    EXPECT_EQ(provenance().name, preset.name);
    EXPECT_FALSE(processor.getSelectedUserPreset());
}

TEST_F(PresetWorkflowTest, ImportCompletionDoesNotChangeActiveSoundOrProvenance)
{
    const auto preset = saveAndLoad();
    openToolbar();
    auto imported = preset;
    imported.id = juce::Uuid().toString();
    imported.name = "Imported library entry";
    imported.snapshot.at(OUTPUT_GAIN_ID) = -12.0F;
    const auto sound = processor.getSoundSnapshot();
    PresetWorkflowTestAccess(*toolbar).complete(
        PresetWorkflowTestAccess(*toolbar).request(plugin_shared::PresetOperation::importPreset), imported
    );
    EXPECT_EQ(provenance().id, preset.id);
    EXPECT_TRUE(sameProcessingState(provenance().baseline, preset.snapshot));
    EXPECT_TRUE(sameProcessingState(processor.getSoundSnapshot(), sound));
    EXPECT_EQ(selection().fingerprint, preset.fingerprint);
}

/// Host automation while a preset is being read keeps the load, which then recalls the preset,
/// while a local edit in the same interval makes the load stale and keeps the edited sound.
TEST_F(PresetWorkflowTest, HostAutomationDuringALoadKeepsItWhileALocalEditRejectsIt)
{
    auto stored = processor.getSoundSnapshot();
    stored.at(OUTPUT_GAIN_ID) = -9.0F;
    const auto preset = library.saveAs("Automated", stored);
    ASSERT_TRUE(preset.has_value());
    openToolbar();
    PresetWorkflowTestAccess(*toolbar).load(0);
    setOutput(-3.0F);
    waitForPreset(*toolbar, [&] { return !PresetWorkflowTestAccess(*toolbar).busy(); });
    EXPECT_EQ(provenance().id, preset->id);
    EXPECT_FLOAT_EQ(processor.getSoundSnapshot().at(OUTPUT_GAIN_ID), -9.0F);

    auto edited = processor.getSoundSnapshot();
    edited.at(OUTPUT_GAIN_ID) = -15.0F;
    PresetWorkflowTestAccess(*toolbar).load(0);
    ASSERT_TRUE(processor.loadSoundSnapshot(edited, "Local edit"));
    waitForPreset(*toolbar, [&] { return !PresetWorkflowTestAccess(*toolbar).busy(); });
    EXPECT_FLOAT_EQ(processor.getSoundSnapshot().at(OUTPUT_GAIN_ID), -15.0F);
}

/// Choosing the preset the selector already shows reloads it,
/// so a revision saved by another instance replaces the sound, even though the selection does not change.
TEST_F(PresetWorkflowTest, ReselectingTheShownPresetReloadsIt)
{
    auto stored = processor.getSoundSnapshot();
    stored.at(OUTPUT_GAIN_ID) = -9.0F;
    const auto preset = library.saveAs("Reloaded", stored);
    ASSERT_TRUE(preset.has_value());
    openToolbar();
    const auto outputIs = [&](const float value) {
        return juce::exactlyEqual(processor.getSoundSnapshot().at(OUTPUT_GAIN_ID), value)
            && !PresetWorkflowTestAccess(*toolbar).busy();
    };
    PresetWorkflowTestAccess(*toolbar).choose(0);
    waitForPreset(*toolbar, [&] { return outputIs(-9.0F); });

    auto revised = stored;
    revised.at(OUTPUT_GAIN_ID) = -12.0F;
    ASSERT_TRUE(library.update(selection(), revised).has_value());
    PresetWorkflowTestAccess(*toolbar).action(plugin_shared::PresetMenuAction::refresh);
    waitForPreset(*toolbar, [&] { return !PresetWorkflowTestAccess(*toolbar).busy(); });
    ASSERT_EQ(PresetWorkflowTestAccess(*toolbar).selector().getSelectedId(), 1);
    PresetWorkflowTestAccess(*toolbar).choose(0);
    waitForPreset(*toolbar, [&] { return outputIs(-12.0F); });
}

/// The export dialog starts outside the preset library, which refuses exports into its own folder,
/// and proposes the preset's file name.
TEST_F(PresetWorkflowTest, ExportDialogStartsOutsideTheLibrary)
{
    const auto preset = saveAndLoad();
    const auto start = plugin_shared::presetExportStartFile(preset);
    EXPECT_NE(start.getParentDirectory(), directory);
    EXPECT_NE(start.getParentDirectory(), preset.file.getParentDirectory());
    EXPECT_EQ(start.getFileName(), preset.file.getFileName());
}

/// A save that fails after the active comparison slot changed still reports its error,
/// as a warning, because the stale request no longer owns an inline name edit.
TEST_F(PresetWorkflowTest, FailedSaveAfterASlotChangeIsReported)
{
    saveAndLoad();
    openToolbar();
    for (const auto operation : {plugin_shared::PresetOperation::saveAs, plugin_shared::PresetOperation::update}) {
        const auto message = juce::String("The preset library is busy or its lock is unavailable.");
        const auto request = PresetWorkflowTestAccess(*toolbar).request(operation);
        ASSERT_TRUE(processor.selectComparisonSlot(1));
        PresetWorkflowTestAccess(*toolbar).fail(request, message);
        const auto* warning = PresetWorkflowTestAccess(*toolbar).dialog();
        ASSERT_NE(warning, nullptr);
        EXPECT_TRUE(warning->getDescription().contains(message));
        EXPECT_FALSE(PresetWorkflowTestAccess(*toolbar).hasDraft());
        acceptDialog();
        ASSERT_TRUE(processor.selectComparisonSlot(0));
    }
}
}  // namespace
}  // namespace esgrove::image_control::test
