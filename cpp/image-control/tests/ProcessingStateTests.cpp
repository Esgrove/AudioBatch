/// Tests portable sound snapshots independently of host state, including strict XML rejection and scope boundaries.

#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/state/EditableProcessor.h"
#include "plugin-shared/state/SoundSchema.h"
#include "ProcessingState.h"

#include <gtest/gtest.h>

#include <algorithm>
#include <array>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <limits>
#include <optional>
#include <rapidcheck.h>
#include <thread>
#include <utility>

namespace esgrove::image_control::test
{
namespace
{
/// Removes the switches absent from older sounds and returns their expected migrated values to neutral.
void removeRouting(juce::XmlElement& xml, plugin_shared::ProcessingSnapshot& expected)
{
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        for (const auto& parameterId :
             {swapParameterId(band), invertLeftParameterId(band), invertRightParameterId(band)})
        {
            xml.removeChildElement(xml.getChildByAttribute("id", parameterId), true);
            expected.at(parameterId) = 0.0F;
        }
    }
}

/// Generated continuous values lie on a grid of this many steps across each parameter range, including both ends.
constexpr int LEGAL_VALUE_STEPS {1'000'000};
/// Out-of-range values sit this share of the parameter range beyond its nearest end.
constexpr double OUT_OF_RANGE_SHARE {0.001};

/// One way to damage a single entry of an otherwise valid sound snapshot.
enum class SnapshotDamage : std::uint8_t {
    missing,
    duplicate,
    belowRange,
    aboveRange,
};

/// Full-band parameters that version-two sound states add, with the neutral plain values version one implies.
constexpr std::array<std::pair<const char*, float>, 3> FULL_BAND_NEUTRALS {
    {
        {FULL_MID_ID, 0.0F},
        {FULL_SIDE_ID, 0.0F},
        {FULL_WIDTH_ID, 1.0F},
    },
};

/// Phase mode and slope parameters that version three adds, with the values older states load with:
/// linear-phase mode and the 24 dB slope.
constexpr std::array<std::pair<const char*, float>, 2> PHASE_NEUTRALS {
    {
        {PHASE_ID, 0.0F},
        {SLOPE_ID, 0.0F},
    },
};

/// Captures public state APIs once from the first synchronous parameter notification during host restore.
class RestoreSnapshotListener final : public juce::AudioProcessorValueTreeState::Listener
{
public:
    /// Consumes the request before running it, so reentrant host callbacks cannot repeat the observation.
    void parameterChanged(const juce::String& /*parameterId*/, float /*value*/) override
    {
        if (const auto action = std::exchange(callback, {})) {
            ++calls;
            action();
        }
    }

    /// One-shot observation owned by the enclosing test and run on the restoring thread.
    std::function<void()> callback;
    /// Number of callbacks that actually captured a target.
    int calls {0};
};

/// Establishes edited live values for missing-default and invalid-token restore checks.
void prepareRestoreSnapshotProcessor(ImageControlProcessor& processor)
{
    for (const auto& [parameterId, value] :
         ProcessingSnapshot {
             {midGainParameterId(3), -4.2F},
             {widthParameterId(3), 1.9F},
         })
    {
        auto& parameter = *processor.getParameters().getParameter(parameterId);
        parameter.setValueNotifyingHost(parameter.convertTo0to1(value));
    }
}

/// Draws one legal plain value: a whole switch state for a boolean parameter,
/// otherwise a point on a fine grid across the parameter's full range.
/// Runs inside a RapidCheck property.
float generateLegalValue(const juce::RangedAudioParameter& parameter)
{
    if (parameter.isBoolean()) {
        return *rc::gen::element(0.0F, 1.0F);
    }
    const auto& range = parameter.getNormalisableRange();
    const auto step = static_cast<float>(*rc::gen::inRange(0, LEGAL_VALUE_STEPS + 1));
    const float value = range.start + (range.end - range.start) * (step / static_cast<float>(LEGAL_VALUE_STEPS));
    return std::clamp(value, range.start, range.end);
}

/// Draws a complete legal sound snapshot covering every sound parameter of the processor.
/// Runs inside a RapidCheck property.
ProcessingSnapshot generateLegalSnapshot(const juce::AudioProcessorValueTreeState& parameters)
{
    auto snapshot = captureProcessingState(parameters);
    for (auto& [parameterId, value] : snapshot) {
        value = generateLegalValue(*parameters.getParameter(parameterId));
    }
    return snapshot;
}

/// Verifies every saved host parameter against the real finite parameter boundary's atomic readback.
void expectAcceptedRestoreSnapshot(const juce::XmlElement& xml, const ProcessingSnapshot& expected)
{
    for (const auto& [parameterId, value] : expected) {
        SCOPED_TRACE(parameterId.toStdString());
        const auto* child = xml.getChildByAttribute("id", parameterId);
        ASSERT_NE(child, nullptr);
        EXPECT_TRUE(juce::exactlyEqual(static_cast<float>(child->getDoubleAttribute("value")), value));
    }
}
}  // namespace

