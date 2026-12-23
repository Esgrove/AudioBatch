/// Tests MS Control's output meters from known inputs:
/// the processor's Mid and Side peaks, correlation, and width, their absence for mono output and without an editor,
/// the editor's peak ballistics and width readout, and the saved range of its peak meters.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "plugin-shared/state/EditableProcessor.h"
#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/PeakMeter.h"
#include "tests/TestSignals.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_core/juce_core.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <cmath>
#include <limits>
#include <numbers>

namespace esgrove::ms_control::test
{
namespace
{
/// Block size of the metered renders.
constexpr int METER_BLOCK {512};
/// Frequency of the metered sines, which reach their peak on a sample at the test sample rate.
constexpr double METER_FREQUENCY {50.0};

/// Renders one second of in-phase sines with the given channel amplitudes through a prepared processor.
void renderSines(MSControlProcessor& processor, const float leftAmplitude, const float rightAmplitude)
{
    juce::MidiBuffer midi;
    const int channels = processor.getTotalNumOutputChannels();
    juce::AudioBuffer<float> buffer(channels, METER_BLOCK);
    for (int start = 0; start < static_cast<int>(TEST_SAMPLE_RATE); start += METER_BLOCK) {
        for (int sample = 0; sample < METER_BLOCK; ++sample) {
            const auto phase = 2.0 * std::numbers::pi * METER_FREQUENCY * (start + sample) / TEST_SAMPLE_RATE;
            const auto value = static_cast<float>(std::sin(phase));
            buffer.setSample(0, sample, leftAmplitude * value);
            if (channels > 1) {
                buffer.setSample(1, sample, rightAmplitude * value);
            }
        }
        processor.processBlock(buffer, midi);
    }
}
}  // namespace

/// In-phase sines give their Mid and Side peaks, full correlation, and the ratio of their Side and Mid as width.
/// Reading the peaks starts the next interval at zero.
TEST(Meters, ProcessorMeasuresKnownStereoOutput)
{
    MSControlProcessor processor;
    processor.setMeteringEnabled(true);
    processor.prepareToPlay(TEST_SAMPLE_RATE, METER_BLOCK);
    renderSines(processor, 0.5F, 0.25F);
    const auto meters = processor.takeOutputMeters();
    EXPECT_NEAR(meters.midPeak, 0.375F, 1.0e-6F);
    EXPECT_NEAR(meters.sidePeak, 0.125F, 1.0e-6F);
    EXPECT_NEAR(meters.stereo.correlation, 1.0F, 1.0e-4F);
    EXPECT_NEAR(meters.stereo.width, 1.0F / 3.0F, 1.0e-4F);
    const auto next = processor.takeOutputMeters();
    EXPECT_FLOAT_EQ(next.midPeak, 0.0F);
    EXPECT_FLOAT_EQ(next.sidePeak, 0.0F);
}

/// Mono output has a Mid peak but no Side, correlation, or width.
TEST(Meters, MonoOutputHasNoStereoReading)
{
    MSControlProcessor processor;
    juce::AudioProcessor::BusesLayout monoToMono;
    monoToMono.inputBuses.add(juce::AudioChannelSet::mono());
    monoToMono.outputBuses.add(juce::AudioChannelSet::mono());
    ASSERT_TRUE(processor.setBusesLayout(monoToMono));
    processor.setMeteringEnabled(true);
    processor.prepareToPlay(TEST_SAMPLE_RATE, METER_BLOCK);
    renderSines(processor, 0.5F, 0.0F);
    const auto meters = processor.takeOutputMeters();
    EXPECT_NEAR(meters.midPeak, 0.5F, 1.0e-6F);
    EXPECT_FLOAT_EQ(meters.sidePeak, 0.0F);
    EXPECT_TRUE(std::isnan(meters.stereo.correlation));
    EXPECT_TRUE(std::isnan(meters.stereo.width));
}

/// Without an editor the processor measures nothing.
TEST(Meters, ProcessorMetersOnlyForAnEditor)
{
    MSControlProcessor processor;
    processor.prepareToPlay(TEST_SAMPLE_RATE, METER_BLOCK);
    renderSines(processor, 0.5F, 0.25F);
    const auto meters = processor.takeOutputMeters();
    EXPECT_FLOAT_EQ(meters.midPeak, 0.0F);
    EXPECT_FLOAT_EQ(meters.sidePeak, 0.0F);
    EXPECT_TRUE(std::isnan(meters.stereo.correlation));
    {
        const MSControlEditor editor(processor);
        renderSines(processor, 0.5F, 0.25F);
        EXPECT_GT(processor.takeOutputMeters().midPeak, 0.0F);
    }
    renderSines(processor, 0.5F, 0.25F);
    EXPECT_FLOAT_EQ(processor.takeOutputMeters().midPeak, 0.0F);
}

/// The editor's Mid meter rises to the peak at once, then its bar falls at the release rate
/// while its hold marker stays for the hold time. The width readout shows the measured ratio.
TEST(Meters, EditorMetersFollowTheirBallistics)
{
    MSControlProcessor processor;
    processor.prepareToPlay(TEST_SAMPLE_RATE, METER_BLOCK);
    MSControlEditor editor(processor);
    auto* midMeter = dynamic_cast<plugin_shared::PeakMeter*>(editor.getContent().findChildWithID("mid-meter"));
    auto* readout = dynamic_cast<juce::Label*>(editor.getContent().findChildWithID("width-readout"));
    ASSERT_NE(midMeter, nullptr);
    ASSERT_NE(readout, nullptr);
    EXPECT_EQ(readout->getText(), "-");

    renderSines(processor, 0.5F, 0.25F);
    editor.updateMeters(0.0);
    const float peakDecibels = juce::Decibels::gainToDecibels(0.375F);
    EXPECT_NEAR(midMeter->levelDecibels(), peakDecibels, 1.0e-3F);
    EXPECT_NEAR(midMeter->holdDecibels(), peakDecibels, 1.0e-3F);
    EXPECT_EQ(readout->getText(), "0.33");

    constexpr double elapsed {0.5};
    editor.updateMeters(elapsed);
    EXPECT_NEAR(
        midMeter->levelDecibels(),
        peakDecibels - static_cast<float>(plugin_shared::PEAK_BAR_RELEASE_DB_PER_SECOND * elapsed),
        1.0e-3F
    );
    EXPECT_NEAR(midMeter->holdDecibels(), peakDecibels, 1.0e-3F);
}

/// The width readout shows two decimals, "Side only" for Side without Mid, and a dash without a reading.
TEST(Meters, WidthReadoutText)
{
    EXPECT_EQ(widthReadoutText(0.627F), "0.63");
    EXPECT_EQ(widthReadoutText(std::numeric_limits<float>::infinity()), "Side only");
    EXPECT_EQ(widthReadoutText(std::numeric_limits<float>::quiet_NaN()), "-");
}

/// The editor's peak meters and the scale below them show the range of the editor state
/// and follow a change of either end, and the scale spans exactly that range on the meters.
/// The range is saved with the host state, and a state saved without it restores the default range.
TEST(Meters, EditorMetersFollowTheSavedMeterRange)
{
    using plugin_shared::MeterRange;
    MSControlProcessor source;
    EXPECT_EQ(plugin_shared::meterRangeSetting(source.getEditorState()), MeterRange {});
    const MeterRange chosen {.minDb = -36, .maxDb = 0};
    plugin_shared::storeMeterRange(source.getEditorState(), chosen);
    juce::MemoryBlock saved;
    source.getStateInformation(saved);

    MSControlProcessor restored;
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_EQ(plugin_shared::meterRangeSetting(restored.getEditorState()), chosen);
    MSControlEditor editor(restored);
    const auto* midMeter = dynamic_cast<plugin_shared::PeakMeter*>(editor.getContent().findChildWithID("mid-meter"));
    const auto* sideMeter = dynamic_cast<plugin_shared::PeakMeter*>(editor.getContent().findChildWithID("side-meter"));
    const auto* scale = dynamic_cast<plugin_shared::PeakMeterScale*>(editor.getContent().findChildWithID("peak-scale"));
    ASSERT_NE(midMeter, nullptr);
    ASSERT_NE(sideMeter, nullptr);
    ASSERT_NE(scale, nullptr);
    EXPECT_EQ(midMeter->meterRange(), chosen);
    EXPECT_EQ(sideMeter->meterRange(), chosen);
    EXPECT_EQ(scale->meterRange(), chosen);
    const auto inContent = [](const juce::Component& component, const juce::Rectangle<float> bounds) {
        return (bounds + component.getPosition().toFloat()).toNearestInt();
    };
    const auto sideLevels = inContent(*sideMeter, sideMeter->levelBounds());
    const auto scaleLevels = inContent(*scale, scale->levelBounds());
    EXPECT_EQ(inContent(*midMeter, midMeter->levelBounds()).getX(), sideLevels.getX());
    EXPECT_EQ(scaleLevels.getX(), sideLevels.getX());
    EXPECT_EQ(scaleLevels.getRight(), sideLevels.getRight());
    EXPECT_GE(scale->getY(), sideMeter->getBottom());

    restored.getEditorState().setProperty(plugin_shared::METER_MAX_DB_PROPERTY, 12, nullptr);
    EXPECT_EQ(midMeter->meterRange(), (MeterRange {.minDb = -36, .maxDb = 12}));
    restored.getEditorState().setProperty(plugin_shared::METER_MIN_DB_PROPERTY, -60, nullptr);
    EXPECT_EQ(sideMeter->meterRange(), (MeterRange {.minDb = -60, .maxDb = 12}));
    EXPECT_EQ(scale->meterRange(), (MeterRange {.minDb = -60, .maxDb = 12}));
    // A hand-edited bottom above the top gives way to the top.
    restored.getEditorState().setProperty(plugin_shared::METER_MAX_DB_PROPERTY, -24, nullptr);
    restored.getEditorState().setProperty(plugin_shared::METER_MIN_DB_PROPERTY, -24, nullptr);
    EXPECT_EQ(midMeter->meterRange(), (MeterRange {.minDb = -36, .maxDb = -24}));

    const auto xml = juce::AudioProcessor::getXmlFromBinary(saved.getData(), static_cast<int>(saved.getSize()));
    ASSERT_NE(xml, nullptr);
    auto* editorState = xml->getChildByName(plugin_shared::EDITOR_STATE_TAG);
    ASSERT_NE(editorState, nullptr);
    editorState->removeAttribute(plugin_shared::METER_MIN_DB_PROPERTY);
    editorState->removeAttribute(plugin_shared::METER_MAX_DB_PROPERTY);
    juce::AudioProcessor::copyXmlToBinary(*xml, saved);
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_EQ(plugin_shared::meterRangeSetting(restored.getEditorState()), MeterRange {});
    EXPECT_EQ(midMeter->meterRange(), MeterRange {});
}
}  // namespace esgrove::ms_control::test
