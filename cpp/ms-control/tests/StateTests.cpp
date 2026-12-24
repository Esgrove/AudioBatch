/// Tests MS Control's sound state through the shared state code with its own schema:
/// the sound snapshot contents, A/B comparisons, local undo, the user preset library and its folder,
/// host restore of both comparison slots with their preset provenance,
/// the preset menu of the shared toolbar, and RapidCheck round trips of the versioned codecs.

#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/state/PresetLibrary.h"
#include "plugin-shared/state/ProcessingState.h"
#include "plugin-shared/state/SoundSchema.h"
#include "plugin-shared/tests/PresetWorkflowTestSupport.h"
#include "plugin-shared/tests/SystemErrorTestSupport.h"
#include "plugin-shared/ui/ProcessingToolbar.h"
#include "plugin-shared/ui/ProcessingToolbarContent.h"
#include "tests/TestSignals.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_core/juce_core.h>

#include <algorithm>
#include <cstddef>
#include <memory>
#include <rapidcheck.h>

namespace esgrove::ms_control::test
{
namespace
{
/// Removes the switches absent from older sounds and returns their expected migrated values to neutral.
void removeRouting(juce::XmlElement& xml, plugin_shared::ProcessingSnapshot& expected)
{
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        for (const auto& parameterId :
             {swapParameterId(band), invertLeftParameterId(band), invertRightParameterId(band)})
        {
            xml.removeChildElement(xml.getChildByAttribute("id", parameterId), true);
            expected.at(parameterId) = 0.0F;
        }
    }
}

/// Number of evenly spaced values that a generated parameter value is drawn from.
constexpr int LEGAL_VALUE_STEPS {1000};

/// Sets a parameter to a real value, as a host or an editor would.
void setValue(MSControlProcessor& processor, const juce::String& parameterId, const float value)
{
    auto* parameter = processor.getParameters().getParameter(parameterId);
    parameter->setValueNotifyingHost(parameter->convertTo0to1(value));
}

/// Returns a parameter's real value.
float valueOf(MSControlProcessor& processor, const juce::String& parameterId)
{
    return processor.getParameters().getRawParameterValue(parameterId)->load();
}

/// Returns a unique scratch preset directory, never production storage.
juce::File scratchDirectory()
{
    return juce::File::getSpecialLocation(juce::File::tempDirectory)
        .getChildFile("MSControl-State-" + juce::Uuid().toString());
}

/// Draws a legal value of a parameter: either value of a toggle,
/// otherwise a point on a fine grid across the parameter's full range, snapped to its legal values.
/// Runs inside a RapidCheck property.
float generateLegalValue(const juce::RangedAudioParameter& parameter)
{
    if (parameter.isBoolean()) {
        return *rc::gen::element(0.0F, 1.0F);
    }
    const auto& range = parameter.getNormalisableRange();
    const auto step = static_cast<float>(*rc::gen::inRange(0, LEGAL_VALUE_STEPS + 1));
    const float value = range.start + (range.end - range.start) * (step / static_cast<float>(LEGAL_VALUE_STEPS));
    return range.snapToLegalValue(std::clamp(value, range.start, range.end));
}

/// Draws a complete legal sound snapshot covering every sound parameter.
/// Runs inside a RapidCheck property.
plugin_shared::ProcessingSnapshot generateLegalSnapshot(const juce::AudioProcessorValueTreeState& parameters)
{
    auto snapshot = plugin_shared::captureProcessingState(msControlSoundSchema(), parameters);
    for (auto& [parameterId, value] : snapshot) {
        value = generateLegalValue(*parameters.getParameter(parameterId));
    }
    return snapshot;
}
}  // namespace