/// Detached targets must already match accepted sound and strict comparison XML during synchronous restore callbacks.
TEST(ProcessingState, ReentrantRestoreSnapshotsCanonicalizeEveryParameterBeforePublication)
{
    ImageControlProcessor source;
    auto& output = *source.getParameters().getParameter(OUTPUT_GAIN_ID);
    output.setValueNotifyingHost(output.convertTo0to1(-6.0F));
    const auto inactiveSound = source.getSoundSnapshot();
    ASSERT_TRUE(source.selectComparisonSlot(1));
    juce::MemoryBlock state;
    source.getStateInformation(state);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(state.getData(), static_cast<int>(state.getSize()));
    ASSERT_NE(xml, nullptr);
    const ProcessingSnapshot inputs {
        {crossoverParameterId(0), 137.23F},
        {crossoverParameterId(1), 1234.5677F},
        {crossoverParameterId(2), 40'000.0F},
        {midGainParameterId(0), 500.0F},
        {sideGainParameterId(1), -500.0F},
        {panParameterId(0), -37.5F},
        {panParameterId(1), 1000.0F},
        {widthParameterId(0), 0.735F},
        {widthParameterId(1), 5.0F},
        {recoverParameterId(0), 37.5F},
        {recoverParameterId(1), -20.0F},
        {recoverParameterId(2), 300.0F},
        {soloParameterId(0), 0.49F},
        {soloParameterId(1), 0.51F},
        {OUTPUT_GAIN_ID, 500.0F},
        {BYPASS_ID, 0.7F},
        {DELTA_ID, 0.3F},
        {MONO_ID, 0.5F},
    };
    for (const auto& [parameterId, value] : inputs) {
        auto* child = xml->getChildByAttribute("id", parameterId);
        ASSERT_NE(child, nullptr);
        child->setAttribute("value", static_cast<double>(value));
    }
    xml->getChildByAttribute("id", midGainParameterId(3))->setAttribute("value", "nan");
    xml->removeChildElement(xml->getChildByAttribute("id", widthParameterId(3)), true);
    juce::AudioProcessor::copyXmlToBinary(*xml, state);

    // An independent live parameter path supplies exact accepted readback, including skew and step round trips.
    ImageControlProcessor accepted;
    prepareRestoreSnapshotProcessor(accepted);
    for (const auto& [parameterId, value] : inputs) {
        auto& parameter = *accepted.getParameters().getParameter(parameterId);
        parameter.setValueNotifyingHost(parameter.convertTo0to1(value));
    }
    auto& defaultWidth = *accepted.getParameters().getParameter(widthParameterId(3));
    defaultWidth.setValueNotifyingHost(defaultWidth.getDefaultValue());
    const auto expected = accepted.getSoundSnapshot();
    const auto expectedParameters = captureProcessingState(accepted.getParameters(), false);
    EXPECT_FLOAT_EQ(expected.at(recoverParameterId(0)), 38.0F);
    EXPECT_FLOAT_EQ(expected.at(MONO_ID), 1.0F);
    EXPECT_FLOAT_EQ(expected.at(widthParameterId(3)), 1.0F);

    for (const bool nested : {false, true}) {
        for (const bool fromWorker : {false, true}) {
            SCOPED_TRACE(nested);
            SCOPED_TRACE(fromWorker);
            ImageControlProcessor processor;
            prepareRestoreSnapshotProcessor(processor);
            juce::MemoryBlock outerState;
            processor.getStateInformation(outerState);
            const auto outerXml
                = juce::AudioProcessor::getXmlFromBinary(outerState.getData(), static_cast<int>(outerState.getSize()));
            ASSERT_NE(outerXml, nullptr);
            // The first parameter callback must still see a complete canonical target for later unwritten controls.
            const auto trigger = outerXml->getFirstChildElement()->getStringAttribute("id");
            auto& triggerParameter = *processor.getParameters().getParameter(trigger);
            const auto* triggerTarget = (nested ? outerXml : xml)->getChildByAttribute("id", trigger);
            ASSERT_NE(triggerTarget, nullptr);
            const auto target = static_cast<float>(triggerTarget->getDoubleAttribute("value"));
            triggerParameter.setValueNotifyingHost(triggerParameter.convertTo0to1(target) >= 0.5F ? 0.0F : 1.0F);
            const auto first = nested ? outerState : state;
            std::optional<plugin_shared::PresetPresentation> presentation;
            ProcessingSnapshot sound;
            juce::MemoryBlock reentrant;
            RestoreSnapshotListener listener;
            listener.callback = [&] {
                if (nested) {
                    processor.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
                }
                sound = processor.getSoundSnapshot();
                presentation = processor.getPresetPresentation();
                processor.getStateInformation(reentrant);
            };
            processor.getParameters().addParameterListener(trigger, &listener);
            if (fromWorker) {
                // No message dispatch while joining: restore and its reentrant readers must remain worker-safe.
                std::thread worker([&] {
                    processor.setStateInformation(first.getData(), static_cast<int>(first.getSize()));
                });
                worker.join();
            } else {
                processor.setStateInformation(first.getData(), static_cast<int>(first.getSize()));
            }
            processor.getParameters().removeParameterListener(trigger, &listener);
            ASSERT_EQ(listener.calls, 1);
            ASSERT_TRUE(presentation.has_value());
            EXPECT_TRUE(sameProcessingState(sound, expected));
            const auto capturedPresentation = presentation.value_or(plugin_shared::PresetPresentation {});
            EXPECT_TRUE(sameProcessingState(capturedPresentation.sound, expected));
            EXPECT_EQ(capturedPresentation.comparisonSlot, 1);
            EXPECT_TRUE(sameProcessingState(processor.getSoundSnapshot(), expected));
            EXPECT_TRUE(
                sameProcessingState(captureProcessingState(processor.getParameters(), false), expectedParameters)
            );
            const auto saved
                = juce::AudioProcessor::getXmlFromBinary(reentrant.getData(), static_cast<int>(reentrant.getSize()));
            ASSERT_NE(saved, nullptr);
            expectAcceptedRestoreSnapshot(*saved, expectedParameters);
            const auto comparison = comparisonStateFromXml(*saved, processor.getParameters());
            ASSERT_TRUE(comparison.has_value());
            const auto capturedComparison = comparison.value_or(ComparisonState {});
            EXPECT_EQ(capturedComparison.active, 1);
            EXPECT_TRUE(sameProcessingState(capturedComparison.slots[1], expected));
            EXPECT_TRUE(sameProcessingState(capturedComparison.slots[0], inactiveSound));
            ImageControlProcessor roundTrip;
            roundTrip.setStateInformation(reentrant.getData(), static_cast<int>(reentrant.getSize()));
            EXPECT_EQ(roundTrip.getActiveComparisonSlot(), 1);
            EXPECT_TRUE(sameProcessingState(roundTrip.getSoundSnapshot(), expected));
            const auto recalledInactive = processingStateAfterRecall(inactiveSound, roundTrip.getParameters());
            ASSERT_TRUE(roundTrip.selectComparisonSlot(0));
            EXPECT_TRUE(sameProcessingState(roundTrip.getSoundSnapshot(), recalledInactive));
        }
    }
}

/// Legacy restores seed both comparison slots from legal accepted sound, not unclamped host XML.
TEST(ProcessingState, LegacyRestoreSeedsRoundTrippableCanonicalComparisonSlots)
{
    ImageControlProcessor source;
    const auto xml = source.getParameters().copyState().createXml();
    ASSERT_NE(xml, nullptr);
    xml->getChildByAttribute("id", OUTPUT_GAIN_ID)->setAttribute("value", 500.0);
    xml->getChildByAttribute("id", MONO_ID)->setAttribute("value", 0.5);
    xml->getChildByAttribute("id", recoverParameterId(0))->setAttribute("value", 37.5);
    juce::MemoryBlock state;
    juce::AudioProcessor::copyXmlToBinary(*xml, state);
    ImageControlProcessor restored;
    restored.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
    const auto expected = restored.getSoundSnapshot();
    EXPECT_FLOAT_EQ(expected.at(OUTPUT_GAIN_ID), OUTPUT_GAIN_MAX_DB);
    EXPECT_FLOAT_EQ(expected.at(MONO_ID), 1.0F);
    EXPECT_FLOAT_EQ(expected.at(recoverParameterId(0)), 38.0F);
    restored.getStateInformation(state);
    const auto saved = juce::AudioProcessor::getXmlFromBinary(state.getData(), static_cast<int>(state.getSize()));
    ASSERT_NE(saved, nullptr);
    const auto comparison = comparisonStateFromXml(*saved, restored.getParameters());
    ASSERT_TRUE(comparison.has_value());
    for (const auto& slot : comparison.value_or(ComparisonState {}).slots) {
        EXPECT_TRUE(sameProcessingState(slot, expected));
    }
    ImageControlProcessor roundTrip;
    roundTrip.setStateInformation(state.getData(), static_cast<int>(state.getSize()));
    ASSERT_TRUE(roundTrip.selectComparisonSlot(1));
    EXPECT_TRUE(sameProcessingState(roundTrip.getSoundSnapshot(), expected));
}

TEST(ProcessingState, SoundScopeExcludesAuditionAndIncludesMonoAndOutput)
{
    ImageControlProcessor processor;
    const auto sound = captureProcessingState(processor.getParameters());
    const auto all = captureProcessingState(processor.getParameters(), false);
    EXPECT_EQ(sound.size(), 42U);
    EXPECT_EQ(all.size(), 48U);
    EXPECT_TRUE(sound.contains(MONO_ID));
    for (const auto* parameterId : {FULL_MID_ID, FULL_SIDE_ID, FULL_WIDTH_ID, PHASE_ID, SLOPE_ID}) {
        EXPECT_TRUE(sound.contains(parameterId));
    }
    EXPECT_TRUE(sound.contains(OUTPUT_GAIN_ID));
    EXPECT_FALSE(sound.contains(BYPASS_ID));
    EXPECT_FALSE(sound.contains(DELTA_ID));
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        EXPECT_FALSE(sound.contains(soloParameterId(band)));
        EXPECT_TRUE(all.contains(soloParameterId(band)));
    }
}

