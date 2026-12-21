/// Pins MS Control's saved formats against committed literal documents:
/// the version-two sound state and the version-one sound state it migrates,
/// the version-one comparison state of the host state, a version-one preset file, and the host state layout.
/// The documents are written out here rather than built with the current encoder,
/// so a change to the shared state code that breaks a committed format fails these tests.

#include "MSControlProcessor.h"
#include "Parameters.h"
#include "shared/state/PresetLibrary.h"
#include "shared/state/ProcessingState.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_core/juce_core.h>

#include <memory>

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

/// The version-one sound migrated to the version-two format:
/// minimum-phase mode at 24 dB per octave, the processing it was made with.
constexpr auto WIDE_SOUND_VERSION_TWO_MIGRATED {
    R"(<SoundState version="2" plugin="com.esgrove.mscontrol"><Param id="band1_mid" value="-1.341104507446289e-6"/>)"
    R"(<Param id="band1_side" value="-1.341104507446289e-6"/><Param id="band1_width" value="1.0"/>)"
    R"(<Param id="band2_mid" value="-1.341104507446289e-6"/><Param id="band2_side" value="-1.341104507446289e-6"/>)"
    R"(<Param id="band2_width" value="1.0"/><Param id="band3_mid" value="-1.341104507446289e-6"/>)"
    R"(<Param id="band3_side" value="-1.341104507446289e-6"/><Param id="band3_width" value="1.0"/>)"
    R"(<Param id="band_count" value="0.0"/><Param id="crossover1" value="200.0000610351562"/>)"
    R"(<Param id="crossover2" value="3000.0"/><Param id="invert_left" value="0.0"/><Param id="invert_right" value="0.0"/>)"
    R"(<Param id="mid" value="-1.341104507446289e-6"/><Param id="output_gain" value="-5.364418029785156e-7"/>)"
    R"(<Param id="pan" value="0.0"/><Param id="pan_law" value="1.0"/><Param id="phase" value="1.0"/>)"
    R"(<Param id="recover" value="0.0"/><Param id="side" value="-1.341104507446289e-6"/><Param id="slope" value="0.0"/>)"
    R"(<Param id="swap" value="0.0"/><Param id="width" value="1.5"/></SoundState>)",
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

/// A committed version-two sound reads as a complete sound and writes back byte for byte.
TEST(StateFormat, VersionTwoSoundRoundTripsTheCommittedFormat)
{
    EXPECT_EQ(rewrittenSound(WIDE_SOUND_VERSION_TWO_LINEAR), WIDE_SOUND_VERSION_TWO_LINEAR);
}

/// A committed version-one sound loads in minimum-phase mode at 24 dB per octave and writes back as version two.
TEST(StateFormat, VersionOneSoundMigratesToTheCommittedVersionTwoFormat)
{
    EXPECT_EQ(rewrittenSound(WIDE_SOUND_VERSION_ONE), WIDE_SOUND_VERSION_TWO_MIGRATED);
}

/// A committed version-one comparison state with a version-one and a version-two slot keeps its selection,
/// migrates the older slot, and writes back in the committed comparison layout.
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
        + WIDE_SOUND_VERSION_TWO_MIGRATED + R"(</Slot><Slot id="1">)" + WIDE_SOUND_VERSION_TWO_LINEAR
        + "</Slot></ComparisonState>";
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
        EXPECT_EQ(singleLine(*xml), WIDE_SOUND_VERSION_TWO_MIGRATED);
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
    EXPECT_EQ(sound->getStringAttribute("version"), "2");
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
