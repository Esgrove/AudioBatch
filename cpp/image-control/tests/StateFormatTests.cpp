/// Pins ImageControl's saved formats byte for byte against committed golden XML:
/// the version-three sound state, the version-two and version-one sound states it migrates, and the host state layout.
/// The sound state code is shared with MS Control, so these goldens show that ImageControl's formats stay unchanged.

#include "ImageControlProcessor.h"
#include "plugin-shared/tests/BandRoutingTestSupport.h"
#include "ProcessingState.h"

#include <gtest/gtest.h>

#include <memory>

namespace esgrove::image_control::test
{
namespace
{
/// The default sound in the version-three format, as the committed fuzzer seed sound-v3-default holds it.
constexpr auto DEFAULT_SOUND_VERSION_THREE {
    R"(<SoundState version="3" plugin="com.esgrove.imagecontrol"><Param id="band1_mid" value="0.0"/>)"
    R"(<Param id="band1_pan" value="0.0"/><Param id="band1_recover" value="0.0"/><Param id="band1_side" value="0.0"/>)"
    R"(<Param id="band1_width" value="1.0"/><Param id="band2_mid" value="0.0"/><Param id="band2_pan" value="0.0"/>)"
    R"(<Param id="band2_recover" value="0.0"/><Param id="band2_side" value="0.0"/><Param id="band2_width" value="1.0"/>)"
    R"(<Param id="band3_mid" value="0.0"/><Param id="band3_pan" value="0.0"/><Param id="band3_recover" value="0.0"/>)"
    R"(<Param id="band3_side" value="0.0"/><Param id="band3_width" value="1.0"/><Param id="band4_mid" value="0.0"/>)"
    R"(<Param id="band4_pan" value="0.0"/><Param id="band4_recover" value="0.0"/><Param id="band4_side" value="0.0"/>)"
    R"(<Param id="band4_width" value="1.0"/><Param id="crossover_high" value="5000.00048828125"/>)"
    R"(<Param id="crossover_low" value="100.0000305175781"/><Param id="crossover_mid" value="500.0000610351562"/>)"
    R"(<Param id="full_mid" value="0.0"/><Param id="full_side" value="0.0"/><Param id="full_width" value="1.0"/>)"
    R"(<Param id="mono" value="0.0"/><Param id="output_gain" value="0.0"/><Param id="phase" value="0.0"/>)"
    R"(<Param id="slope" value="0.0"/></SoundState>)",
};

/// The default sound in the version-two format, without the phase mode and the slope,
/// as the committed fuzzer seed sound-v2-default holds it.
constexpr auto DEFAULT_SOUND_VERSION_TWO {
    R"(<SoundState version="2" plugin="com.esgrove.imagecontrol"><Param id="band1_mid" value="0.0"/>)"
    R"(<Param id="band1_pan" value="0.0"/><Param id="band1_recover" value="0.0"/><Param id="band1_side" value="0.0"/>)"
    R"(<Param id="band1_width" value="1.0"/><Param id="band2_mid" value="0.0"/><Param id="band2_pan" value="0.0"/>)"
    R"(<Param id="band2_recover" value="0.0"/><Param id="band2_side" value="0.0"/><Param id="band2_width" value="1.0"/>)"
    R"(<Param id="band3_mid" value="0.0"/><Param id="band3_pan" value="0.0"/><Param id="band3_recover" value="0.0"/>)"
    R"(<Param id="band3_side" value="0.0"/><Param id="band3_width" value="1.0"/><Param id="band4_mid" value="0.0"/>)"
    R"(<Param id="band4_pan" value="0.0"/><Param id="band4_recover" value="0.0"/><Param id="band4_side" value="0.0"/>)"
    R"(<Param id="band4_width" value="1.0"/><Param id="crossover_high" value="5000.00048828125"/>)"
    R"(<Param id="crossover_low" value="100.0000305175781"/><Param id="crossover_mid" value="500.0000610351562"/>)"
    R"(<Param id="full_mid" value="0.0"/><Param id="full_side" value="0.0"/><Param id="full_width" value="1.0"/>)"
    R"(<Param id="mono" value="0.0"/><Param id="output_gain" value="0.0"/></SoundState>)",
};

/// The default sound in the version-one format, without the full-band stage, as the fuzzer seed sound-v1-default.
constexpr auto DEFAULT_SOUND_VERSION_ONE {
    R"(<SoundState version="1" plugin="com.esgrove.imagecontrol"><Param id="band1_mid" value="0.0"/>)"
    R"(<Param id="band1_pan" value="0.0"/><Param id="band1_recover" value="0.0"/><Param id="band1_side" value="0.0"/>)"
    R"(<Param id="band1_width" value="1.0"/><Param id="band2_mid" value="0.0"/><Param id="band2_pan" value="0.0"/>)"
    R"(<Param id="band2_recover" value="0.0"/><Param id="band2_side" value="0.0"/><Param id="band2_width" value="1.0"/>)"
    R"(<Param id="band3_mid" value="0.0"/><Param id="band3_pan" value="0.0"/><Param id="band3_recover" value="0.0"/>)"
    R"(<Param id="band3_side" value="0.0"/><Param id="band3_width" value="1.0"/><Param id="band4_mid" value="0.0"/>)"
    R"(<Param id="band4_pan" value="0.0"/><Param id="band4_recover" value="0.0"/><Param id="band4_side" value="0.0"/>)"
    R"(<Param id="band4_width" value="1.0"/><Param id="crossover_high" value="5000.00048828125"/>)"
    R"(<Param id="crossover_low" value="100.0000305175781"/><Param id="crossover_mid" value="500.0000610351562"/>)"
    R"(<Param id="mono" value="0.0"/><Param id="output_gain" value="0.0"/></SoundState>)",
};

/// Writes an element the way the committed goldens are stored, on one line without an XML declaration.
juce::String singleLine(const juce::XmlElement& xml)
{
    return xml.toString(juce::XmlElement::TextFormat().singleLine().withoutHeader());
}

/// Reads a golden sound with a fresh processor's parameters and writes it back, or returns an empty string.
juce::String rewrittenSound(const char* golden)
{
    const ImageControlProcessor processor;
    const auto source = juce::parseXML(golden);
    if (source == nullptr) {
        return {};
    }
    const auto snapshot = processingStateFromXml(*source, processor.getParameters());
    if (!snapshot) {
        return {};
    }
    const auto xml = processingStateToXml(*snapshot);
    return xml == nullptr ? juce::String {} : singleLine(*xml);
}
}  // namespace

/// A committed version-three sound gains only the neutral routing switches.
TEST(StateFormat, VersionThreeSoundGainsNeutralRouting)
{
    EXPECT_EQ(
        rewrittenSound(DEFAULT_SOUND_VERSION_THREE),
        plugin_shared::test::withNeutralRouting(DEFAULT_SOUND_VERSION_THREE)
    );
}

/// A committed version-two sound loads in linear-phase mode with the 24 dB slope and writes back as version four.
TEST(StateFormat, VersionTwoSoundMigratesToVersionFour)
{
    EXPECT_EQ(
        rewrittenSound(DEFAULT_SOUND_VERSION_TWO), plugin_shared::test::withNeutralRouting(DEFAULT_SOUND_VERSION_THREE)
    );
}

/// A committed version-one sound loads with the neutral full-band stage in linear-phase mode
/// and writes back as version four.
TEST(StateFormat, VersionOneSoundMigratesToVersionFour)
{
    EXPECT_EQ(
        rewrittenSound(DEFAULT_SOUND_VERSION_ONE), plugin_shared::test::withNeutralRouting(DEFAULT_SOUND_VERSION_THREE)
    );
}

/// The host state keeps its root, editor settings, and version-one comparison state with the live sound in both slots,
/// writes no provenance without a preset, and restores into identical bytes.
TEST(StateFormat, HostStateKeepsItsCommittedLayout)
{
    ImageControlProcessor processor;
    juce::MemoryBlock saved;
    processor.getStateInformation(saved);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(saved.getData(), static_cast<int>(saved.getSize()));
    ASSERT_NE(xml, nullptr);
    EXPECT_TRUE(xml->hasTagName("ImageControl"));
    EXPECT_NE(xml->getChildByName("EditorState"), nullptr);
    EXPECT_EQ(xml->getChildByName("PresetProvenanceState"), nullptr);
    const auto* comparison = xml->getChildByName("ComparisonState");
    ASSERT_NE(comparison, nullptr);
    const auto sound = processingStateToXml(captureProcessingState(processor.getParameters()));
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

    ImageControlProcessor restored;
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    juce::MemoryBlock resaved;
    restored.getStateInformation(resaved);
    EXPECT_EQ(resaved, saved);
}
}  // namespace esgrove::image_control::test