TEST(ProcessingState, XmlRoundTripsEveryPlainValueExactly)
{
    ImageControlProcessor processor;
    const auto sound = captureProcessingState(processor.getParameters());
    const auto xml = processingStateToXml(sound);
    ASSERT_TRUE(xml->hasTagName("SoundState"));
    EXPECT_EQ(xml->getStringAttribute("plugin"), "com.esgrove.imagecontrol");
    const auto parsed = processingStateFromXml(*xml, processor.getParameters());
    ASSERT_TRUE(parsed.has_value());
    if (parsed.has_value()) {
        EXPECT_TRUE(sameProcessingState(sound, *parsed));
    }
}

TEST(ProcessingState, RejectsValuesBeforeRoundingAndFractionalBooleanStates)
{
    ImageControlProcessor processor;
    const auto sound = captureProcessingState(processor.getParameters());
    const auto xml = processingStateToXml(sound);
    auto* output = xml->getChildByAttribute("id", OUTPUT_GAIN_ID);
    ASSERT_NE(output, nullptr);
    output->setAttribute("value", "12.0000000001");
    EXPECT_FALSE(processingStateFromXml(*xml, processor.getParameters()));
    output->setAttribute("value", "-24.0000000001");
    EXPECT_FALSE(processingStateFromXml(*xml, processor.getParameters()));
    output->setAttribute("value", "0");
    auto* mono = xml->getChildByAttribute("id", MONO_ID);
    ASSERT_NE(mono, nullptr);
    mono->setAttribute("value", "0.5");
    EXPECT_FALSE(processingStateFromXml(*xml, processor.getParameters()));
}