/// A sound holds every parameter except the audition controls: Listen, Bypass, Delta, Mono, and the band solos.
/// A/B, presets, and undo snapshots recall the band count, the Pan law, and the utility toggles.
TEST(State, SoundHoldsEveryParameterExceptTheAuditionControls)
{
    MSControlProcessor processor;
    const auto sound = processor.getSoundSnapshot();
    const juce::StringArray audition {
        LISTEN_ID,
        BYPASS_ID,
        DELTA_ID,
        MONO_ID,
        bandSoloParameterId(0),
        bandSoloParameterId(1),
        bandSoloParameterId(2),
        bandSoloParameterId(3),
    };
    for (const auto* parameter : processor.getParameters().processor.getParameters()) {
        const auto parameterId = dynamic_cast<const juce::AudioProcessorParameterWithID*>(parameter)->paramID;
        SCOPED_TRACE(parameterId.toStdString());
        EXPECT_EQ(sound.contains(parameterId), !audition.contains(parameterId));
    }
    for (const auto* parameterId :
         {BAND_COUNT_ID, PAN_LAW_ID, SWAP_ID, INVERT_LEFT_ID, INVERT_RIGHT_ID, PHASE_ID, SLOPE_ID})
    {
        EXPECT_TRUE(sound.contains(parameterId)) << parameterId;
    }
}

/// Switching between A and B recalls each slot's sound, including the band count, the Pan law, Phase, and Slope,
/// keeps Listen and Bypass, and undo returns to the previous slot.
TEST(State, ComparisonSlotsRecallSoundsButNotAuditionControls)
{
    MSControlProcessor processor;
    setValue(processor, MID_ID, 3.0F);
    const float midA = valueOf(processor, MID_ID);
    ASSERT_TRUE(processor.selectComparisonSlot(1));
    setValue(processor, MID_ID, -2.0F);
    const float midB = valueOf(processor, MID_ID);
    setValue(processor, BAND_COUNT_ID, 2.0F);
    setValue(processor, PAN_LAW_ID, static_cast<float>(PanLaw::balance));
    setValue(processor, PHASE_ID, 0.0F);
    setValue(processor, SLOPE_ID, 1.0F);
    setValue(processor, LISTEN_ID, static_cast<float>(Listen::side));
    setValue(processor, BYPASS_ID, 1.0F);

    ASSERT_TRUE(processor.selectComparisonSlot(0));
    EXPECT_TRUE(juce::exactlyEqual(valueOf(processor, MID_ID), midA));
    EXPECT_FLOAT_EQ(valueOf(processor, BAND_COUNT_ID), 0.0F);
    EXPECT_FLOAT_EQ(valueOf(processor, PAN_LAW_ID), static_cast<float>(PanLaw::transfer));
    EXPECT_FLOAT_EQ(valueOf(processor, PHASE_ID), 1.0F);
    EXPECT_FLOAT_EQ(valueOf(processor, SLOPE_ID), 0.0F);
    EXPECT_FLOAT_EQ(valueOf(processor, LISTEN_ID), static_cast<float>(Listen::side));
    EXPECT_FLOAT_EQ(valueOf(processor, BYPASS_ID), 1.0F);

    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_EQ(processor.getActiveComparisonSlot(), 1);
    EXPECT_TRUE(juce::exactlyEqual(valueOf(processor, MID_ID), midB));
    EXPECT_FLOAT_EQ(valueOf(processor, BAND_COUNT_ID), 2.0F);
    EXPECT_FLOAT_EQ(valueOf(processor, PAN_LAW_ID), static_cast<float>(PanLaw::balance));
    EXPECT_FLOAT_EQ(valueOf(processor, PHASE_ID), 0.0F);
    EXPECT_FLOAT_EQ(valueOf(processor, SLOPE_ID), 1.0F);
}

