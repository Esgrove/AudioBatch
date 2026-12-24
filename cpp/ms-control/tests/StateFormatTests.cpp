/// Pins MS Control's saved formats against committed literal documents:
/// the version-three sound state and the version-one and version-two sound states it migrates,
/// the version-one comparison state of the host state, a version-one preset file, and the host state layout.
/// The documents are written out here rather than built with the current encoder,
/// so a change to the shared state code that breaks a committed format fails these tests.

#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/state/PresetLibrary.h"
#include "plugin-shared/state/ProcessingState.h"
#include "plugin-shared/state/SoundSchema.h"
#include "plugin-shared/tests/BandRoutingTestSupport.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_core/juce_core.h>

#include <memory>
#include <optional>

namespace esgrove::ms_control::test
{
namespace
{
/// A version-one sound with Width 150 percent, saved before Phase and Slope existed,
/// as the committed fuzzer seed sound-state holds it.
constexpr auto WIDE_SOUND_VERSION_ONE {
    R"(<SoundState version="1" plugin="com.esgrove.mscontrol"><Param id="band1_mid" value="-1.341104507446289e-6"/>)"
    R"(<Param id="band1_side" value="-1.341104507446289e-6"/><Param id="band1_width" value="1.0"/>)"
    R"(<Param id="band2_mid" value="-1.341104507446289e-6"/><Param id="band2_side" value="-1.341104507446289e-6"/>)"
    R"(<Param id="band2_width" value="1.0"/><Param id="band3_mid" value="-1.341104507446289e-6"/>)"
    R"(<Param id="band3_side" value="-1.341104507446289e-6"/><Param id="band3_width" value="1.0"/>)"
    R"(<Param id="band_count" value="0.0"/><Param id="crossover1" value="200.0000610351562"/>)"
    R"(<Param id="crossover2" value="3000.0"/><Param id="invert_left" value="0.0"/><Param id="invert_right" value="0.0"/>)"
    R"(<Param id="mid" value="-1.341104507446289e-6"/><Param id="output_gain" value="-5.364418029785156e-7"/>)"
    R"(<Param id="pan" value="0.0"/><Param id="pan_law" value="1.0"/><Param id="recover" value="0.0"/>)"
    R"(<Param id="side" value="-1.341104507446289e-6"/><Param id="swap" value="0.0"/><Param id="width" value="1.5"/>)"
    R"(</SoundState>)",
};

/// The same sound in the version-two format in linear-phase mode at 48 dB per octave,
/// as the committed fuzzer seed sound-v2-linear-phase holds it.
constexpr auto WIDE_SOUND_VERSION_TWO_LINEAR {
    R"(<SoundState version="2" plugin="com.esgrove.mscontrol"><Param id="band1_mid" value="-1.341104507446289e-6"/>)"
    R"(<Param id="band1_side" value="-1.341104507446289e-6"/><Param id="band1_width" value="1.0"/>)"
    R"(<Param id="band2_mid" value="-1.341104507446289e-6"/><Param id="band2_side" value="-1.341104507446289e-6"/>)"
    R"(<Param id="band2_width" value="1.0"/><Param id="band3_mid" value="-1.341104507446289e-6"/>)"
    R"(<Param id="band3_side" value="-1.341104507446289e-6"/><Param id="band3_width" value="1.0"/>)"
    R"(<Param id="band_count" value="0.0"/><Param id="crossover1" value="200.0000610351562"/>)"
    R"(<Param id="crossover2" value="3000.0"/><Param id="invert_left" value="0.0"/><Param id="invert_right" value="0.0"/>)"
    R"(<Param id="mid" value="-1.341104507446289e-6"/><Param id="output_gain" value="-5.364418029785156e-7"/>)"
    R"(<Param id="pan" value="0.0"/><Param id="pan_law" value="1.0"/><Param id="phase" value="0.0"/>)"
    R"(<Param id="recover" value="0.0"/><Param id="side" value="-1.341104507446289e-6"/><Param id="slope" value="1.0"/>)"
    R"(<Param id="swap" value="0.0"/><Param id="width" value="1.5"/></SoundState>)",
};

/// The version-one sound migrated to the version-three format:
/// minimum-phase mode at 24 dB per octave, the processing it was made with,
/// and its single band as two bands with neutral trims, beside the neutral fourth band and third crossover.
constexpr auto WIDE_SOUND_FROM_VERSION_ONE {
    R"(<SoundState version="3" plugin="com.esgrove.mscontrol"><Param id="band1_mid" value="0.0"/>)"
    R"(<Param id="band1_side" value="0.0"/><Param id="band1_width" value="1.0"/><Param id="band2_mid" value="0.0"/>)"
    R"(<Param id="band2_side" value="0.0"/><Param id="band2_width" value="1.0"/><Param id="band3_mid" value="0.0"/>)"
    R"(<Param id="band3_side" value="0.0"/><Param id="band3_width" value="1.0"/><Param id="band4_mid" value="0.0"/>)"
    R"(<Param id="band4_side" value="0.0"/><Param id="band4_width" value="1.0"/>)"
    R"(<Param id="band_count" value="0.0"/><Param id="crossover1" value="200.0000610351562"/>)"
    R"(<Param id="crossover2" value="3000.0"/><Param id="crossover3" value="5000.0"/>)"
    R"(<Param id="invert_left" value="0.0"/><Param id="invert_right" value="0.0"/>)"
    R"(<Param id="mid" value="-1.341104507446289e-6"/><Param id="output_gain" value="-5.364418029785156e-7"/>)"
    R"(<Param id="pan" value="0.0"/><Param id="pan_law" value="1.0"/><Param id="phase" value="1.0"/>)"
    R"(<Param id="recover" value="0.0"/><Param id="side" value="-1.341104507446289e-6"/>)"
    R"(<Param id="slope" value="0.0"/><Param id="swap" value="0.0"/><Param id="width" value="1.5"/></SoundState>)",
};

/// The version-two sound migrated to the version-three format, which keeps its phase mode and slope.
constexpr auto WIDE_SOUND_FROM_VERSION_TWO {
    R"(<SoundState version="3" plugin="com.esgrove.mscontrol"><Param id="band1_mid" value="0.0"/>)"
    R"(<Param id="band1_side" value="0.0"/><Param id="band1_width" value="1.0"/><Param id="band2_mid" value="0.0"/>)"
    R"(<Param id="band2_side" value="0.0"/><Param id="band2_width" value="1.0"/><Param id="band3_mid" value="0.0"/>)"
    R"(<Param id="band3_side" value="0.0"/><Param id="band3_width" value="1.0"/><Param id="band4_mid" value="0.0"/>)"
    R"(<Param id="band4_side" value="0.0"/><Param id="band4_width" value="1.0"/>)"
    R"(<Param id="band_count" value="0.0"/><Param id="crossover1" value="200.0000610351562"/>)"
    R"(<Param id="crossover2" value="3000.0"/><Param id="crossover3" value="5000.0"/>)"
    R"(<Param id="invert_left" value="0.0"/><Param id="invert_right" value="0.0"/>)"
    R"(<Param id="mid" value="-1.341104507446289e-6"/><Param id="output_gain" value="-5.364418029785156e-7"/>)"
    R"(<Param id="pan" value="0.0"/><Param id="pan_law" value="1.0"/><Param id="phase" value="0.0"/>)"
    R"(<Param id="recover" value="0.0"/><Param id="side" value="-1.341104507446289e-6"/>)"
    R"(<Param id="slope" value="1.0"/><Param id="swap" value="0.0"/><Param id="width" value="1.5"/></SoundState>)",
};

/// A version-three sound with four trimmed bands, as the committed fuzzer seed sound-v3-four-bands holds it.
constexpr auto FOUR_BAND_SOUND_VERSION_THREE {
    R"(<SoundState version="3" plugin="com.esgrove.mscontrol"><Param id="band1_mid" value="-3.0"/>)"
    R"(<Param id="band1_side" value="1.5"/><Param id="band1_width" value="1.0"/><Param id="band2_mid" value="2.0"/>)"
    R"(<Param id="band2_side" value="-6.0"/><Param id="band2_width" value="0.5"/>)"
    R"(<Param id="band3_mid" value="0.0"/><Param id="band3_side" value="3.0"/><Param id="band3_width" value="1.5"/>)"
    R"(<Param id="band4_mid" value="-1.5"/><Param id="band4_side" value="0.0"/>)"
    R"(<Param id="band4_width" value="2.0"/><Param id="band_count" value="2.0"/>)"
    R"(<Param id="crossover1" value="150.0"/><Param id="crossover2" value="1000.0"/>)"
    R"(<Param id="crossover3" value="6000.0"/><Param id="invert_left" value="0.0"/>)"
    R"(<Param id="invert_right" value="1.0"/><Param id="mid" value="0.0"/><Param id="output_gain" value="-2.0"/>)"
    R"(<Param id="pan" value="25.0"/><Param id="pan_law" value="0.0"/><Param id="phase" value="1.0"/>)"
    R"(<Param id="recover" value="50.0"/><Param id="side" value="1.0"/><Param id="slope" value="1.0"/>)"
    R"(<Param id="swap" value="0.0"/><Param id="width" value="1.25"/></SoundState>)",
};

/// Identity of the committed preset, a UUID as 32 lowercase hexadecimal digits.
constexpr auto PRESET_ID {"3eec0686f0dd444caec295092fad9fdd"};

/// Writes an element the way the committed documents are stored, on one line without an XML declaration.
juce::String singleLine(const juce::XmlElement& xml)
{
    return xml.toString(juce::XmlElement::TextFormat().singleLine().withoutHeader());
}

/// Reads a committed sound with a fresh processor's parameters and writes it back, or returns an empty string.
juce::String rewrittenSound(const char* document)
{
    const MSControlProcessor processor;
    const auto source = juce::parseXML(document);
    if (source == nullptr) {
        return {};
    }
    const auto snapshot
        = plugin_shared::processingStateFromXml(msControlSoundSchema(), *source, processor.getParameters());
    if (!snapshot) {
        return {};
    }
    const auto xml = plugin_shared::processingStateToXml(msControlSoundSchema(), *snapshot);
    return xml == nullptr ? juce::String {} : singleLine(*xml);
}

/// Returns a unique scratch preset directory, never production storage.
juce::File scratchDirectory()
{
    return juce::File::getSpecialLocation(juce::File::tempDirectory)
        .getChildFile("MSControl-StateFormat-" + juce::Uuid().toString());
}
}  // namespace

/// A committed version-three sound gains only the neutral routing switches.
TEST(StateFormat, VersionThreeSoundGainsNeutralRouting)
{
    EXPECT_EQ(
        rewrittenSound(FOUR_BAND_SOUND_VERSION_THREE),
        plugin_shared::test::withNeutralRouting(FOUR_BAND_SOUND_VERSION_THREE)
    );
}

/// A committed version-one sound loads in minimum-phase mode at 24 dB per octave,
/// a committed version-two sound keeps its phase mode and slope,
/// and both write back as version four with their single band as two neutral bands.
TEST(StateFormat, OlderSoundsMigrateToVersionFour)
{
    EXPECT_EQ(
        rewrittenSound(WIDE_SOUND_VERSION_ONE), plugin_shared::test::withNeutralRouting(WIDE_SOUND_FROM_VERSION_ONE)
    );
    EXPECT_EQ(
        rewrittenSound(WIDE_SOUND_VERSION_TWO_LINEAR),
        plugin_shared::test::withNeutralRouting(WIDE_SOUND_FROM_VERSION_TWO)
    );
}

/// Sounds before version three count their bands from one.
/// Two and three bands keep their count and trims on the choice one lower,
/// and a single band, which ignored its band trims, becomes two bands with every trim neutral.
TEST(StateFormat, OlderBandCountsKeepTheirBands)
{
    const MSControlProcessor processor;
    const auto load = [&processor](const char* savedBandCount) {
        const auto document
            = juce::String(WIDE_SOUND_VERSION_TWO_LINEAR)
                  .replace(R"(id="band_count" value="0.0")", savedBandCount)
                  .replace(R"(id="band2_mid" value="-1.341104507446289e-6")", R"(id="band2_mid" value="-3.0")")
                  .replace(R"(id="band3_width" value="1.0")", R"(id="band3_width" value="0.5")");
        const auto xml = juce::parseXML(document);
        return xml == nullptr
            ? std::optional<plugin_shared::ProcessingSnapshot> {}
            : plugin_shared::processingStateFromXml(msControlSoundSchema(), *xml, processor.getParameters());
    };
    const auto single = load(R"(id="band_count" value="0.0")").value_or(plugin_shared::ProcessingSnapshot {});
    ASSERT_FALSE(single.empty());
    EXPECT_FLOAT_EQ(single.at(BAND_COUNT_ID), 0.0F);
    EXPECT_TRUE(juce::exactlyEqual(single.at(bandMidParameterId(1)), 0.0F));
    EXPECT_TRUE(juce::exactlyEqual(single.at(bandWidthParameterId(2)), 1.0F));

    const auto two = load(R"(id="band_count" value="1.0")").value_or(plugin_shared::ProcessingSnapshot {});
    ASSERT_FALSE(two.empty());
    EXPECT_FLOAT_EQ(two.at(BAND_COUNT_ID), 0.0F);
    EXPECT_FLOAT_EQ(two.at(bandMidParameterId(1)), -3.0F);
    EXPECT_FLOAT_EQ(two.at(bandWidthParameterId(2)), 0.5F);

    const auto three = load(R"(id="band_count" value="2.0")").value_or(plugin_shared::ProcessingSnapshot {});
    ASSERT_FALSE(three.empty());
    EXPECT_FLOAT_EQ(three.at(BAND_COUNT_ID), 1.0F);
    EXPECT_FLOAT_EQ(three.at(bandMidParameterId(1)), -3.0F);
    EXPECT_FLOAT_EQ(three.at(bandWidthParameterId(2)), 0.5F);
    EXPECT_FLOAT_EQ(three.at(crossoverParameterId(2)), DEFAULT_CROSSOVERS[2]);
    EXPECT_FLOAT_EQ(three.at(bandMidParameterId(3)), 0.0F);
}

/// A host state saved before version three has no parameters of the fourth band and counts its bands from one.
/// It restores with the same bands as a preset of its age: three bands stay three with their trims,
/// and a single band becomes two neutral bands.
TEST(StateFormat, OlderHostStateKeepsItsBands)
{
    const auto olderState = [](const float savedBandCount) {
        MSControlProcessor source;
        juce::MemoryBlock saved;
        source.getStateInformation(saved);
        const auto xml = juce::AudioProcessor::getXmlFromBinary(saved.getData(), static_cast<int>(saved.getSize()));
        // Older states hold only the parameters of their version, and their comparison slots are optional.
        for (const auto* added : {"crossover3", "band4_mid", "band4_side", "band4_width", "band4_solo"}) {
            xml->removeChildElement(xml->getChildByAttribute("id", added), true);
        }
        xml->removeChildElement(xml->getChildByName("ComparisonState"), true);
        xml->getChildByAttribute("id", BAND_COUNT_ID)->setAttribute("value", static_cast<double>(savedBandCount));
        xml->getChildByAttribute("id", "band2_mid")->setAttribute("value", -3.0);
        juce::MemoryBlock older;
        juce::AudioProcessor::copyXmlToBinary(*xml, older);
        return older;
    };
    const auto restoredValue = [](const juce::MemoryBlock& state, const juce::String& parameterId) {
        MSControlProcessor processor;
        processor.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
        return processor.getParameters().getRawParameterValue(parameterId)->load();
    };
    // A restored gain lands on the parameter grid, a rounding step off its saved value.
    constexpr float gridTolerance {1.0e-4F};
    const auto three = olderState(2.0F);
    EXPECT_FLOAT_EQ(restoredValue(three, BAND_COUNT_ID), 1.0F);
    EXPECT_NEAR(restoredValue(three, "band2_mid"), -3.0F, gridTolerance);
    const auto two = olderState(1.0F);
    EXPECT_FLOAT_EQ(restoredValue(two, BAND_COUNT_ID), 0.0F);
    EXPECT_NEAR(restoredValue(two, "band2_mid"), -3.0F, gridTolerance);
    const auto single = olderState(0.0F);
    EXPECT_FLOAT_EQ(restoredValue(single, BAND_COUNT_ID), 0.0F);
    EXPECT_NEAR(restoredValue(single, "band2_mid"), 0.0F, gridTolerance);

    // A state of the current version keeps its choice, which counts from two bands.
    MSControlProcessor current;
    auto* bandCount = current.getParameters().getParameter(BAND_COUNT_ID);
    bandCount->setValueNotifyingHost(bandCount->convertTo0to1(2.0F));
    juce::MemoryBlock saved;
    current.getStateInformation(saved);
    EXPECT_FLOAT_EQ(restoredValue(saved, BAND_COUNT_ID), 2.0F);
}

/// A committed version-one comparison state with a version-one and a version-two slot keeps its selection,
/// migrates both slots, and writes back in the committed comparison layout.
TEST(StateFormat, VersionOneComparisonKeepsItsCommittedLayout)
{
    const MSControlProcessor processor;
    const auto document = juce::String(R"(<MSControl><ComparisonState version="1" active="1"><Slot id="0">)")
        + WIDE_SOUND_VERSION_ONE + R"(</Slot><Slot id="1">)" + WIDE_SOUND_VERSION_TWO_LINEAR
        + "</Slot></ComparisonState></MSControl>";
    const auto root = juce::parseXML(document);
    ASSERT_NE(root, nullptr);
    const auto comparison
        = plugin_shared::comparisonStateFromXml(msControlSoundSchema(), *root, processor.getParameters());
    ASSERT_TRUE(comparison.has_value());
    EXPECT_EQ(comparison.value_or(plugin_shared::ComparisonState {}).active, 1);
    const auto xml = plugin_shared::comparisonStateToXml(
        msControlSoundSchema(), comparison.value_or(plugin_shared::ComparisonState {})
    );
    ASSERT_NE(xml, nullptr);
    const auto expected = juce::String(R"(<ComparisonState version="1" active="1"><Slot id="0">)")
        + plugin_shared::test::withNeutralRouting(WIDE_SOUND_FROM_VERSION_ONE) + R"(</Slot><Slot id="1">)"
        + plugin_shared::test::withNeutralRouting(WIDE_SOUND_FROM_VERSION_TWO) + "</Slot></ComparisonState>";
    EXPECT_EQ(singleLine(*xml), expected);
}

/// A committed version-one preset file with a version-one sound is listed and loads with its identity, name,
/// and migrated sound.
TEST(StateFormat, VersionOnePresetFileLoads)
{
    const auto scratch = scratchDirectory();
    ASSERT_TRUE(scratch.createDirectory());
    {
        MSControlProcessor processor;
        const auto file = scratch.getChildFile("Vocal Lift.xml");
        const auto document = juce::String(R"(<MSControlPreset plugin="com.esgrove.mscontrol" version="1" id=")")
            + PRESET_ID + R"(" revision="5b6d2f0e9a8c4b7d8e1f2a3b4c5d6e7f" name="Vocal Lift">)" + WIDE_SOUND_VERSION_ONE
            + "</MSControlPreset>";
        ASSERT_TRUE(file.replaceWithText(document));
        const plugin_shared::PresetLibrary library(msControlSoundSchema(), processor.getParameters(), scratch);
        const auto listing = library.list();
        ASSERT_TRUE(listing.has_value());
        ASSERT_EQ(listing->presets.size(), 1U);
        const auto& preset = listing->presets.front();
        EXPECT_EQ(preset.id, PRESET_ID);
        EXPECT_EQ(preset.name, "Vocal Lift");
        EXPECT_TRUE(listing->rejectedFiles.empty());
        const auto loaded = library.load(preset);
        ASSERT_TRUE(loaded.has_value());
        const auto xml = plugin_shared::processingStateToXml(msControlSoundSchema(), loaded->snapshot);
        ASSERT_NE(xml, nullptr);
        EXPECT_EQ(singleLine(*xml), plugin_shared::test::withNeutralRouting(WIDE_SOUND_FROM_VERSION_ONE));
    }
    EXPECT_TRUE(scratch.deleteRecursively());
}