TEST(ProcessingState, RejectsIncompleteUnknownDuplicateNonFiniteAndOutOfRangeData)
{
    ImageControlProcessor processor;
    const auto sound = captureProcessingState(processor.getParameters());
    for (const auto* invalid : {"nan", "inf", "-inf", "1garbage", "100000", "-100000", ""}) {
        const auto xml = processingStateToXml(sound);
        xml->getFirstChildElement()->setAttribute("value", invalid);
        EXPECT_FALSE(processingStateFromXml(*xml, processor.getParameters()));
    }
    auto xml = processingStateToXml(sound);
    xml->getFirstChildElement()->setAttribute("id", "unknown");
    EXPECT_FALSE(processingStateFromXml(*xml, processor.getParameters()));
    xml = processingStateToXml(sound);
    xml->addChildElement(new juce::XmlElement(*xml->getFirstChildElement()));
    EXPECT_FALSE(processingStateFromXml(*xml, processor.getParameters()));
    xml = processingStateToXml(sound);
    xml->removeChildElement(xml->getFirstChildElement(), true);
    EXPECT_FALSE(processingStateFromXml(*xml, processor.getParameters()));
    for (const auto* unsupported : {"0", "5", "4.0", ""}) {
        xml = processingStateToXml(sound);
        xml->setAttribute("version", unsupported);
        EXPECT_FALSE(processingStateFromXml(*xml, processor.getParameters()));
    }
    xml = processingStateToXml(sound);
    xml->setAttribute("plugin", "other.plugin");
    EXPECT_FALSE(processingStateFromXml(*xml, processor.getParameters()));
    auto invalid = sound;
    invalid.at(OUTPUT_GAIN_ID) = std::numeric_limits<float>::quiet_NaN();
    EXPECT_FALSE(processor.loadSoundSnapshot(invalid, "Invalid"));
}