/// Version-1 sounds, saved before Phase and Slope existed, load with Minimum phase and 24 dB/oct,
/// the processing they were made with. A version-2 sound must carry both, and a version-1 sound neither.
/// Neither holds the third crossover or the fourth band, which version 3 added.
TEST(State, VersionOneSoundsLoadWithMinimumPhaseAndTheGentlerSlope)
{
    MSControlProcessor processor;
    const auto& schema = msControlSoundSchema();
    const auto& parameters = processor.getParameters();
    auto sound = processor.getSoundSnapshot();
    sound.at(PHASE_ID) = 0.0F;
    sound.at(SLOPE_ID) = 1.0F;
    sound.at(SIDE_ID) = 3.0F;
    const auto xml = plugin_shared::processingStateToXml(schema, sound);
    ASSERT_NE(xml, nullptr);
    EXPECT_EQ(xml->getIntAttribute("version"), 4);
    removeRouting(*xml, sound);
    for (const auto* added : {"crossover3", "band4_mid", "band4_side", "band4_width"}) {
        xml->removeChildElement(xml->getChildByAttribute("id", added), true);
    }
    const auto versionTwo = std::make_unique<juce::XmlElement>(*xml);
    for (const auto* parameterId : {PHASE_ID, SLOPE_ID}) {
        xml->removeChildElement(xml->getChildByAttribute("id", parameterId), true);
    }
    xml->setAttribute("version", 1);
    const auto parsed = plugin_shared::processingStateFromXml(schema, *xml, parameters);
    if (!parsed.has_value()) {
        FAIL() << "A version-one sound state without the phase mode and slope must load";
    }
    EXPECT_TRUE(juce::exactlyEqual(parsed->at(PHASE_ID), 1.0F));
    EXPECT_TRUE(juce::exactlyEqual(parsed->at(SLOPE_ID), 0.0F));
    EXPECT_TRUE(juce::exactlyEqual(parsed->at(SIDE_ID), 3.0F));

    xml->setAttribute("version", 2);
    EXPECT_FALSE(plugin_shared::processingStateFromXml(schema, *xml, parameters).has_value());
    versionTwo->setAttribute("version", 1);
    EXPECT_FALSE(plugin_shared::processingStateFromXml(schema, *versionTwo, parameters).has_value());
    versionTwo->setAttribute("version", 2);
    EXPECT_TRUE(plugin_shared::processingStateFromXml(schema, *versionTwo, parameters).has_value());
    // A version-3 sound must carry the parameters version 3 added, and an older one none of them.
    versionTwo->setAttribute("version", 3);
    EXPECT_FALSE(plugin_shared::processingStateFromXml(schema, *versionTwo, parameters).has_value());
    const auto withFourthBand = plugin_shared::processingStateToXml(schema, sound);
    withFourthBand->setAttribute("version", 2);
    EXPECT_FALSE(plugin_shared::processingStateFromXml(schema, *withFourthBand, parameters).has_value());
}

/// Loading a sound records one undo step, which undo and redo apply as a whole.
/// Host parameters hold normalised values, so a loaded sound reads back as its deterministic recall.
TEST(State, LoadingASoundIsOneUndoStep)
{
    MSControlProcessor processor;
    const auto neutral = processor.getSoundSnapshot();
    auto edited = neutral;
    edited.at(SIDE_ID) = 4.5F;
    edited.at(bandWidthParameterId(1)) = 1.5F;
    edited.at(SWAP_ID) = 1.0F;
    const auto& parameters = processor.getParameters();
    ASSERT_TRUE(processor.loadSoundSnapshot(edited, "Edited"));
    EXPECT_TRUE(plugin_shared::matchesRecalledProcessingState(processor.getSoundSnapshot(), edited, parameters));
    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_TRUE(plugin_shared::sameProcessingState(processor.getSoundSnapshot(), neutral));
    ASSERT_TRUE(processor.getHistory().redo());
    EXPECT_TRUE(plugin_shared::matchesRecalledProcessingState(processor.getSoundSnapshot(), edited, parameters));
}

/// A neutral sound recalled through A/B and undo passes the input through bit for bit.
/// Its gains can land on the parameter grid a hair off 0 dB, depending on the compiler's floating-point evaluation,
/// and gains within half a step of 0 dB are exact unity.
TEST(State, RecalledNeutralSoundStaysBitExact)
{
    constexpr int blockSize {512};
    MSControlProcessor processor;
    processor.prepareToPlay(TEST_SAMPLE_RATE, blockSize);
    setValue(processor, MID_ID, 6.0F);
    ASSERT_TRUE(processor.selectComparisonSlot(1));
    ASSERT_TRUE(processor.selectComparisonSlot(0));
    ASSERT_TRUE(processor.getHistory().undo());
    ASSERT_EQ(processor.getActiveComparisonSlot(), 1);
    juce::MidiBuffer midi;
    // The first blocks let the glides from the 6 dB Mid settle at their neutral targets.
    for (int block = 0; block < 4; ++block) {
        auto settle = analyticalBuffer(2, blockSize, block * blockSize);
        processor.processBlock(settle, midi);
    }
    auto buffer = analyticalBuffer(2, blockSize, 4 * blockSize);
    const auto expected = analyticalBuffer(2, blockSize, 4 * blockSize);
    processor.processBlock(buffer, midi);
    EXPECT_TRUE(bitIdentical(buffer, expected));
    processor.releaseResources();
}

