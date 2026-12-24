/// Tests MS Control's parameters: the ids in host order, the version hints, ranges, defaults, and automatable flags,
/// the choice texts, and the rejection of non-finite values and invalid text.

#include "MSControlProcessor.h"
#include "Parameters.h"

#include <gtest/gtest.h>

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <limits>
#include <vector>

namespace esgrove::ms_control::test
{
namespace
{
/// The declared contract of one parameter, in plain units.
struct ExpectedParameter final {
    /// Stable parameter id.
    juce::String id;
    /// Lowest plain value.
    float minimum {0.0F};
    /// Highest plain value.
    float maximum {0.0F};
    /// Plain default value.
    float defaultValue {0.0F};
    /// Whether hosts may automate the parameter.
    bool automatable {true};
    /// Version hint that hosts recognise the parameter by.
    int versionHint {PARAMETER_VERSION};
};

/// Largest difference between a declared and a stored plain value that the range's step snapping causes.
constexpr float SNAPPING_TOLERANCE {1.0e-4F};
/// Largest such difference as a share of the value, which the logarithmic frequency range causes at high frequencies.
constexpr float RELATIVE_SNAPPING_TOLERANCE {1.0e-6F};

/// Lists every parameter in the host order the layout must keep, with its range, default, and automation flag.
std::vector<ExpectedParameter> expectedParameters()
{
    std::vector<ExpectedParameter> expected {
        {.id = MID_ID, .minimum = -60.0F, .maximum = 12.0F, .defaultValue = 0.0F},
        {.id = SIDE_ID, .minimum = -60.0F, .maximum = 12.0F, .defaultValue = 0.0F},
        {.id = WIDTH_ID, .minimum = 0.0F, .maximum = 2.0F, .defaultValue = 1.0F},
        {.id = RECOVER_ID, .minimum = 0.0F, .maximum = 200.0F, .defaultValue = 0.0F},
        {.id = PAN_ID, .minimum = -100.0F, .maximum = 100.0F, .defaultValue = 0.0F},
        {.id = PAN_LAW_ID, .minimum = 0.0F, .maximum = 1.0F, .defaultValue = 0.0F, .automatable = false},
        {.id = BAND_COUNT_ID, .minimum = 0.0F, .maximum = 2.0F, .defaultValue = 0.0F, .automatable = false},
        {.id = "crossover1", .minimum = 20.0F, .maximum = 20'000.0F, .defaultValue = 120.0F},
        {.id = "crossover2", .minimum = 20.0F, .maximum = 20'000.0F, .defaultValue = 500.0F},
    };
    for (int band = 1; band <= 3; ++band) {
        const auto prefix = "band" + juce::String(band) + "_";
        expected.push_back({.id = prefix + "mid", .minimum = -60.0F, .maximum = 12.0F, .defaultValue = 0.0F});
        expected.push_back({.id = prefix + "side", .minimum = -60.0F, .maximum = 12.0F, .defaultValue = 0.0F});
        expected.push_back({.id = prefix + "width", .minimum = 0.0F, .maximum = 2.0F, .defaultValue = 1.0F});
    }
    expected.push_back({.id = SWAP_ID, .minimum = 0.0F, .maximum = 1.0F, .defaultValue = 0.0F});
    expected.push_back({.id = INVERT_LEFT_ID, .minimum = 0.0F, .maximum = 1.0F, .defaultValue = 0.0F});
    expected.push_back({.id = INVERT_RIGHT_ID, .minimum = 0.0F, .maximum = 1.0F, .defaultValue = 0.0F});
    expected.push_back({.id = OUTPUT_GAIN_ID, .minimum = -24.0F, .maximum = 12.0F, .defaultValue = 0.0F});
    expected.push_back({.id = LISTEN_ID, .minimum = 0.0F, .maximum = 3.0F, .defaultValue = 0.0F});
    expected.push_back({.id = BYPASS_ID, .minimum = 0.0F, .maximum = 1.0F, .defaultValue = 0.0F});
    expected.push_back({
        .id = PHASE_ID,
        .minimum = 0.0F,
        .maximum = 1.0F,
        .defaultValue = 1.0F,
        .automatable = false,
        .versionHint = PHASE_PARAMETER_VERSION,
    });
    expected.push_back({
        .id = SLOPE_ID,
        .minimum = 0.0F,
        .maximum = 1.0F,
        .defaultValue = 0.0F,
        .automatable = false,
        .versionHint = PHASE_PARAMETER_VERSION,
    });
    for (const auto& switchId :
         {
             juce::String(DELTA_ID),
             juce::String(MONO_ID),
             bandSoloParameterId(0),
             bandSoloParameterId(1),
             bandSoloParameterId(2),
         })
    {
        expected.push_back({
            .id = switchId,
            .minimum = 0.0F,
            .maximum = 1.0F,
            .defaultValue = 0.0F,
            .versionHint = AUDITION_PARAMETER_VERSION,
        });
    }
    expected.push_back({
        .id = "crossover3",
        .minimum = 20.0F,
        .maximum = 20'000.0F,
        .defaultValue = 5000.0F,
        .versionHint = BAND_PARAMETER_VERSION,
    });
    for (const auto* trim : {"band4_mid", "band4_side"}) {
        expected.push_back({
            .id = trim,
            .minimum = -60.0F,
            .maximum = 12.0F,
            .defaultValue = 0.0F,
            .versionHint = BAND_PARAMETER_VERSION,
        });
    }
    expected.push_back({
        .id = "band4_width",
        .minimum = 0.0F,
        .maximum = 2.0F,
        .defaultValue = 1.0F,
        .versionHint = BAND_PARAMETER_VERSION,
    });
    expected.push_back({
        .id = "band4_solo",
        .minimum = 0.0F,
        .maximum = 1.0F,
        .defaultValue = 0.0F,
        .versionHint = BAND_PARAMETER_VERSION,
    });
    for (int band = 1; band <= 4; ++band) {
        for (const auto* suffix : {"_swap", "_invert_left", "_invert_right"}) {
            expected.push_back({
                .id = "band" + juce::String(band) + suffix,
                .minimum = 0.0F,
                .maximum = 1.0F,
                .defaultValue = 0.0F,
                .versionHint = 5,
            });
        }
    }
    return expected;
}

/// Returns the parameter with an id, failing the test when the layout lacks it.
juce::RangedAudioParameter& parameter(MSControlProcessor& processor, const juce::String& parameterId)
{
    auto* found = processor.getParameters().getParameter(parameterId);
    EXPECT_NE(found, nullptr) << parameterId;
    return *found;
}
}  // namespace

/// The ids, order, version hints, ranges, defaults, and automation flags are persistence and automation contracts.
TEST(Parameters, LayoutKeepsItsIdsOrderRangesAndDefaults)
{
    MSControlProcessor processor;
    const auto expected = expectedParameters();
    const auto& parameters = processor.getParameters().processor.getParameters();
    ASSERT_EQ(static_cast<std::size_t>(parameters.size()), expected.size());
    for (std::size_t index = 0; index < expected.size(); ++index) {
        const auto& contract = expected.at(index);
        SCOPED_TRACE(contract.id);
        const auto* ranged = dynamic_cast<const juce::RangedAudioParameter*>(parameters[static_cast<int>(index)]);
        ASSERT_NE(ranged, nullptr);
        EXPECT_NE(dynamic_cast<const FiniteParameter*>(ranged), nullptr);
        EXPECT_EQ(ranged->paramID, contract.id);
        EXPECT_EQ(ranged->getVersionHint(), contract.versionHint);
        EXPECT_EQ(ranged->isAutomatable(), contract.automatable);
        const auto& range = ranged->getNormalisableRange();
        EXPECT_FLOAT_EQ(range.start, contract.minimum);
        EXPECT_FLOAT_EQ(range.end, contract.maximum);
        const float tolerance
            = std::max(SNAPPING_TOLERANCE, std::abs(contract.defaultValue) * RELATIVE_SNAPPING_TOLERANCE);
        EXPECT_NEAR(range.convertFrom0to1(ranged->getDefaultValue()), contract.defaultValue, tolerance);
        EXPECT_NEAR(plainValue(*ranged), contract.defaultValue, tolerance);
    }
}

/// The host bypass is the Bypass parameter.
TEST(Parameters, BypassIsTheHostBypassParameter)
{
    MSControlProcessor processor;
    EXPECT_EQ(processor.getBypassParameter(), &parameter(processor, BYPASS_ID));
}

/// Choice parameters show their names and accept them case-insensitively or as their index.
TEST(Parameters, ChoicesShowAndAcceptTheirNames)
{
    MSControlProcessor processor;
    const auto& panLaw = parameter(processor, PAN_LAW_ID);
    EXPECT_EQ(panLaw.getText(0.0F, 32), "Transfer");
    EXPECT_EQ(panLaw.getText(1.0F, 32), "Balance");
    EXPECT_FLOAT_EQ(panLaw.getValueForText("balance"), 1.0F);
    const auto& listen = parameter(processor, LISTEN_ID);
    const juce::StringArray listenNames {"Stereo", "Mid", "Side", "Delta"};
    for (int choice = 0; choice < listenNames.size(); ++choice) {
        const auto normalized = listen.convertTo0to1(static_cast<float>(choice));
        EXPECT_EQ(listen.getText(normalized, 32), listenNames[choice]);
        EXPECT_FLOAT_EQ(listen.getValueForText(listenNames[choice].toUpperCase()), normalized);
        EXPECT_FLOAT_EQ(listen.getValueForText(juce::String(choice)), normalized);
    }
    const auto& bands = parameter(processor, BAND_COUNT_ID);
    // The band count names its choices by their bands, from two, and a name wins over the index it could also be.
    const juce::StringArray bandNames {"2", "3", "4"};
    for (int choice = 0; choice < bandNames.size(); ++choice) {
        const auto normalized = bands.convertTo0to1(static_cast<float>(choice));
        EXPECT_EQ(bands.getText(normalized, 32), bandNames[choice]);
        EXPECT_FLOAT_EQ(bands.getValueForText(bandNames[choice]), normalized);
    }
    EXPECT_FLOAT_EQ(bands.getDefaultValue(), bands.convertTo0to1(0.0F));
    const auto& phase = parameter(processor, PHASE_ID);
    EXPECT_EQ(phase.getText(0.0F, 32), "Linear");
    EXPECT_EQ(phase.getText(1.0F, 32), "Minimum");
    EXPECT_FLOAT_EQ(phase.getValueForText("linear"), 0.0F);
    const auto& slope = parameter(processor, SLOPE_ID);
    EXPECT_EQ(slope.getText(0.0F, 32), "24 dB/oct");
    EXPECT_EQ(slope.getText(1.0F, 32), "48 dB/oct");
}

/// Every parameter keeps its value when a host sends a non-finite value or text it cannot parse.
TEST(Parameters, NonFiniteValuesAndInvalidTextKeepTheCurrentValue)
{
    MSControlProcessor processor;
    for (auto* base : processor.getParameters().processor.getParameters()) {
        auto& ranged = dynamic_cast<juce::RangedAudioParameter&>(*base);
        SCOPED_TRACE(ranged.paramID);
        ranged.setValueNotifyingHost(0.75F);
        const auto before = ranged.getValue();
        ranged.setValue(std::numeric_limits<float>::quiet_NaN());
        EXPECT_FLOAT_EQ(ranged.getValue(), before);
        ranged.setValue(std::numeric_limits<float>::infinity());
        EXPECT_FLOAT_EQ(ranged.getValue(), before);
        EXPECT_FLOAT_EQ(ranged.getValueForText("not a value"), before);
        EXPECT_FLOAT_EQ(ranged.getValueForText("nan"), before);
    }
}

/// Gain text accepts "-inf" for Off and shows the lowest gain as "-inf dB".
TEST(Parameters, GainsTurnOffAtTheirLowestValue)
{
    MSControlProcessor processor;
    const auto& mid = parameter(processor, MID_ID);
    EXPECT_FLOAT_EQ(mid.getValueForText("-inf"), 0.0F);
    EXPECT_EQ(mid.getText(0.0F, 32), "-inf dB");
}
}  // namespace esgrove::ms_control::test