/// Random complete sound snapshots survive the XML codec bit for bit, across every parameter's full legal range.
TEST(ProcessingStateProperties, LegalSnapshotsRoundTripBitForBit)
{
    ImageControlProcessor processor;
    const auto& parameters = processor.getParameters();
    EXPECT_TRUE(rc::check([&parameters] {
        const auto snapshot = generateLegalSnapshot(parameters);
        const auto xml = processingStateToXml(snapshot);
        RC_ASSERT(xml != nullptr);
        const auto parsed = processingStateFromXml(*xml, parameters);
        RC_ASSERT(parsed.has_value());
        RC_ASSERT(parsed->size() == snapshot.size());
        for (const auto& [parameterId, value] : snapshot) {
            RC_ASSERT(parsed->contains(parameterId));
            RC_ASSERT(juce::exactlyEqual(parsed->at(parameterId), value));
        }
    }));
}

/// A single missing, duplicated, or out-of-range entry rejects the whole snapshot rather than loading part of it.
TEST(ProcessingStateProperties, OneDamagedEntryRejectsTheWholeSnapshot)
{
    ImageControlProcessor processor;
    const auto& parameters = processor.getParameters();
    EXPECT_TRUE(rc::check([&parameters] {
        const auto xml = processingStateToXml(generateLegalSnapshot(parameters));
        RC_ASSERT(xml != nullptr);
        auto* child = xml->getChildElement(*rc::gen::inRange(0, xml->getNumChildElements()));
        const auto& range = parameters.getParameter(child->getStringAttribute("id"))->getNormalisableRange();
        const double margin = static_cast<double>(range.end - range.start) * OUT_OF_RANGE_SHARE;
        switch (*rc::gen::element(
            SnapshotDamage::missing, SnapshotDamage::duplicate, SnapshotDamage::belowRange, SnapshotDamage::aboveRange
        ))
        {
            case SnapshotDamage::missing:
                xml->removeChildElement(child, true);
                break;
            case SnapshotDamage::duplicate:
                xml->addChildElement(new juce::XmlElement(*child));
                break;
            case SnapshotDamage::belowRange:
                child->setAttribute("value", static_cast<double>(range.start) - margin);
                break;
            case SnapshotDamage::aboveRange:
                child->setAttribute("value", static_cast<double>(range.end) + margin);
                break;
        }
        RC_ASSERT(!processingStateFromXml(*xml, parameters).has_value());
    }));
}

