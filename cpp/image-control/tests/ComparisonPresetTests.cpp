/// Tests the preset baselines of the A/B slots: metadata-only dirty notifications,
/// clean and modified recall across comparison, undo, and host restore, and reentrant saves and restores.

#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "ProcessingState.h"
#include "tests/ComparisonTestSupport.h"
#include "UserPresets.h"

#include <gtest/gtest.h>

#include <cmath>
#include <functional>
#include <limits>
#include <memory>
#include <optional>
#include <utility>

namespace esgrove::image_control::test
{
namespace
{
/// Counts non-parameter dirty notifications independently of parameter automation.
class ComparisonDirtyListener final : public juce::AudioProcessorListener
{
public:
    /// Parameter writes are tracked independently by APVTS listeners where needed.
    void audioProcessorParameterChanged(juce::AudioProcessor* /*processor*/, int /*index*/, float /*value*/) override {}

    /// Records only actual non-parameter dirty notifications from explicit metadata changes.
    void audioProcessorChanged(juce::AudioProcessor* /*processor*/, const ChangeDetails& details) override
    {
        if (details.nonParameterStateChanged) {
            ++changes;
            if (const auto action = std::exchange(callback, {})) {
                action();
            }
        }
    }

    /// One-shot host action invoked after committed metadata becomes dirty.
    std::function<void()> callback;
    /// Dirty notifications observed while registered with the processor.
    int changes {0};
};
}  // namespace

TEST(Comparison, MetadataOnlyChangesDirtyHostButRebindingAndRestoreDoNot)
{
    ImageControlProcessor processor;
    ComparisonDirtyListener listener;
    processor.addListener(&listener);
    auto preset = comparisonPreset(processor, "Same sound", 0.0F);
    ASSERT_TRUE(loadComparisonPreset(processor, preset));
    EXPECT_EQ(listener.changes, 1);
    EXPECT_FALSE(processor.getHistory().canUndo());
    const auto generation = processor.getHistory().generation();
    ASSERT_TRUE(processor.setSelectedUserPreset(preset, generation, 0));
    EXPECT_EQ(listener.changes, 1);
    preset.fingerprint = "another-revision";
    ASSERT_TRUE(processor.setSelectedUserPreset(preset, generation, 0));
    EXPECT_EQ(listener.changes, 1);
    preset.name = "Renamed";
    ASSERT_TRUE(processor.setSelectedUserPreset(preset, generation, 0));
    EXPECT_EQ(listener.changes, 2);
    const auto before = processor.getPresetProvenance();
    preset.name = "Externally renamed";
    preset.snapshot.at(OUTPUT_GAIN_ID) = -12.0F;
    ASSERT_TRUE(processor.reconnectSelectedUserPreset(preset, generation, 0));
    EXPECT_EQ(listener.changes, 2);
    EXPECT_TRUE(samePresetProvenance(processor.getPresetProvenance(), before));
    EXPECT_NEAR(comparisonGain(processor), 0.0F, 0.001F);
    ASSERT_TRUE(processor.reconnectSelectedUserPreset(std::nullopt, generation, 0));
    EXPECT_EQ(listener.changes, 2);
    auto wrong = preset;
    wrong.id = juce::Uuid().toString();
    EXPECT_FALSE(processor.reconnectSelectedUserPreset(wrong, generation, 0));
    const auto saved = comparisonState(processor);
    processor.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_EQ(listener.changes, 2);
    EXPECT_FALSE(processor.getSelectedUserPreset());
    EXPECT_TRUE(processor.getPresetProvenance());
    EXPECT_FALSE(processor.setSelectedUserPreset(preset, generation, 0));
    const auto current = processor.getHistory().generation();
    ASSERT_TRUE(processor.reconnectSelectedUserPreset(preset, current, 0));
    EXPECT_EQ(listener.changes, 2);
    ASSERT_TRUE(processor.setSelectedUserPreset(std::nullopt, current, 0));
    EXPECT_EQ(listener.changes, 3);
    ASSERT_TRUE(processor.setSelectedUserPreset(std::nullopt, current, 0));
    EXPECT_EQ(listener.changes, 3);
    processor.removeListener(&listener);
}

TEST(Comparison, RecallUndoAndSoundOnlyCopyPreserveIndependentPresetBaselines)
{
    ImageControlProcessor processor;
    const auto first = comparisonPreset(processor, "A preset", -6.0F);
    ASSERT_TRUE(loadComparisonPreset(processor, first));
    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_TRUE(processor.getPresetPresentation().modified);
    EXPECT_EQ(processor.getPresetProvenance().value_or(PresetProvenance {}).id, first.id);
    ASSERT_TRUE(processor.getHistory().redo());
    EXPECT_FALSE(processor.getPresetPresentation().modified);
    ASSERT_TRUE(processor.selectComparisonSlot(1));
    const auto second = comparisonPreset(processor, "B preset", -3.0F);
    ASSERT_TRUE(loadComparisonPreset(processor, second));
    ASSERT_TRUE(processor.selectComparisonSlot(0));
    ASSERT_TRUE(processor.copyComparisonToOtherSlot());
    ASSERT_TRUE(processor.selectComparisonSlot(1));
    EXPECT_EQ(processor.getPresetProvenance().value_or(PresetProvenance {}).id, second.id);
    EXPECT_TRUE(processor.getPresetPresentation().modified);
    ASSERT_TRUE(processor.getHistory().undo());
    ASSERT_TRUE(processor.getHistory().undo());
    ASSERT_TRUE(processor.selectComparisonSlot(1));
    EXPECT_EQ(processor.getPresetProvenance().value_or(PresetProvenance {}).id, second.id);
    EXPECT_FALSE(processor.getPresetPresentation().modified);
}

TEST(Comparison, ReentrantSaveSeesPresetProvenanceBeforeFirstParameterNotification)
{
    ImageControlProcessor processor;
    auto preset = comparisonPreset(processor, "Atomic recall", -12.0F);
    preset.snapshot.at(midGainParameterId(0)) = -6.0F;
    ComparisonCallback callback;
    juce::MemoryBlock saved;
    callback.callback = [&] {
        EXPECT_EQ(processor.getPresetProvenance().value_or(PresetProvenance {}).id, preset.id);
        EXPECT_EQ(processor.getSelectedUserPreset().value_or(UserPreset {}).id, preset.id);
        saved = comparisonState(processor);
    };
    processor.getParameters().addParameterListener(midGainParameterId(0), &callback);
    ASSERT_TRUE(loadComparisonPreset(processor, preset));
    processor.getParameters().removeParameterListener(midGainParameterId(0), &callback);
    ASSERT_GT(saved.getSize(), 0U);
    ImageControlProcessor restored;
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    ASSERT_TRUE(restored.getPresetProvenance());
    EXPECT_EQ(restored.getPresetProvenance().value_or(PresetProvenance {}).id, preset.id);
    EXPECT_TRUE(
        sameProcessingState(restored.getPresetProvenance().value_or(PresetProvenance {}).baseline, preset.snapshot)
    );
    EXPECT_FALSE(restored.getSelectedUserPreset());
}

TEST(Comparison, ReentrantRestoreWinsPresetRecallAndRejectsStaleCompletion)
{
    ImageControlProcessor target;
    const auto targetPreset = comparisonPreset(target, "Restored target", -3.0F);
    ASSERT_TRUE(loadComparisonPreset(target, targetPreset));
    const auto state = comparisonState(target);
    ImageControlProcessor processor;
    auto preset = comparisonPreset(processor, "Interrupted", -12.0F);
    preset.snapshot.at(midGainParameterId(0)) = -9.0F;
    const auto before = processor.getPresetPresentation();
    ComparisonCallback callback;
    callback.callback = [&] { processor.setStateInformation(state.getData(), static_cast<int>(state.getSize())); };
    processor.getParameters().addParameterListener(midGainParameterId(0), &callback);
    EXPECT_FALSE(processor.loadUserPreset(preset, before.generation, before.comparisonSlot));
    processor.getParameters().removeParameterListener(midGainParameterId(0), &callback);
    EXPECT_NEAR(comparisonGain(processor), -3.0F, 0.001F);
    EXPECT_EQ(processor.getPresetProvenance().value_or(PresetProvenance {}).id, targetPreset.id);
    EXPECT_FALSE(processor.getSelectedUserPreset());
    EXPECT_FALSE(processor.getHistory().canUndo());
    EXPECT_FALSE(processor.loadUserPreset(preset, before.generation, before.comparisonSlot));
    EXPECT_FALSE(processor.setSelectedUserPreset(preset, before.generation, before.comparisonSlot));
    EXPECT_FALSE(processor.reconnectSelectedUserPreset(preset, before.generation, before.comparisonSlot));
    const auto current = processor.getPresetPresentation();
    EXPECT_FALSE(processor.loadUserPreset(preset, current.generation, 1));
    EXPECT_FALSE(processor.setSelectedUserPreset(preset, current.generation, 1));
    EXPECT_FALSE(processor.reconnectSelectedUserPreset(preset, current.generation, 1));
}
TEST(Comparison, InvalidPresetCommandsLeaveSoundProvenanceHistoryAndDirtyStateUntouched)
{
    ImageControlProcessor processor;
    const auto preset = comparisonPreset(processor, "Valid", -6.0F);
    ASSERT_TRUE(loadComparisonPreset(processor, preset));
    const auto before = processor.getPresetPresentation();
    const auto description = processor.getHistory().undoDescription();
    ComparisonDirtyListener dirty;
    processor.addListener(&dirty);
    auto invalid = preset;
    invalid.id = "invalid";
    EXPECT_FALSE(processor.loadUserPreset(invalid, before.generation, 0));
    EXPECT_FALSE(processor.setSelectedUserPreset(invalid, before.generation, 0));
    EXPECT_FALSE(processor.reconnectSelectedUserPreset(invalid, before.generation, 0));
    invalid = preset;
    invalid.snapshot.erase(OUTPUT_GAIN_ID);
    EXPECT_FALSE(processor.loadUserPreset(invalid, before.generation, 0));
    EXPECT_FALSE(processor.setSelectedUserPreset(invalid, before.generation, 0));
    EXPECT_FALSE(processor.reconnectSelectedUserPreset(invalid, before.generation, 0));
    EXPECT_TRUE(sameProcessingState(processor.getSoundSnapshot(), before.sound));
    EXPECT_TRUE(samePresetProvenance(processor.getPresetProvenance(), before.provenance));
    EXPECT_EQ(processor.getSelectedUserPreset().value_or(UserPreset {}).fingerprint, preset.fingerprint);
    EXPECT_EQ(processor.getHistory().undoDescription(), description);
    EXPECT_EQ(dirty.changes, 0);
    processor.removeListener(&dirty);
}

TEST(Comparison, SameUuidMayBeSelectedIndependentlyWithDifferentSlotBaselines)
{
    ImageControlProcessor processor;
    auto preset = comparisonPreset(processor, "Shared identity", -6.0F);
    ASSERT_TRUE(loadComparisonPreset(processor, preset));
    ASSERT_TRUE(processor.selectComparisonSlot(1));
    preset.name = "Shared renamed";
    preset.snapshot.at(OUTPUT_GAIN_ID) = -3.0F;
    ASSERT_TRUE(loadComparisonPreset(processor, preset));
    const auto state = comparisonState(processor);
    ImageControlProcessor restored;
    restored.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
    ASSERT_TRUE(restored.getPresetProvenance());
    EXPECT_EQ(restored.getPresetProvenance().value_or(PresetProvenance {}).id, preset.id);
    EXPECT_EQ(restored.getPresetProvenance().value_or(PresetProvenance {}).name, "Shared renamed");
    EXPECT_FALSE(restored.getPresetPresentation().modified);
    ASSERT_TRUE(restored.selectComparisonSlot(0));
    ASSERT_TRUE(restored.getPresetProvenance());
    EXPECT_EQ(restored.getPresetProvenance().value_or(PresetProvenance {}).id, preset.id);
    EXPECT_EQ(restored.getPresetProvenance().value_or(PresetProvenance {}).name, "Shared identity");
    EXPECT_FALSE(restored.getPresetPresentation().modified);
    EXPECT_NEAR(
        restored.getPresetProvenance().value_or(PresetProvenance {}).baseline.at(OUTPUT_GAIN_ID), -6.0F, 0.001F
    );
}

TEST(Comparison, MetadataDirtyCallbackMaySaveOrRestoreReentrantlyWithoutStaleRepublication)
{
    ImageControlProcessor target;
    const auto restoredPreset = comparisonPreset(target, "Latest", -3.0F);
    ASSERT_TRUE(loadComparisonPreset(target, restoredPreset));
    const auto restoredState = comparisonState(target);
    for (const bool load : {false, true}) {
        ImageControlProcessor processor;
        const auto preset = comparisonPreset(processor, "Metadata only", 0.0F);
        const auto context = processor.getPresetPresentation();
        ComparisonDirtyListener dirty;
        juce::MemoryBlock saved;
        dirty.callback = [&] {
            saved = comparisonState(processor);
            processor.setStateInformation(restoredState.getData(), static_cast<int>(restoredState.getSize()));
        };
        processor.addListener(&dirty);
        if (load) {
            EXPECT_FALSE(processor.loadUserPreset(preset, context.generation, context.comparisonSlot));
        } else {
            EXPECT_FALSE(processor.setSelectedUserPreset(preset, context.generation, context.comparisonSlot));
        }
        processor.removeListener(&dirty);
        EXPECT_EQ(dirty.changes, 1);
        EXPECT_EQ(processor.getPresetProvenance().value_or(PresetProvenance {}).id, restoredPreset.id);
        EXPECT_FALSE(processor.getSelectedUserPreset());
        EXPECT_NEAR(comparisonGain(processor), -3.0F, 0.001F);
        EXPECT_FALSE(processor.getHistory().canUndo());
        ASSERT_GT(saved.getSize(), 0U);
        ImageControlProcessor reentrantSave;
        reentrantSave.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
        ASSERT_TRUE(reentrantSave.getPresetProvenance());
        EXPECT_EQ(reentrantSave.getPresetProvenance().value_or(PresetProvenance {}).id, preset.id);
        EXPECT_FALSE(reentrantSave.getPresetPresentation().modified);
    }
}
TEST(Comparison, OptionalSingleSlotProvenanceDoesNotInventAnInactiveSelection)
{
    for (const int selected : {0, 1}) {
        ImageControlProcessor source;
        if (selected == 1) {
            ASSERT_TRUE(source.selectComparisonSlot(1));
        }
        const auto preset = comparisonPreset(source, "Only selected slot", -6.0F);
        ASSERT_TRUE(loadComparisonPreset(source, preset));
        const auto state = comparisonState(source);
        ImageControlProcessor restored;
        restored.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
        ASSERT_TRUE(restored.getPresetProvenance());
        EXPECT_EQ(restored.getPresetProvenance().value_or(PresetProvenance {}).id, preset.id);
        ASSERT_TRUE(restored.selectComparisonSlot(1 - selected));
        EXPECT_FALSE(restored.getPresetProvenance());
        EXPECT_FALSE(restored.getSelectedUserPreset());
        EXPECT_FALSE(restored.getPresetPresentation().modified);
    }
}

TEST(Comparison, ExplicitBaselineUpdateAloneDirtiesHostWithoutChangingSoundOrHistory)
{
    ImageControlProcessor processor;
    auto preset = comparisonPreset(processor, "Baseline", -6.0F);
    ASSERT_TRUE(loadComparisonPreset(processor, preset));
    const auto description = processor.getHistory().undoDescription();
    setComparisonGain(processor, -3.0F);
    EXPECT_TRUE(processor.getPresetPresentation().modified);
    const auto context = processor.getPresetPresentation();
    preset.snapshot = context.sound;
    preset.fingerprint = "updated-sound-revision";
    ComparisonDirtyListener dirty;
    processor.addListener(&dirty);
    ASSERT_TRUE(processor.setSelectedUserPreset(preset, context.generation, context.comparisonSlot));
    EXPECT_EQ(dirty.changes, 1);
    EXPECT_FALSE(processor.getPresetPresentation().modified);
    EXPECT_NEAR(comparisonGain(processor), -3.0F, 0.001F);
    EXPECT_EQ(processor.getHistory().undoDescription(), description);
    processor.removeListener(&dirty);
}
TEST(Comparison, ValidFileRecallIsCleanWithoutRewritingSourceFloatsAndRepresentableAutomationIsModified)
{
    ImageControlProcessor processor;
    const auto directory = juce::File::getSpecialLocation(juce::File::tempDirectory)
                               .getChildFile("imagecontrol-provenance-" + juce::Uuid().toString());
    const UserPresets library(processor.getParameters(), directory);
    for (const float gain : {-6.0F, -3.0F, -7.7F, 2.3F}) {
        SCOPED_TRACE(gain);
        auto sound = processor.getSoundSnapshot();
        sound.at(OUTPUT_GAIN_ID) = gain;
        sound.at(midGainParameterId(0)) = -3.0F;
        sound.at(panParameterId(1)) = 17.3F;
        sound.at(widthParameterId(2)) = 0.73F;
        sound.at(recoverParameterId(3)) = 23.7F;
        const auto saved = library.saveAs("Source " + juce::String(gain), sound);
        ASSERT_TRUE(saved.has_value());
        const auto loaded = library.load(saved.value());
        ASSERT_TRUE(loaded.has_value());
        ASSERT_TRUE(loadComparisonPreset(processor, loaded.value()));
        auto presentation = processor.getPresetPresentation();
        EXPECT_FALSE(presentation.modified);
        EXPECT_TRUE(sameProcessingState(presentation.provenance.value_or(PresetProvenance {}).baseline, sound));
        EXPECT_TRUE(sameProcessingState(presentation.selection.value_or(UserPreset {}).snapshot, sound));
        EXPECT_FLOAT_EQ(presentation.sound.at(recoverParameterId(3)), 24.0F);
        EXPECT_FLOAT_EQ(
            presentation.provenance.value_or(PresetProvenance {}).baseline.at(recoverParameterId(3)), 23.7F
        );
        const auto state = comparisonState(processor);
        ImageControlProcessor restored;
        restored.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
        EXPECT_FALSE(restored.getPresetPresentation().modified);
        EXPECT_FLOAT_EQ(restored.getSoundSnapshot().at(recoverParameterId(3)), 24.0F);
        ASSERT_TRUE(restored.selectComparisonSlot(1));
        ASSERT_TRUE(restored.selectComparisonSlot(0));
        EXPECT_FALSE(restored.getPresetPresentation().modified);
        EXPECT_FLOAT_EQ(restored.getSoundSnapshot().at(recoverParameterId(3)), 24.0F);
        auto& recovery = *processor.getParameters().getParameter(recoverParameterId(3));
        recovery.setValueNotifyingHost(23.6F / 200.0F);
        EXPECT_FLOAT_EQ(processor.getSoundSnapshot().at(recoverParameterId(3)), 24.0F);
        EXPECT_FALSE(processor.getPresetPresentation().modified);
        recovery.setValueNotifyingHost(24.5F / 200.0F);
        EXPECT_FLOAT_EQ(processor.getSoundSnapshot().at(recoverParameterId(3)), 25.0F);
        EXPECT_TRUE(processor.getPresetPresentation().modified);
        ASSERT_TRUE(loadComparisonPreset(processor, loaded.value()));
        EXPECT_FALSE(processor.getPresetPresentation().modified);
        setComparisonGain(processor, gain + 0.1F);
        presentation = processor.getPresetPresentation();
        EXPECT_TRUE(presentation.modified);
        EXPECT_FALSE(juce::exactlyEqual(presentation.sound.at(OUTPUT_GAIN_ID), sound.at(OUTPUT_GAIN_ID)));
        ASSERT_TRUE(loadComparisonPreset(processor, loaded.value()));
        EXPECT_FALSE(processor.getPresetPresentation().modified);
    }
    EXPECT_TRUE(directory.deleteRecursively());
}

TEST(Comparison, AtomicRenamePreservesBaselineAndPublishesActualRevisionBeforeDirtyNotification)
{
    ImageControlProcessor processor;
    auto preset = comparisonPreset(processor, "Before rename", -6.0F);
    ASSERT_TRUE(loadComparisonPreset(processor, preset));
    setComparisonGain(processor, -3.0F);
    const auto before = processor.getPresetPresentation();
    preset.name = "After rename";
    preset.fingerprint = "renamed-actual-revision";
    preset.snapshot.at(OUTPUT_GAIN_ID) = -12.0F;
    ComparisonDirtyListener dirty;
    dirty.callback = [&] {
        const auto during = processor.getPresetPresentation();
        EXPECT_EQ(during.provenance.value_or(PresetProvenance {}).name, preset.name);
        EXPECT_EQ(during.selection.value_or(UserPreset {}).fingerprint, preset.fingerprint);
        EXPECT_TRUE(sameProcessingState(during.selection.value_or(UserPreset {}).snapshot, preset.snapshot));
        EXPECT_TRUE(sameProcessingState(
            during.provenance.value_or(PresetProvenance {}).baseline,
            before.provenance.value_or(PresetProvenance {}).baseline
        ));
        EXPECT_TRUE(during.modified);
    };
    processor.addListener(&dirty);
    ASSERT_TRUE(processor.renameSelectedUserPreset(preset, before.generation, before.comparisonSlot));
    EXPECT_EQ(dirty.changes, 1);
    EXPECT_NEAR(comparisonGain(processor), -3.0F, 0.001F);
    ASSERT_TRUE(processor.renameSelectedUserPreset(preset, before.generation, before.comparisonSlot));
    EXPECT_EQ(dirty.changes, 1);
    auto wrong = preset;
    wrong.id = juce::Uuid().toString();
    EXPECT_FALSE(processor.renameSelectedUserPreset(wrong, before.generation, before.comparisonSlot));
    EXPECT_FALSE(processor.renameSelectedUserPreset(preset, before.generation, 1));
    const auto state = comparisonState(processor);
    processor.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
    EXPECT_FALSE(processor.renameSelectedUserPreset(preset, before.generation, before.comparisonSlot));
    EXPECT_EQ(dirty.changes, 1);
    processor.removeListener(&dirty);
}
TEST(Comparison, SmallestPublishedRepresentableCrossoverAutomationMarksPresetModifiedExactly)
{
    ImageControlProcessor processor;
    auto preset = comparisonPreset(processor, "Exact crossover", -6.0F);
    preset.snapshot.at(crossoverParameterId(0)) = 137.23F;
    ASSERT_TRUE(loadComparisonPreset(processor, preset));
    const auto clean = processor.getPresetPresentation();
    ASSERT_FALSE(clean.modified);
    auto& parameter = *processor.getParameters().getParameter(crossoverParameterId(0));
    auto normalized = parameter.getValue();
    auto changed = clean.sound;
    for (int step = 0; step < 32 && sameProcessingState(changed, clean.sound); ++step) {
        normalized = std::nextafter(normalized, std::numeric_limits<float>::infinity());
        parameter.setValueNotifyingHost(normalized);
        changed = processor.getSoundSnapshot();
    }
    ASSERT_FALSE(sameProcessingState(changed, clean.sound));
    EXPECT_TRUE(processor.getPresetPresentation().modified);
    EXPECT_TRUE(
        sameProcessingState(processor.getPresetProvenance().value_or(PresetProvenance {}).baseline, preset.snapshot)
    );
    ASSERT_TRUE(loadComparisonPreset(processor, preset));
    EXPECT_FALSE(processor.getPresetPresentation().modified);
}
TEST(Comparison, LegacyProvenanceWithoutEffectiveBaselineLoadsAndRetainsSourceSnapshot)
{
    ImageControlProcessor processor;
    auto preset = comparisonPreset(processor, "Legacy source", -6.0F);
    preset.snapshot.at(crossoverParameterId(0)) = 40.179798F;
    ASSERT_TRUE(loadComparisonPreset(processor, preset));
    auto state = comparisonState(processor);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(state.getData(), static_cast<int>(state.getSize()));
    auto* slot = xml->getChildByName("PresetProvenanceState")->getFirstChildElement();
    slot->removeChildElement(slot->getChildByName("EffectiveBaseline"), true);
    juce::AudioProcessor::copyXmlToBinary(*xml, state);
    ImageControlProcessor restored;
    restored.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
    EXPECT_FALSE(restored.getPresetPresentation().modified);
    EXPECT_TRUE(
        sameProcessingState(restored.getPresetProvenance().value_or(PresetProvenance {}).baseline, preset.snapshot)
    );
    ASSERT_TRUE(restored.selectComparisonSlot(1));
    ASSERT_TRUE(restored.selectComparisonSlot(0));
    EXPECT_FALSE(restored.getPresetPresentation().modified);
}

TEST(Comparison, ArbitrarySkewedCrossoversRemainCleanOrModifiedAcrossRepeatedComparisonAndHostRecall)
{
    for (const float frequency : {40.179798F, 137.23F, 21.123457F, 333.33334F, 1234.5677F}) {
        for (const bool automate : {false, true}) {
            SCOPED_TRACE(frequency);
            SCOPED_TRACE(automate);
            auto processor = std::make_unique<ImageControlProcessor>();
            auto preset = comparisonPreset(*processor, "Repeated skewed recall", -6.0F);
            preset.snapshot.at(crossoverParameterId(0)) = frequency;
            ASSERT_TRUE(loadComparisonPreset(*processor, preset));
            ASSERT_FALSE(processor->getPresetPresentation().modified);
            if (automate) {
                auto& parameter = *processor->getParameters().getParameter(crossoverParameterId(0));
                auto normalized = parameter.getValue();
                const auto clean = processor->getSoundSnapshot();
                for (int step = 0; step < 32 && sameProcessingState(clean, processor->getSoundSnapshot()); ++step) {
                    normalized = std::nextafter(normalized, std::numeric_limits<float>::infinity());
                    parameter.setValueNotifyingHost(normalized);
                }
                ASSERT_FALSE(sameProcessingState(clean, processor->getSoundSnapshot()));
                ASSERT_TRUE(processor->getPresetPresentation().modified);
            }
            for (int repetition = 0; repetition < 5; ++repetition) {
                SCOPED_TRACE(repetition);
                ASSERT_TRUE(processor->selectComparisonSlot(1));
                ASSERT_TRUE(processor->selectComparisonSlot(0));
                EXPECT_EQ(processor->getPresetPresentation().modified, automate);
                const auto state = comparisonState(*processor);
                auto restored = std::make_unique<ImageControlProcessor>();
                restored->setStateInformation(state.getData(), static_cast<int>(state.getSize()));
                processor = std::move(restored);
                EXPECT_EQ(processor->getPresetPresentation().modified, automate);
                EXPECT_TRUE(sameProcessingState(
                    processor->getPresetProvenance().value_or(PresetProvenance {}).baseline, preset.snapshot
                ));
            }
        }
    }
}
TEST(Comparison, SkewedPresetRecallUndoRedoKeepsCleanReferenceAcrossRepeatedReplay)
{
    for (const float frequency : {40.179798F, 137.23F, 21.123457F, 333.33334F, 1234.5677F}) {
        SCOPED_TRACE(frequency);
        ImageControlProcessor processor;
        auto preset = comparisonPreset(processor, "History skewed recall", -6.0F);
        preset.snapshot.at(crossoverParameterId(0)) = frequency;
        ASSERT_TRUE(loadComparisonPreset(processor, preset));
        ASSERT_FALSE(processor.getPresetPresentation().modified);
        for (int repetition = 0; repetition < 5; ++repetition) {
            SCOPED_TRACE(repetition);
            ASSERT_TRUE(processor.getHistory().undo());
            EXPECT_TRUE(processor.getPresetPresentation().modified);
            ASSERT_TRUE(processor.getHistory().redo());
            EXPECT_FALSE(processor.getPresetPresentation().modified);
            EXPECT_TRUE(sameProcessingState(
                processor.getPresetProvenance().value_or(PresetProvenance {}).baseline, preset.snapshot
            ));
        }
    }
}

TEST(Comparison, SkewedHistoryReplayPreservesGenuineModificationAndUntouchedReferenceIds)
{
    ImageControlProcessor processor;
    auto preset = comparisonPreset(processor, "Partial replay", -6.0F);
    preset.snapshot.at(crossoverParameterId(0)) = 137.23F;
    ASSERT_TRUE(loadComparisonPreset(processor, preset));
    auto& crossover = *processor.getParameters().getParameter(crossoverParameterId(0));
    const auto clean = processor.getPresetPresentation();
    processor.getHistory().beginEdit("Representable crossover edit");
    processor.getHistory().touch(crossoverParameterId(0));
    auto normalized = crossover.getValue();
    for (int step = 0; step < 32 && sameProcessingState(clean.sound, processor.getSoundSnapshot()); ++step) {
        normalized = std::nextafter(normalized, std::numeric_limits<float>::infinity());
        crossover.setValueNotifyingHost(normalized);
    }
    processor.getHistory().endEdit();
    ASSERT_TRUE(processor.getPresetPresentation().modified);
    const auto outputReference = clean.provenance.value_or(PresetProvenance {})
                                     .effectiveBaseline.value_or(ProcessingSnapshot {})
                                     .at(OUTPUT_GAIN_ID);
    for (int repetition = 0; repetition < 5; ++repetition) {
        SCOPED_TRACE(repetition);
        ASSERT_TRUE(processor.getHistory().undo());
        EXPECT_FALSE(processor.getPresetPresentation().modified);
        ASSERT_TRUE(processor.getHistory().redo());
        EXPECT_TRUE(processor.getPresetPresentation().modified);
        const auto provenance = processor.getPresetProvenance().value_or(PresetProvenance {});
        EXPECT_TRUE(
            juce::exactlyEqual(
                provenance.effectiveBaseline.value_or(ProcessingSnapshot {}).at(OUTPUT_GAIN_ID), outputReference
            )
        );
        EXPECT_TRUE(sameProcessingState(provenance.baseline, preset.snapshot));
    }
}

TEST(Comparison, PresetReplayProvenanceIsPublishedBeforeReentrantSaveAndRestoreWins)
{
    ImageControlProcessor processor;
    auto preset = comparisonPreset(processor, "Reentrant replay", 0.0F);
    preset.snapshot.at(crossoverParameterId(0)) = 40.179798F;
    ASSERT_TRUE(loadComparisonPreset(processor, preset));
    ASSERT_TRUE(processor.getHistory().undo());
    ComparisonCallback callback;
    bool sawClean = false;
    callback.callback = [&] {
        const auto state = comparisonState(processor);
        ImageControlProcessor saved;
        saved.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
        sawClean = !saved.getPresetPresentation().modified;
    };
    processor.getParameters().addParameterListener(crossoverParameterId(0), &callback);
    ASSERT_TRUE(processor.getHistory().redo());
    EXPECT_TRUE(sawClean);
    ASSERT_TRUE(processor.getHistory().undo());
    ImageControlProcessor target;
    const auto targetPreset = comparisonPreset(target, "Restore wins replay", -3.0F);
    ASSERT_TRUE(loadComparisonPreset(target, targetPreset));
    const auto state = comparisonState(target);
    callback.callback = [&] { processor.setStateInformation(state.getData(), static_cast<int>(state.getSize())); };
    EXPECT_FALSE(processor.getHistory().redo());
    processor.getParameters().removeParameterListener(crossoverParameterId(0), &callback);
    EXPECT_EQ(processor.getPresetProvenance().value_or(PresetProvenance {}).id, targetPreset.id);
    EXPECT_FALSE(processor.getPresetPresentation().modified);
    EXPECT_FALSE(processor.getHistory().canUndo());
}
}  // namespace esgrove::image_control::test