/// The preset library lives in MS Control's own folder,
/// and its files carry MS Control's tag and identity, so ImageControl presets never list there.
TEST(State, PresetLibraryUsesItsOwnFolderAndIdentity)
{
    const auto& schema = msControlSoundSchema();
    const auto directory = plugin_shared::PresetLibrary::defaultDirectory(schema);
    EXPECT_TRUE(directory.getFullPathName().replaceCharacter('\\', '/').endsWith("esgrove/MSControl/Presets"));

    MSControlProcessor processor;
    const auto scratch = scratchDirectory();
    {
        const plugin_shared::PresetLibrary library(schema, processor.getParameters(), scratch);
        auto sound = processor.getSoundSnapshot();
        sound.at(MID_ID) = 2.0F;
        const auto preset = library.saveAs("Vocal lift", sound);
        ASSERT_TRUE(preset.has_value());
        const auto xml = juce::parseXML(preset->file);
        ASSERT_NE(xml, nullptr);
        EXPECT_TRUE(xml->hasTagName("MSControlPreset"));
        EXPECT_NE(xml->toString().indexOf("com.esgrove.mscontrol"), -1);

        const auto listing = library.list();
        ASSERT_TRUE(listing.has_value());
        ASSERT_EQ(listing->presets.size(), 1U);
        EXPECT_EQ(listing->presets.front().name, "Vocal lift");
        EXPECT_TRUE(plugin_shared::sameProcessingState(listing->presets.front().snapshot, sound));
    }
    EXPECT_TRUE(scratch.deleteRecursively());
}

/// A save writes its temporary file under a name that carries no plugin's identity,
/// so MS Control's folder never holds an ImageControl-named file,
/// and leftover temporary files of either naming never list or reject.
TEST(State, LeftoverTemporaryFilesAreIgnored)
{
    MSControlProcessor processor;
    const auto scratch = scratchDirectory();
    {
        const auto temporary = plugin_shared::presetTemporaryFile(scratch.getChildFile("preset.xml"));
        EXPECT_EQ(temporary.getParentDirectory(), scratch);
        EXPECT_TRUE(temporary.getFileName().startsWith(".preset-"));
        EXPECT_FALSE(temporary.getFileName().containsIgnoreCase("imagecontrol"));
        EXPECT_TRUE(temporary.hasFileExtension(".tmp"));

        const plugin_shared::PresetLibrary library(msControlSoundSchema(), processor.getParameters(), scratch);
        ASSERT_TRUE(library.saveAs("Kept", processor.getSoundSnapshot()).has_value());
        for (const auto* leftover : {".imagecontrol-0123.tmp", ".preset-0123.tmp"}) {
            ASSERT_TRUE(scratch.getChildFile(leftover).replaceWithText("<partial"));
        }
        const auto listing = library.list();
        ASSERT_TRUE(listing.has_value());
        ASSERT_EQ(listing->presets.size(), 1U);
        EXPECT_EQ(listing->presets.front().name, "Kept");
        EXPECT_TRUE(listing->rejectedFiles.empty());
    }
    EXPECT_TRUE(scratch.deleteRecursively());
}

/// System error text that is not valid UTF-8, such as a localized Windows message in the ANSI code page,
/// reaches the user as the error number instead of garbled characters, and valid text is kept as it is.
TEST(State, SystemErrorTextIsNeverGarbled)
{
    const auto& category = plugin_shared::test::legacyCodePageCategory();
    EXPECT_EQ(plugin_shared::systemErrorText(std::error_code(5, category)), "system error 5");
    EXPECT_EQ(plugin_shared::systemErrorText(std::error_code(2, category)), "File not found.");
}