/// Writes a version-two sound state by hand, the format saved before the phase mode,
/// and reads it in linear-phase mode with the 24 dB slope.
/// Version two may carry neither parameter, and version three must carry both.
TEST(ProcessingState, VersionTwoStatesLoadInLinearPhaseMode)
{
    ImageControlProcessor processor;
    auto sound = captureProcessingState(processor.getParameters());
    sound.at(PHASE_ID) = 1.0F;
    sound.at(SLOPE_ID) = 1.0F;
    sound.at(FULL_WIDTH_ID) = 1.5F;
    const auto xml = processingStateToXml(sound);
    ASSERT_NE(xml, nullptr);
    for (const auto& [parameterId, neutral] : PHASE_NEUTRALS) {
        xml->removeChildElement(xml->getChildByAttribute("id", parameterId), true);
    }
    removeRouting(*xml, sound);
    xml->setAttribute("version", 2);
    const auto parsed = processingStateFromXml(*xml, processor.getParameters());
    if (!parsed.has_value()) {
        FAIL() << "A version-two sound state without the phase mode and slope must load";
    }
    for (const auto& [parameterId, neutral] : PHASE_NEUTRALS) {
        EXPECT_TRUE(juce::exactlyEqual(parsed->at(parameterId), neutral));
    }
    EXPECT_TRUE(juce::exactlyEqual(parsed->at(FULL_WIDTH_ID), 1.5F));

    xml->setAttribute("version", 3);
    EXPECT_FALSE(processingStateFromXml(*xml, processor.getParameters()));
    const auto withPhase = processingStateToXml(sound);
    removeRouting(*withPhase, sound);
    withPhase->setAttribute("version", 2);
    EXPECT_FALSE(processingStateFromXml(*withPhase, processor.getParameters()));
    const auto withoutSlope = processingStateToXml(sound);
    withoutSlope->removeChildElement(withoutSlope->getChildByAttribute("id", SLOPE_ID), true);
    EXPECT_FALSE(processingStateFromXml(*withoutSlope, processor.getParameters()));
}

