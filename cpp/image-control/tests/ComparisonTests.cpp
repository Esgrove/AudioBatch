/// Tests persistent processor-owned A/B sounds and their single chronological local undo stream.
/// Host state remains authoritative, including headless automation, legacy migration, reentrant saves,
/// and the preset provenance each slot carries through host state.

#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "ProcessingState.h"
#include "tests/ComparisonTestSupport.h"

#include <gtest/gtest.h>

#include <array>
#include <cstddef>
#include <functional>
#include <latch>
#include <memory>
#include <optional>
#include <thread>

namespace esgrove::image_control::test
{
TEST(Comparison, SwitchingCapturesHeadlessAutomationAndLeavesAuditionControlsAlone)
{
    ImageControlProcessor processor;
    setComparisonGain(processor, -6.0F);
    for (const auto& parameterId : {juce::String(BYPASS_ID), juce::String(DELTA_ID), soloParameterId(0)}) {
        processor.getParameters().getParameter(parameterId)->setValueNotifyingHost(1.0F);
    }
    ASSERT_TRUE(processor.selectComparisonSlot(1));
    EXPECT_NEAR(comparisonGain(processor), 0.0F, 0.001F);
    setComparisonGain(processor, -3.0F);
    ASSERT_TRUE(processor.selectComparisonSlot(0));
    EXPECT_NEAR(comparisonGain(processor), -6.0F, 0.001F);
    for (const auto& parameterId : {juce::String(BYPASS_ID), juce::String(DELTA_ID), soloParameterId(0)}) {
        EXPECT_NEAR(plainValue(*processor.getParameters().getParameter(parameterId)), 1.0F, 0.001F);
    }
    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_EQ(processor.getActiveComparisonSlot(), 1);
    EXPECT_NEAR(comparisonGain(processor), -3.0F, 0.001F);
    ASSERT_TRUE(processor.getHistory().redo());
    EXPECT_EQ(processor.getActiveComparisonSlot(), 0);
    EXPECT_NEAR(comparisonGain(processor), -6.0F, 0.001F);
    EXPECT_FALSE(processor.selectComparisonSlot(-1));
    EXPECT_FALSE(processor.selectComparisonSlot(2));
    EXPECT_FALSE(processor.selectComparisonSlot(0));
}

TEST(Comparison, CopySwitchAndPresetRecallShareChronologicalDeltaHistory)
{
    ImageControlProcessor processor;
    setComparisonGain(processor, -6.0F);
    ASSERT_TRUE(processor.copyComparisonToOtherSlot());
    EXPECT_NEAR(comparisonGain(processor), -6.0F, 0.001F);
    ASSERT_TRUE(processor.selectComparisonSlot(1));
    auto preset = processor.getSoundSnapshot();
    preset.at(OUTPUT_GAIN_ID) = -12.0F;
    preset.at(MONO_ID) = 1.0F;
    ASSERT_TRUE(processor.loadSoundSnapshot(preset, "Recall test preset"));
    EXPECT_EQ(processor.getHistory().undoDescription(), "Recall test preset");
    // Unrelated automation must not be rewritten by preset undo, slot undo, or metadata-only copy undo.
    auto& pan = *processor.getParameters().getParameter(panParameterId(3));
    pan.setValueNotifyingHost(pan.convertTo0to1(25.0F));
    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_NEAR(comparisonGain(processor), -6.0F, 0.001F);
    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_EQ(processor.getActiveComparisonSlot(), 0);
    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_NEAR(plainValue(pan), 25.0F, 0.001F);
    ASSERT_TRUE(processor.getHistory().redo());
    EXPECT_NEAR(plainValue(pan), 25.0F, 0.001F);
    ASSERT_TRUE(processor.getHistory().redo());
    ASSERT_TRUE(processor.getHistory().redo());
    EXPECT_NEAR(comparisonGain(processor), -12.0F, 0.001F);
    EXPECT_NEAR(plainValue(pan), 25.0F, 0.001F);
}

TEST(Comparison, BothSelectedSlotsPersistAndLiveTopLevelParametersRemainAuthoritative)
{
    for (const int selected : {0, 1}) {
        ImageControlProcessor source;
        setComparisonGain(source, -6.0F);
        ASSERT_TRUE(source.selectComparisonSlot(1));
        setComparisonGain(source, -3.0F);
        if (selected == 0) {
            ASSERT_TRUE(source.selectComparisonSlot(0));
        }
        auto state = comparisonState(source);
        const auto xml = juce::AudioProcessor::getXmlFromBinary(state.getData(), static_cast<int>(state.getSize()));
        ASSERT_NE(xml, nullptr);
        // Simulate a host changing a top-level parameter without patching the selected saved A/B copy.
        xml->getChildByAttribute("id", OUTPUT_GAIN_ID)->setAttribute("value", -9.0);
        juce::AudioProcessor::copyXmlToBinary(*xml, state);
        ImageControlProcessor restored;
        restored.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
        EXPECT_EQ(restored.getActiveComparisonSlot(), selected);
        EXPECT_NEAR(comparisonGain(restored), -9.0F, 0.001F);
        EXPECT_FALSE(restored.getHistory().canUndo());
        ASSERT_TRUE(restored.selectComparisonSlot(1 - selected));
        EXPECT_NEAR(comparisonGain(restored), selected == 0 ? -3.0F : -6.0F, 0.001F);
        ASSERT_TRUE(restored.selectComparisonSlot(selected));
        EXPECT_NEAR(comparisonGain(restored), -9.0F, 0.001F);
    }
}

TEST(Comparison, SaveCapturesActiveHeadlessAutomationWithoutAnEditor)
{
    ImageControlProcessor source;
    ASSERT_TRUE(source.selectComparisonSlot(1));
    setComparisonGain(source, -9.0F);
    const auto state = comparisonState(source);
    ImageControlProcessor restored;
    restored.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
    EXPECT_EQ(restored.getActiveComparisonSlot(), 1);
    EXPECT_NEAR(comparisonGain(restored), -9.0F, 0.001F);
    ASSERT_TRUE(restored.selectComparisonSlot(0));
    EXPECT_NEAR(comparisonGain(restored), 0.0F, 0.001F);
    ASSERT_TRUE(restored.selectComparisonSlot(1));
    EXPECT_NEAR(comparisonGain(restored), -9.0F, 0.001F);
}

TEST(Comparison, MissingMalformedAndFutureMetadataSafelySeedBothSlotsFromRestoredSound)
{
    ImageControlProcessor source;
    setComparisonGain(source, -9.0F);
    const auto saved = comparisonState(source);
    for (const int format : {0, 1, 2}) {
        const auto xml = juce::AudioProcessor::getXmlFromBinary(saved.getData(), static_cast<int>(saved.getSize()));
        ASSERT_NE(xml, nullptr);
        auto* comparison = xml->getChildByName("ComparisonState");
        ASSERT_NE(comparison, nullptr);
        if (format == 0) {
            xml->removeChildElement(comparison, true);
        } else if (format == 1) {
            comparison->setAttribute("version", 99);
        } else {
            comparison->getFirstChildElement()->deleteAllChildElements();
        }
        juce::MemoryBlock state;
        juce::AudioProcessor::copyXmlToBinary(*xml, state);
        ImageControlProcessor restored;
        setComparisonGain(restored, 6.0F);
        restored.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
        EXPECT_EQ(restored.getActiveComparisonSlot(), 0);
        ASSERT_TRUE(restored.selectComparisonSlot(1));
        EXPECT_NEAR(comparisonGain(restored), -9.0F, 0.001F);
    }
}

TEST(Comparison, LegacyMissingParametersUseDefaultsOnAnAlreadyEditedInstance)
{
    ImageControlProcessor source;
    auto state = comparisonState(source);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(state.getData(), static_cast<int>(state.getSize()));
    ASSERT_NE(xml, nullptr);
    xml->removeChildElement(xml->getChildByName("ComparisonState"), true);
    xml->removeChildElement(xml->getChildByAttribute("id", MONO_ID), true);
    xml->removeChildElement(xml->getChildByAttribute("id", widthParameterId(0)), true);
    juce::AudioProcessor::copyXmlToBinary(*xml, state);
    ImageControlProcessor restored;
    restored.getParameters().getParameter(MONO_ID)->setValueNotifyingHost(1.0F);
    restored.getParameters().getParameter(widthParameterId(0))->setValueNotifyingHost(0.0F);
    restored.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
    EXPECT_NEAR(restored.getSoundSnapshot().at(MONO_ID), 0.0F, 0.001F);
    EXPECT_NEAR(restored.getSoundSnapshot().at(widthParameterId(0)), 1.0F, 0.001F);
    ASSERT_TRUE(restored.selectComparisonSlot(1));
    EXPECT_NEAR(restored.getSoundSnapshot().at(MONO_ID), 0.0F, 0.001F);
    EXPECT_NEAR(restored.getSoundSnapshot().at(widthParameterId(0)), 1.0F, 0.001F);
}

TEST(Comparison, ConcurrentSavesAndRestoresKeepSelectedSnapshotPairedWithTopLevelSound)
{
    ImageControlProcessor first;
    setComparisonGain(first, -6.0F);
    ImageControlProcessor second;
    ASSERT_TRUE(second.selectComparisonSlot(1));
    setComparisonGain(second, -3.0F);
    const auto firstState = comparisonState(first);
    const auto secondState = comparisonState(second);
    ImageControlProcessor processor;
    std::latch start(2);
    std::jthread restores([&] {
        start.arrive_and_wait();
        for (int iteration = 0; iteration < 100; ++iteration) {
            const auto& state = iteration % 2 == 0 ? firstState : secondState;
            processor.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
        }
    });
    start.arrive_and_wait();
    for (int iteration = 0; iteration < 100; ++iteration) {
        const auto state = comparisonState(processor);
        const auto xml = juce::AudioProcessor::getXmlFromBinary(state.getData(), static_cast<int>(state.getSize()));
        ASSERT_NE(xml, nullptr);
        const auto* comparison = xml->getChildByName("ComparisonState");
        ASSERT_NE(comparison, nullptr);
        const auto* slot = comparison->getChildByAttribute("id", comparison->getStringAttribute("active"));
        ASSERT_NE(slot, nullptr);
        const auto* sound = slot->getChildByName("SoundState");
        ASSERT_NE(sound, nullptr);
        const auto* topLevel = xml->getChildByAttribute("id", OUTPUT_GAIN_ID);
        const auto* stored = sound->getChildByAttribute("id", OUTPUT_GAIN_ID);
        ASSERT_NE(topLevel, nullptr);
        ASSERT_NE(stored, nullptr);
        EXPECT_DOUBLE_EQ(topLevel->getDoubleAttribute("value"), stored->getDoubleAttribute("value"));
    }
    restores.join();
}

TEST(Comparison, ReentrantHostRestoreAbortsRemainingLocalAndUndoWrites)
{
    ImageControlProcessor target;
    setComparisonGain(target, -3.0F);
    const auto state = comparisonState(target);
    for (const bool replay : {false, true}) {
        ImageControlProcessor processor;
        auto preset = processor.getSoundSnapshot();
        preset.at("band1_mid") = -12.0F;
        preset.at(OUTPUT_GAIN_ID) = -12.0F;
        if (replay) {
            ASSERT_TRUE(processor.loadSoundSnapshot(preset, "Before restore"));
        }
        ComparisonCallback listener;
        listener.callback = [&] { processor.setStateInformation(state.getData(), static_cast<int>(state.getSize())); };
        processor.getParameters().addParameterListener("band1_mid", &listener);
        if (replay) {
            EXPECT_FALSE(processor.getHistory().undo());
        } else {
            EXPECT_FALSE(processor.loadSoundSnapshot(preset, "Interrupted recall"));
        }
        processor.getParameters().removeParameterListener("band1_mid", &listener);
        EXPECT_NEAR(comparisonGain(processor), -3.0F, 0.001F);
        EXPECT_FALSE(processor.getHistory().canUndo());
        EXPECT_FALSE(processor.getHistory().canRedo());
    }
}

TEST(Comparison, ReentrantRestoreSaveRetainsConsistentSelectedSlotAndCompleteTargetSound)
{
    ImageControlProcessor source;
    setComparisonGain(source, -6.0F);
    ASSERT_TRUE(source.selectComparisonSlot(1));
    setComparisonGain(source, -3.0F);
    const auto state = comparisonState(source);
    ImageControlProcessor restored;
    ComparisonCallback listener;
    juce::MemoryBlock reentrant;
    listener.callback = [&] { reentrant = comparisonState(restored); };
    restored.getParameters().addParameterListener(OUTPUT_GAIN_ID, &listener);
    std::thread worker([&] { restored.setStateInformation(state.getData(), static_cast<int>(state.getSize())); });
    worker.join();
    restored.getParameters().removeParameterListener(OUTPUT_GAIN_ID, &listener);
    ASSERT_GT(reentrant.getSize(), 0U);
    ImageControlProcessor roundTrip;
    roundTrip.setStateInformation(reentrant.getData(), static_cast<int>(reentrant.getSize()));
    EXPECT_EQ(roundTrip.getActiveComparisonSlot(), 1);
    EXPECT_NEAR(comparisonGain(roundTrip), -3.0F, 0.001F);
    ASSERT_TRUE(roundTrip.selectComparisonSlot(0));
    EXPECT_NEAR(comparisonGain(roundTrip), -6.0F, 0.001F);
}
TEST(Comparison, ProvenanceRoundTripsBothSlotsCleanAndModifiedWithoutLibraryFiles)
{
    for (const int selected : {0, 1}) {
        for (const bool modified : {false, true}) {
            SCOPED_TRACE(selected);
            SCOPED_TRACE(modified);
            ImageControlProcessor source;
            const auto first = comparisonPreset(source, "Missing A", -6.0F);
            ASSERT_FALSE(first.file.exists());
            ASSERT_TRUE(loadComparisonPreset(source, first));
            if (modified) {
                setComparisonGain(source, -9.0F);
            }
            ASSERT_TRUE(source.selectComparisonSlot(1));
            const auto second = comparisonPreset(source, "Missing B", -3.0F);
            ASSERT_TRUE(loadComparisonPreset(source, second));
            if (modified) {
                setComparisonGain(source, -12.0F);
            }
            if (selected == 0) {
                ASSERT_TRUE(source.selectComparisonSlot(0));
            }
            const auto state = comparisonState(source);
            ImageControlProcessor restored;
            restored.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
            EXPECT_EQ(restored.getActiveComparisonSlot(), selected);
            for (const int slot : {selected, 1 - selected}) {
                if (slot != restored.getActiveComparisonSlot()) {
                    ASSERT_TRUE(restored.selectComparisonSlot(slot));
                }
                const auto presentation = restored.getPresetPresentation();
                const auto& expected = slot == 0 ? first : second;
                ASSERT_TRUE(presentation.provenance);
                EXPECT_EQ(presentation.provenance->id, expected.id);
                EXPECT_EQ(presentation.provenance->name, expected.name);
                EXPECT_TRUE(sameProcessingState(presentation.provenance->baseline, expected.snapshot));
                EXPECT_EQ(presentation.modified, modified);
                EXPECT_FALSE(presentation.selection);
                EXPECT_FALSE(restored.getSelectedUserPreset());
                EXPECT_NEAR(
                    comparisonGain(restored),
                    modified ? (slot == 0 ? -9.0F : -12.0F) : (slot == 0 ? -6.0F : -3.0F),
                    0.001F
                );
            }
            const auto xml = juce::AudioProcessor::getXmlFromBinary(state.getData(), static_cast<int>(state.getSize()));
            ASSERT_NE(xml, nullptr);
            const auto* metadata = xml->getChildByName("PresetProvenanceState");
            ASSERT_NE(metadata, nullptr);
            EXPECT_EQ(metadata->getStringAttribute("version"), "1");
            EXPECT_EQ(xml->getChildByName("ComparisonState")->getStringAttribute("version"), "1");
            EXPECT_FALSE(metadata->toString().contains(first.file.getFullPathName()));
            EXPECT_FALSE(metadata->toString().contains(first.fingerprint));
        }
    }
}

TEST(Comparison, ProvenanceMetadataFallbackNeverDamagesValidComparisonOrSound)
{
    ImageControlProcessor source;
    const auto first = comparisonPreset(source, "First", -6.0F);
    ASSERT_TRUE(loadComparisonPreset(source, first));
    ASSERT_TRUE(source.selectComparisonSlot(1));
    const auto second = comparisonPreset(source, "Second", -3.0F);
    ASSERT_TRUE(loadComparisonPreset(source, second));
    const auto saved = comparisonState(source);
    const std::array<std::function<void(juce::XmlElement&, juce::XmlElement&)>, 23> corruptions {
        [](auto& root, auto& metadata) { root.removeChildElement(&metadata, true); },
        [](auto&, auto& metadata) { metadata.setAttribute("version", 2); },
        [](auto&, auto& metadata) { metadata.setAttribute("version", "1junk"); },
        [](auto& root, auto& metadata) { root.addChildElement(new juce::XmlElement(metadata)); },
        [](auto&, auto& metadata) { metadata.setAttribute("unexpected", true); },
        [](auto&, auto& metadata) { metadata.getFirstChildElement()->setAttribute("id", "2"); },
        [](auto&, auto& metadata) { metadata.getFirstChildElement()->setAttribute("id", "0junk"); },
        [](auto&, auto& metadata) { metadata.addChildElement(new juce::XmlElement(*metadata.getFirstChildElement())); },
        [](auto&, auto& metadata) { metadata.getFirstChildElement()->setAttribute("presetId", "not-a-uuid"); },
        [](auto&, auto& metadata) {
            metadata.getFirstChildElement()->setAttribute("presetId", juce::String::repeatedString("0", 32));
        },
        [](auto&, auto& metadata) {
            metadata.getFirstChildElement()->setAttribute("presetId", "ABCDEF0123456789ABCDEF0123456789");
        },
        [](auto&, auto& metadata) { metadata.getFirstChildElement()->setAttribute("name", "../unsafe"); },
        [](auto&, auto& metadata) { metadata.getFirstChildElement()->setAttribute("name", ""); },
        [](auto&, auto& metadata) { metadata.getFirstChildElement()->removeAttribute("name"); },
        [](auto&, auto& metadata) { metadata.getFirstChildElement()->deleteAllChildElements(); },
        [](auto&, auto& metadata) {
            metadata.getFirstChildElement()->getFirstChildElement()->setAttribute("version", 4);
        },
        [](auto&, auto& metadata) {
            metadata.getFirstChildElement()->getFirstChildElement()->getFirstChildElement()->setAttribute(
                "value", "NaN"
            );
        },
        [](auto&, auto& metadata) {
            metadata.getFirstChildElement()->getFirstChildElement()->getFirstChildElement()->setAttribute(
                "value", 1.0e20
            );
        },
        [](auto&, auto& metadata) { metadata.createNewChildElement("Unknown"); },
        [](auto&, auto& metadata) { metadata.getFirstChildElement()->createNewChildElement("Unknown"); },
        [](auto&, auto& metadata) {
            metadata.getFirstChildElement()->getChildByName("EffectiveBaseline")->deleteAllChildElements();
        },
        [](auto&, auto& metadata) {
            metadata.getFirstChildElement()->getChildByName("EffectiveBaseline")->setAttribute("unknown", true);
        },
        [](auto&, auto& metadata) {
            metadata.getFirstChildElement()
                ->getChildByName("EffectiveBaseline")
                ->getFirstChildElement()
                ->getFirstChildElement()
                ->setAttribute("value", "NaN");
        },
    };
    for (std::size_t index = 0; index < corruptions.size(); ++index) {
        SCOPED_TRACE(index);
        const auto xml = juce::AudioProcessor::getXmlFromBinary(saved.getData(), static_cast<int>(saved.getSize()));
        ASSERT_NE(xml, nullptr);
        auto* metadata = xml->getChildByName("PresetProvenanceState");
        ASSERT_NE(metadata, nullptr);
        corruptions.at(index)(*xml, *metadata);
        juce::MemoryBlock state;
        juce::AudioProcessor::copyXmlToBinary(*xml, state);
        ImageControlProcessor restored;
        ASSERT_TRUE(loadComparisonPreset(restored, first));
        restored.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
        EXPECT_EQ(restored.getActiveComparisonSlot(), 1);
        EXPECT_NEAR(comparisonGain(restored), -3.0F, 0.001F);
        EXPECT_FALSE(restored.getPresetProvenance());
        EXPECT_FALSE(restored.getSelectedUserPreset());
        ASSERT_TRUE(restored.selectComparisonSlot(0));
        EXPECT_NEAR(comparisonGain(restored), -6.0F, 0.001F);
        EXPECT_FALSE(restored.getPresetProvenance());
        EXPECT_FALSE(restored.getSelectedUserPreset());
        const auto parameterTree = restored.getParameters().copyState();
        EXPECT_FALSE(parameterTree.getChildWithName("PresetProvenanceState").isValid());
        EXPECT_FALSE(parameterTree.getChildWithName("ComparisonState").isValid());
        EXPECT_FALSE(parameterTree.getChildWithName("EditorState").isValid());
    }
}

TEST(Comparison, InvalidComparisonAndLegacyRestoreDiscardProvenanceOnReusedInstance)
{
    ImageControlProcessor source;
    const auto preset = comparisonPreset(source, "Durable", -6.0F);
    ASSERT_TRUE(loadComparisonPreset(source, preset));
    const auto saved = comparisonState(source);
    for (const int corruption : {0, 1, 2, 3}) {
        const auto xml = juce::AudioProcessor::getXmlFromBinary(saved.getData(), static_cast<int>(saved.getSize()));
        auto* comparison = xml->getChildByName("ComparisonState");
        if (corruption == 0) {
            xml->removeChildElement(comparison, true);
        } else if (corruption == 1) {
            comparison->setAttribute("version", 99);
        } else if (corruption == 2) {
            xml->addChildElement(new juce::XmlElement(*comparison));
        } else {
            xml->removeChildElement(xml->getChildByName("PresetProvenanceState"), true);
        }
        juce::MemoryBlock state;
        juce::AudioProcessor::copyXmlToBinary(*xml, state);
        ImageControlProcessor reused;
        ASSERT_TRUE(loadComparisonPreset(reused, preset));
        ASSERT_TRUE(reused.selectComparisonSlot(1));
        ASSERT_TRUE(loadComparisonPreset(reused, preset));
        reused.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
        EXPECT_FALSE(reused.getPresetProvenance());
        EXPECT_FALSE(reused.getSelectedUserPreset());
        ASSERT_TRUE(reused.selectComparisonSlot(1));
        EXPECT_FALSE(reused.getPresetProvenance());
        EXPECT_FALSE(reused.getSelectedUserPreset());
        EXPECT_NEAR(comparisonGain(reused), corruption == 3 ? 0.0F : -6.0F, 0.001F);
    }
}
}  // namespace esgrove::image_control::test