/// Host state restores both comparison slots, the active slot, and the preset provenance of each slot,
/// while Listen and Bypass restore as plain host parameters.
TEST(State, HostRestoreKeepsBothSlotsAndTheirProvenance)
{
    const auto scratch = scratchDirectory();
    juce::MemoryBlock saved;
    plugin_shared::ProcessingSnapshot soundA;
    plugin_shared::ProcessingSnapshot soundB;
    juce::String presetId;
    {
        MSControlProcessor source;
        const plugin_shared::PresetLibrary library(msControlSoundSchema(), source.getParameters(), scratch);
        auto presetSound = source.getSoundSnapshot();
        presetSound.at(MID_ID) = 2.0F;
        presetSound.at(BAND_COUNT_ID) = 1.0F;
        const auto preset = library.saveAs("Three bands", presetSound);
        ASSERT_TRUE(preset.has_value());
        presetId = preset->id;
        ASSERT_TRUE(source.loadUserPreset(*preset, source.getHistory().generation(), 0));
        soundA = source.getSoundSnapshot();
        ASSERT_TRUE(source.selectComparisonSlot(1));
        setValue(source, WIDTH_ID, 1.75F);
        setValue(source, PAN_LAW_ID, static_cast<float>(PanLaw::balance));
        setValue(source, LISTEN_ID, static_cast<float>(Listen::mid));
        soundB = source.getSoundSnapshot();
        source.getStateInformation(saved);
    }
    EXPECT_TRUE(scratch.deleteRecursively());

    MSControlProcessor restored;
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_EQ(restored.getActiveComparisonSlot(), 1);
    EXPECT_TRUE(plugin_shared::sameProcessingState(restored.getSoundSnapshot(), soundB));
    EXPECT_FLOAT_EQ(valueOf(restored, LISTEN_ID), static_cast<float>(Listen::mid));
    EXPECT_FALSE(restored.getPresetProvenance().has_value());
    EXPECT_FALSE(restored.getHistory().canUndo());

    ASSERT_TRUE(restored.selectComparisonSlot(0));
    EXPECT_TRUE(plugin_shared::sameProcessingState(restored.getSoundSnapshot(), soundA));
    const auto provenance = restored.getPresetProvenance();
    ASSERT_TRUE(provenance.has_value());
    EXPECT_EQ(provenance.value_or(plugin_shared::PresetProvenance {}).id, presetId);
    EXPECT_EQ(provenance.value_or(plugin_shared::PresetProvenance {}).name, "Three bands");
    EXPECT_FLOAT_EQ(valueOf(restored, LISTEN_ID), static_cast<float>(Listen::mid));
}

/// The shared toolbar's preset menu works with MS Control's schema:
/// Save As and Import are always available, and the commands on a selected preset follow its selection.
TEST(State, ToolbarPresetMenuFollowsTheSelection)
{
    const auto scratch = scratchDirectory();
    {
        MSControlProcessor processor;
        plugin_shared::ProcessingToolbar toolbar(
            processor, scratch, plugin_shared::PresetDialogPresentation::nonRendering
        );
        toolbar.setSize(744, plugin_shared::PROCESSING_TOOLBAR_HEIGHT);
        plugin_shared::test::waitForPreset(toolbar, [&] {
            return !plugin_shared::test::PresetWorkflowTestAccess(toolbar).busy();
        });
        plugin_shared::test::expectPresetMenuEnabled(toolbar, plugin_shared::PresetMenuAction::saveAs, true);
        plugin_shared::test::expectPresetMenuEnabled(toolbar, plugin_shared::PresetMenuAction::importPreset, true);
        plugin_shared::test::expectPresetMenuEnabled(toolbar, plugin_shared::PresetMenuAction::rename, false);

        const plugin_shared::PresetLibrary library(msControlSoundSchema(), processor.getParameters(), scratch);
        const auto preset = library.saveAs("Wide", processor.getSoundSnapshot());
        ASSERT_TRUE(preset.has_value());
        ASSERT_TRUE(processor.loadUserPreset(*preset, processor.getHistory().generation(), 0));
        toolbar.refresh();
        plugin_shared::test::expectPresetMenuEnabled(toolbar, plugin_shared::PresetMenuAction::rename, true);
        plugin_shared::test::expectPresetMenuEnabled(toolbar, plugin_shared::PresetMenuAction::update, false);
        setValue(processor, WIDTH_ID, 1.5F);
        toolbar.refresh();
        plugin_shared::test::expectPresetMenuEnabled(toolbar, plugin_shared::PresetMenuAction::update, true);
    }
    EXPECT_TRUE(scratch.deleteRecursively());
}