/// The host state keeps its root, editor settings, and version-one comparison state with the live sound in both slots,
/// writes no provenance without a preset, and restores into identical bytes.
TEST(StateFormat, HostStateKeepsItsCommittedLayout)
{
    MSControlProcessor processor;
    juce::MemoryBlock saved;
    processor.getStateInformation(saved);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(saved.getData(), static_cast<int>(saved.getSize()));
    ASSERT_NE(xml, nullptr);
    EXPECT_TRUE(xml->hasTagName("MSControl"));
    EXPECT_NE(xml->getChildByName("EditorState"), nullptr);
    EXPECT_EQ(xml->getChildByName("PresetProvenanceState"), nullptr);
    const auto* comparison = xml->getChildByName("ComparisonState");
    ASSERT_NE(comparison, nullptr);
    const auto sound = plugin_shared::processingStateToXml(msControlSoundSchema(), processor.getSoundSnapshot());
    ASSERT_NE(sound, nullptr);
    EXPECT_TRUE(sound->hasTagName("SoundState"));
    EXPECT_EQ(sound->getStringAttribute("version"), "4");
    const auto expected = juce::String(R"(<ComparisonState version="1" active="0"><Slot id="0">)") + singleLine(*sound)
        + R"(</Slot><Slot id="1">)" + singleLine(*sound) + "</Slot></ComparisonState>";
    EXPECT_EQ(singleLine(*comparison), expected);
    int parameterCount = 0;
    for (const auto* child : xml->getChildWithTagNameIterator("PARAM")) {
        EXPECT_TRUE(child->hasAttribute("id"));
        EXPECT_TRUE(child->hasAttribute("value"));
        ++parameterCount;
    }
    EXPECT_EQ(parameterCount, processor.getParameters().processor.getParameters().size());

    MSControlProcessor restored;
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    juce::MemoryBlock resaved;
    restored.getStateInformation(resaved);
    EXPECT_EQ(resaved, saved);
}
}  // namespace esgrove::ms_control::test