/// Writes a version-one sound state by hand, the format saved before the full-band stage,
/// and reads it with the neutral full-band stage in linear-phase mode.
TEST(ProcessingState, VersionOneStatesLoadWithNeutralFullBandValues)
{
    ImageControlProcessor processor;
    auto sound = captureProcessingState(processor.getParameters());
    sound.at(midGainParameterId(1)) = -6.0F;
    sound.at(widthParameterId(2)) = 0.4F;
    const auto xml = processingStateToXml(sound);
    ASSERT_NE(xml, nullptr);
    EXPECT_EQ(xml->getStringAttribute("version"), "4");
    for (const auto& [parameterId, neutral] : FULL_BAND_NEUTRALS) {
        xml->removeChildElement(xml->getChildByAttribute("id", parameterId), true);
    }
    for (const auto& [parameterId, neutral] : PHASE_NEUTRALS) {
        xml->removeChildElement(xml->getChildByAttribute("id", parameterId), true);
    }
    removeRouting(*xml, sound);
    xml->setAttribute("version", 1);
    const auto parsed = processingStateFromXml(*xml, processor.getParameters());
    if (!parsed.has_value()) {
        FAIL() << "A version-one sound state without full-band parameters must load";
    }
    const auto& restored = parsed.value();
    EXPECT_EQ(restored.size(), sound.size());
    for (const auto& [parameterId, neutral] : FULL_BAND_NEUTRALS) {
        EXPECT_TRUE(juce::exactlyEqual(restored.at(parameterId), neutral));
    }
    EXPECT_TRUE(juce::exactlyEqual(restored.at(midGainParameterId(1)), -6.0F));
    EXPECT_TRUE(juce::exactlyEqual(restored.at(widthParameterId(2)), 0.4F));

    // Version two must carry every full-band parameter, and version one may carry none of them.
    xml->setAttribute("version", 2);
    EXPECT_FALSE(processingStateFromXml(*xml, processor.getParameters()));
    const auto mixed = processingStateToXml(sound);
    mixed->removeChildElement(mixed->getChildByAttribute("id", FULL_SIDE_ID), true);
    mixed->removeChildElement(mixed->getChildByAttribute("id", FULL_WIDTH_ID), true);
    for (const auto& [parameterId, neutral] : PHASE_NEUTRALS) {
        mixed->removeChildElement(mixed->getChildByAttribute("id", parameterId), true);
    }
    removeRouting(*mixed, sound);
    mixed->setAttribute("version", 1);
    EXPECT_FALSE(processingStateFromXml(*mixed, processor.getParameters()));
}

/// Any legal version-one snapshot loads unchanged,
/// with the full-band parameters at their neutral values in linear-phase mode.
TEST(ProcessingStateProperties, VersionOneSnapshotsMigrateToNeutralFullBandValues)
{
    ImageControlProcessor processor;
    const auto& parameters = processor.getParameters();
    EXPECT_TRUE(rc::check([&parameters] {
        auto snapshot = generateLegalSnapshot(parameters);
        const auto xml = processingStateToXml(snapshot);
        RC_ASSERT(xml != nullptr);
        for (const auto& [parameterId, neutral] : FULL_BAND_NEUTRALS) {
            xml->removeChildElement(xml->getChildByAttribute("id", parameterId), true);
            snapshot.at(parameterId) = neutral;
        }
        for (const auto& [parameterId, neutral] : PHASE_NEUTRALS) {
            xml->removeChildElement(xml->getChildByAttribute("id", parameterId), true);
            snapshot.at(parameterId) = neutral;
        }
        removeRouting(*xml, snapshot);
        xml->setAttribute("version", 1);
        const auto parsed = processingStateFromXml(*xml, parameters);
        RC_ASSERT(parsed.has_value());
        RC_ASSERT(parsed->size() == snapshot.size());
        for (const auto& [parameterId, value] : snapshot) {
            RC_ASSERT(juce::exactlyEqual(parsed->at(parameterId), value));
        }
    }));
}

/// Any legal version-two snapshot loads unchanged, in linear-phase mode with the 24 dB slope.
TEST(ProcessingStateProperties, VersionTwoSnapshotsMigrateToLinearPhase)
{
    ImageControlProcessor processor;
    const auto& parameters = processor.getParameters();
    EXPECT_TRUE(rc::check([&parameters] {
        auto snapshot = generateLegalSnapshot(parameters);
        const auto xml = processingStateToXml(snapshot);
        RC_ASSERT(xml != nullptr);
        for (const auto& [parameterId, neutral] : PHASE_NEUTRALS) {
            xml->removeChildElement(xml->getChildByAttribute("id", parameterId), true);
            snapshot.at(parameterId) = neutral;
        }
        removeRouting(*xml, snapshot);
        xml->setAttribute("version", 2);
        const auto parsed = processingStateFromXml(*xml, parameters);
        RC_ASSERT(parsed.has_value());
        RC_ASSERT(parsed->size() == snapshot.size());
        for (const auto& [parameterId, value] : snapshot) {
            RC_ASSERT(juce::exactlyEqual(parsed->at(parameterId), value));
        }
    }));
}
}  // namespace esgrove::image_control::test