/// Host automation while a preset is being read keeps the load, which then recalls the preset,
/// while a local edit in the same interval makes the load stale and keeps the edited sound.
TEST(State, HostAutomationDuringALoadKeepsItWhileALocalEditRejectsIt)
{
    const auto scratch = scratchDirectory();
    {
        MSControlProcessor processor;
        const plugin_shared::PresetLibrary library(msControlSoundSchema(), processor.getParameters(), scratch);
        auto stored = processor.getSoundSnapshot();
        stored.at(WIDTH_ID) = 1.5F;
        const auto preset = library.saveAs("Automated", stored);
        ASSERT_TRUE(preset.has_value());
        plugin_shared::ProcessingToolbar toolbar(
            processor, scratch, plugin_shared::PresetDialogPresentation::nonRendering
        );
        toolbar.setSize(744, plugin_shared::PROCESSING_TOOLBAR_HEIGHT);
        const auto idle = [&] { return !plugin_shared::test::PresetWorkflowTestAccess(toolbar).busy(); };
        plugin_shared::test::waitForPreset(toolbar, idle);

        plugin_shared::test::PresetWorkflowTestAccess(toolbar).load(0);
        setValue(processor, WIDTH_ID, 0.5F);
        toolbar.refresh();
        plugin_shared::test::waitForPreset(toolbar, idle);
        EXPECT_EQ(processor.getPresetProvenance().value_or(plugin_shared::PresetProvenance {}).id, preset->id);
        EXPECT_FLOAT_EQ(valueOf(processor, WIDTH_ID), 1.5F);

        auto edited = processor.getSoundSnapshot();
        edited.at(WIDTH_ID) = 1.8F;
        plugin_shared::test::PresetWorkflowTestAccess(toolbar).load(0);
        ASSERT_TRUE(processor.loadSoundSnapshot(edited, "Local edit"));
        plugin_shared::test::waitForPreset(toolbar, idle);
        EXPECT_FLOAT_EQ(valueOf(processor, WIDTH_ID), 1.8F);
    }
    EXPECT_TRUE(scratch.deleteRecursively());
}

/// Choosing the preset the selector already shows reloads it,
/// so a revision saved by another instance replaces the sound, even though the selection does not change.
TEST(State, ReselectingTheShownPresetReloadsIt)
{
    const auto scratch = scratchDirectory();
    {
        MSControlProcessor processor;
        const plugin_shared::PresetLibrary library(msControlSoundSchema(), processor.getParameters(), scratch);
        auto stored = processor.getSoundSnapshot();
        stored.at(WIDTH_ID) = 1.5F;
        const auto preset = library.saveAs("Reloaded", stored);
        ASSERT_TRUE(preset.has_value());
        plugin_shared::ProcessingToolbar toolbar(
            processor, scratch, plugin_shared::PresetDialogPresentation::nonRendering
        );
        toolbar.setSize(744, plugin_shared::PROCESSING_TOOLBAR_HEIGHT);
        const plugin_shared::test::PresetWorkflowTestAccess access(toolbar);
        const auto widthIs = [&](const float value) {
            return juce::exactlyEqual(valueOf(processor, WIDTH_ID), value) && !access.busy();
        };
        plugin_shared::test::waitForPreset(toolbar, [&] { return !access.busy(); });
        access.choose(0);
        plugin_shared::test::waitForPreset(toolbar, [&] { return widthIs(1.5F); });

        auto revised = stored;
        revised.at(WIDTH_ID) = 1.8F;
        const auto selection = processor.getSelectedUserPreset().value_or(plugin_shared::UserPreset {});
        ASSERT_TRUE(library.update(selection, revised).has_value());
        access.action(plugin_shared::PresetMenuAction::refresh);
        plugin_shared::test::waitForPreset(toolbar, [&] { return !access.busy(); });
        ASSERT_EQ(access.selector().getSelectedId(), 1);
        access.choose(0);
        plugin_shared::test::waitForPreset(toolbar, [&] { return widthIs(1.8F); });
    }
    EXPECT_TRUE(scratch.deleteRecursively());
}

/// The export dialog starts outside the preset library, which refuses exports into its own folder,
/// and proposes the preset's file name.
TEST(State, ExportDialogStartsOutsideTheLibrary)
{
    const auto scratch = scratchDirectory();
    {
        MSControlProcessor processor;
        const plugin_shared::PresetLibrary library(msControlSoundSchema(), processor.getParameters(), scratch);
        const auto preset = library.saveAs("Exported", processor.getSoundSnapshot());
        ASSERT_TRUE(preset.has_value());
        const auto start = plugin_shared::presetExportStartFile(*preset);
        EXPECT_NE(start.getParentDirectory(), scratch);
        EXPECT_EQ(start.getFileName(), preset->file.getFileName());
    }
    EXPECT_TRUE(scratch.deleteRecursively());
}

