/// Declares the parameter vocabulary that ImageControl and MS Control share:
/// FiniteParameter, the host parameter that rejects non-finite values and invalid text,
/// its factories for frequency, gain, pan, Width, Recover, boolean, and choice parameters,
/// the ranges, text formats, and conversions of those controls, and small parameter and editor-state helpers.
/// Both plugins use the same text grammar and display formats, so their controls read and edit the same way.

#pragma once

#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include <string_view>

#include <juce_audio_processors/juce_audio_processors.h>

#include <atomic>
#include <cstdint>
#include <functional>
#include <memory>
#include <optional>

namespace esgrove::plugin_shared
{
/// A nullable, non-owning reference whose owner must outlive every use of the engaged value.
///
/// std::optional cannot hold T& directly, so reference_wrapper stores a copyable, rebindable reference instead.
/// std::nullopt represents absence. When engaged, use value->get() to access the original object without copying it.
template<typename T>
using OptionalRef = std::optional<std::reference_wrapper<T>>;

/// Id of the phase mode parameter, which selects linear-phase or minimum-phase crossovers.
constexpr auto PHASE_ID {"phase"};
/// Id of the slope parameter, which selects the slope of the minimum-phase crossovers.
constexpr auto SLOPE_ID {"slope"};

/// Lowest frequency a frequency parameter can be set to, in Hz.
constexpr float MIN_FREQUENCY {20.0F};
/// Highest frequency a frequency parameter can be set to, in Hz.
constexpr float MAX_FREQUENCY {20'000.0F};
/// Ratio between the upper and lower frequency bounds on a logarithmic frequency axis.
constexpr double LOG_FREQUENCY_RATIO {static_cast<double>(MAX_FREQUENCY) / static_cast<double>(MIN_FREQUENCY)};
/// Hz in one kHz, for formatting frequencies.
constexpr float HERTZ_PER_KILOHERTZ {1000.0F};

/// Lowest Mid or Side gain in dB, which turns the signal off. The text "-inf" selects it.
constexpr float GAIN_OFF_DB {-60.0F};
/// Step of the gain parameters in dB.
constexpr float GAIN_STEP_DB {0.01F};
/// Pan parameter value that moves a signal fully into the right channel, in percent.
/// The negative of it moves the signal fully into the left channel, and 0 is the centre.
constexpr float PAN_MAX_PERCENT {100.0F};
/// Step of the pan parameters, in percent.
constexpr float PAN_STEP_PERCENT {1.0F};
/// Highest independent side multiplier, which doubles the trimmed side at its maximum.
constexpr float WIDTH_MAX {2.0F};
/// Step of the independent linear side multiplier.
constexpr float WIDTH_STEP {0.01F};
/// Percentage points corresponding to a unity amplitude multiplier, independent of any parameter's upper limit.
constexpr float PERCENT_PER_UNIT {100.0F};
/// Highest recovery amount in host-facing percent, doubling the removed Side waveform in the quadrature path.
constexpr float RECOVER_MAX_PERCENT {200.0F};
/// Highest linear recovery multiplier supplied to the DSP.
constexpr float RECOVER_MAX {RECOVER_MAX_PERCENT / PERCENT_PER_UNIT};
/// Step of the host-facing recovery amount, in percent.
constexpr float RECOVER_STEP_PERCENT {1.0F};

/// Shortest correlation-trend time constant, also the shortest correlation range window, in seconds.
constexpr double MIN_PERSISTENCE_SECONDS {0.05};
/// Longest correlation-trend time constant, also the longest correlation range window, in seconds.
constexpr double MAX_PERSISTENCE_SECONDS {3.0};
/// Default correlation-trend time constant, also the default correlation range window, in seconds.
constexpr double DEFAULT_PERSISTENCE_SECONDS {0.3};

/// Text grammar and host metadata of a finite parameter.
enum class ParameterKind : std::uint8_t { frequency, gain, pan, width, recovery, boolean, choice };

/// Parameter boundary that rejects invalid host values and preserves the current value on invalid text.
/// The raw value read by APVTS always comes from this finite atomic, including after a rejected notification.
/// Boolean and choice parameters store whole values, so hosts and APVTS never see a value between two steps.
class FiniteParameter final : public juce::RangedAudioParameter
{
public:
    FiniteParameter(
        const juce::ParameterID& parameterId,
        const juce::String& parameterName,
        juce::NormalisableRange<float> range,
        float defaultValue,
        const juce::AudioParameterFloatAttributes& attributes,
        ParameterKind parameterKind,
        juce::StringArray choiceNames = {}
    );

    [[nodiscard]] const juce::NormalisableRange<float>& getNormalisableRange() const override;
    [[nodiscard]] juce::String getText(float normalized, int length) const override;
    [[nodiscard]] bool isBoolean() const override;
    [[nodiscard]] bool isDiscrete() const override;
    [[nodiscard]] int getNumSteps() const override;
    [[nodiscard]] float getDefaultValue() const override;
    [[nodiscard]] float getValue() const override;
    [[nodiscard]] float getValueForText(const juce::String& text) const override;
    void setValue(float normalized) override;

private:
    /// Names of the choices of a choice parameter, from the value 0 upwards. Empty for other kinds.
    juce::StringArray choices;
    /// Range shared by host normalization and attachments.
    juce::NormalisableRange<float> valueRange;
    /// Unit-specific formatting without a permissive default parser.
    std::function<juce::String(float, int)> formatter;
    /// Finite plain value read by the host and APVTS.
    std::atomic<float> value;
    /// Selects units and boolean metadata.
    ParameterKind kind;
    /// Declared default independent of current edits.
    float initialValue;
};

[[nodiscard]] juce::NormalisableRange<float> frequencyRange();
[[nodiscard]] juce::NormalisableRange<float> gainRange(float minDecibels, float maxDecibels);
[[nodiscard]] juce::NormalisableRange<float> panRange();

[[nodiscard]] std::unique_ptr<FiniteParameter> makeBooleanParameter(
    const juce::String& parameterId,
    const juce::String& name,
    int version
);
[[nodiscard]] std::unique_ptr<FiniteParameter> makeChoiceParameter(
    const juce::String& parameterId,
    const juce::String& name,
    const juce::StringArray& choiceNames,
    int defaultIndex,
    int version,
    bool automatable
);
[[nodiscard]] std::unique_ptr<FiniteParameter> makeFrequencyParameter(
    const juce::String& parameterId,
    const juce::String& name,
    float defaultFrequency,
    int version
);
[[nodiscard]] std::unique_ptr<FiniteParameter> makeGainParameter(
    const juce::String& parameterId,
    const juce::String& name,
    float minDecibels,
    float maxDecibels,
    int version
);
[[nodiscard]] std::unique_ptr<FiniteParameter> makePanParameter(
    const juce::String& parameterId,
    const juce::String& name,
    int version
);
[[nodiscard]] std::unique_ptr<FiniteParameter> makePhaseParameter(PhaseMode defaultMode, int version);
[[nodiscard]] std::unique_ptr<FiniteParameter> makeRecoverParameter(
    const juce::String& parameterId,
    const juce::String& name,
    int version
);
[[nodiscard]] std::unique_ptr<FiniteParameter> makeSlopeParameter(int version);
[[nodiscard]] std::unique_ptr<FiniteParameter> makeWidthParameter(
    const juce::String& parameterId,
    const juce::String& name,
    int version
);

[[nodiscard]] CrossoverSlope crossoverSlopeFromValue(float value);
[[nodiscard]] PhaseMode phaseModeFromValue(float value);

[[nodiscard]] juce::String formatFrequency(float frequency);
[[nodiscard]] juce::String formatPan(float percent);
[[nodiscard]] std::optional<double> parseFiniteDouble(std::string_view token, bool allowLeadingPlus = false);
[[nodiscard]] std::optional<float> parseFiniteFloat(std::string_view token, bool allowLeadingPlus = false);
[[nodiscard]] bool booleanSetting(const juce::ValueTree& editorState, const char* property);

[[nodiscard]] float gainFromDecibels(float decibels, float minusInfinityDecibels);
[[nodiscard]] float panFromPercent(float percent);
[[nodiscard]] float panPercentFromText(const juce::String& text);
[[nodiscard]] float plainValue(const juce::RangedAudioParameter& parameter);

void setParameterInGesture(juce::RangedAudioParameter& parameter, float value);
}  // namespace esgrove::plugin_shared