/// A save that fails after the active comparison slot changed still reports its error,
/// as a warning, because the stale request no longer owns an inline name edit.
TEST(State, FailedSaveAfterASlotChangeIsReported)
{
    const auto scratch = scratchDirectory();
    {
        MSControlProcessor processor;
        plugin_shared::ProcessingToolbar toolbar(
            processor, scratch, plugin_shared::PresetDialogPresentation::nonRendering
        );
        toolbar.setSize(744, plugin_shared::PROCESSING_TOOLBAR_HEIGHT);
        const plugin_shared::test::PresetWorkflowTestAccess access(toolbar);
        plugin_shared::test::waitForPreset(toolbar, [&] { return !access.busy(); });
        const auto message = juce::String("The preset library is busy or its lock is unavailable.");
        const auto request = access.request(plugin_shared::PresetOperation::saveAs);
        ASSERT_TRUE(processor.selectComparisonSlot(1));
        access.fail(request, message);
        const auto* warning = access.dialog();
        ASSERT_NE(warning, nullptr);
        EXPECT_TRUE(warning->getDescription().contains(message));
        EXPECT_FALSE(access.hasDraft());
    }
    EXPECT_TRUE(scratch.deleteRecursively());
}

/// Random complete legal sounds survive the sound state codec bit for bit.
TEST(StateProperties, LegalSoundsRoundTripBitForBit)
{
    MSControlProcessor processor;
    const auto& parameters = processor.getParameters();
    const auto& schema = msControlSoundSchema();
    EXPECT_TRUE(rc::check([&parameters, &schema] {
        const auto snapshot = generateLegalSnapshot(parameters);
        const auto xml = plugin_shared::processingStateToXml(schema, snapshot);
        RC_ASSERT(xml != nullptr);
        const auto parsed = plugin_shared::processingStateFromXml(schema, *xml, parameters);
        RC_ASSERT(parsed.has_value());
        RC_ASSERT(parsed->size() == snapshot.size());
        for (const auto& [parameterId, value] : snapshot) {
            RC_ASSERT(parsed->contains(parameterId));
            RC_ASSERT(juce::exactlyEqual(parsed->at(parameterId), value));
        }
    }));
}

/// Random legal comparisons survive the comparison codec with their sounds and selection.
TEST(StateProperties, LegalComparisonsRoundTrip)
{
    MSControlProcessor processor;
    const auto& parameters = processor.getParameters();
    const auto& schema = msControlSoundSchema();
    EXPECT_TRUE(rc::check([&parameters, &schema] {
        plugin_shared::ComparisonState comparison;
        comparison.slots = {generateLegalSnapshot(parameters), generateLegalSnapshot(parameters)};
        comparison.active = *rc::gen::inRange(0, 2);
        juce::XmlElement root("MSControl");
        root.addChildElement(plugin_shared::comparisonStateToXml(schema, comparison).release());
        const auto parsed = plugin_shared::comparisonStateFromXml(schema, root, parameters);
        RC_ASSERT(parsed.has_value());
        RC_ASSERT(parsed->active == comparison.active);
        RC_ASSERT(plugin_shared::sameProcessingState(parsed->slots[0], comparison.slots[0]));
        RC_ASSERT(plugin_shared::sameProcessingState(parsed->slots[1], comparison.slots[1]));
    }));
}

/// A sound state of another plugin is rejected as a whole.
TEST(StateProperties, OtherPluginSoundsAreRejected)
{
    MSControlProcessor processor;
    const auto& schema = msControlSoundSchema();
    const auto xml = plugin_shared::processingStateToXml(schema, processor.getSoundSnapshot());
    ASSERT_NE(xml, nullptr);
    xml->setAttribute("plugin", "com.esgrove.imagecontrol");
    EXPECT_FALSE(plugin_shared::processingStateFromXml(schema, *xml, processor.getParameters()).has_value());
}
}  // namespace esgrove::ms_control::test
