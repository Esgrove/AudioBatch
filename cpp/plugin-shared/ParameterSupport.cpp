/// Implements FiniteParameter, its strict locale-independent text grammar and display formats,
/// the parameter factories, and the gain and pan conversions that ImageControl and MS Control share.

#include "plugin-shared/ParameterSupport.h"

#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include <string_view>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstddef>
#include <limits>
#include <locale>
#include <memory>
#include <optional>
#include <sstream>
#include <string>
#include <utility>

namespace esgrove::plugin_shared
{
namespace
{
/// Frequencies in kHz below this are shown with two decimals, and higher ones with one.
constexpr float TWO_DECIMALS_BELOW_KILOHERTZ {10.0F};
/// Tenths of a dB in one dB, for showing gains with one decimal.
constexpr float TENTHS_PER_DECIBEL {10.0F};

/// Accepts only strict ASCII decimal floating-point tokens, rejecting whitespace, hex floats, NaN/Inf, and suffixes.
bool isDecimalFloatToken(const std::string_view token, const bool allowLeadingPlus) noexcept
{
    if (token.empty()) {
        return false;
    }
    std::size_t index = 0;
    if (token[index] == '-' || (allowLeadingPlus && token[index] == '+')) {
        ++index;
    }
    bool hasDigits = false;
    while (index < token.size() && token[index] >= '0' && token[index] <= '9') {
        hasDigits = true;
        ++index;
    }
    if (index < token.size() && token[index] == '.') {
        ++index;
        while (index < token.size() && token[index] >= '0' && token[index] <= '9') {
            hasDigits = true;
            ++index;
        }
    }
    if (!hasDigits) {
        return false;
    }
    if (index < token.size() && (token[index] == 'e' || token[index] == 'E')) {
        ++index;
        if (index < token.size() && (token[index] == '+' || token[index] == '-')) {
            ++index;
        }
        bool hasExponentDigits = false;
        while (index < token.size() && token[index] >= '0' && token[index] <= '9') {
            hasExponentDigits = true;
            ++index;
        }
        if (!hasExponentDigits) {
            return false;
        }
    }
    return index == token.size();
}

/// Parses a whole finite numeric token, rejecting empty input, trailing junk, and overflow.
std::optional<float> finiteNumber(const juce::String& text)
{
    const auto token = text.trim().toStdString();
    return parseFiniteFloat(token, true);
}

/// Parses an optional pan side or percent suffix without accepting trailing junk.
std::optional<float> panValueFromText(juce::String token)
{
    if (token == "c") {
        return 0.0F;
    }
    if (token.endsWithChar('l') || token.endsWithChar('r')) {
        const bool left = token.endsWithChar('l');
        const auto value = finiteNumber(token.dropLastCharacters(1));
        if (!value) {
            return std::nullopt;
        }
        return left ? -std::abs(*value) : std::abs(*value);
    }
    if (token.endsWithChar('%')) {
        token = token.dropLastCharacters(1);
    }
    return finiteNumber(token);
}

/// Parses independent Width and Recover amounts, with percent units and an explicit recovery Off value.
std::optional<float> widthRecoveryValueFromText(juce::String token, const ParameterKind kind)
{
    if (kind == ParameterKind::recovery && token == "off") {
        return 0.0F;
    }
    float multiplier = 1.0F;
    if (token.endsWithChar('%')) {
        token = token.dropLastCharacters(1);
        if (kind == ParameterKind::width) {
            multiplier = 1.0F / PERCENT_PER_UNIT;
        }
    }
    const auto value = finiteNumber(token);
    if (!value || !std::isfinite(*value * multiplier)) {
        return std::nullopt;
    }
    return *value * multiplier;
}

/// Parses a choice by its name, ignoring case, or by its whole index, rejecting anything else.
std::optional<float> choiceValueFromText(const juce::String& token, const juce::StringArray& choices)
{
    for (int index = 0; index < choices.size(); ++index) {
        if (token == choices[index].toLowerCase()) {
            return static_cast<float>(index);
        }
    }
    const auto value = finiteNumber(token);
    if (!value || *value < 0.0F || *value > static_cast<float>(choices.size() - 1)
        || !juce::exactlyEqual(*value, std::round(*value)))
    {
        return std::nullopt;
    }
    return value;
}

/// Parses the supported units and pan notation without letting invalid text become a zero value.
std::optional<float> parameterValueFromText(const juce::String& text, const ParameterKind kind)
{
    auto token = text.trim().toLowerCase();
    float multiplier = 1.0F;
    if (kind == ParameterKind::frequency) {
        if (token.endsWith("khz")) {
            multiplier = HERTZ_PER_KILOHERTZ;
            token = token.dropLastCharacters(3);
        } else if (token.endsWith("hz")) {
            token = token.dropLastCharacters(2);
        }
    } else if (kind == ParameterKind::gain) {
        if (token.endsWith("db")) {
            token = token.dropLastCharacters(2).trim();
        }
        if (token == "-inf" || token == "-infinity") {
            return GAIN_OFF_DB;
        }
    } else if (kind == ParameterKind::pan) {
        return panValueFromText(token);
    } else if (kind == ParameterKind::width || kind == ParameterKind::recovery) {
        return widthRecoveryValueFromText(token, kind);
    } else {
        if (token == "on" || token == "true") {
            return 1.0F;
        }
        if (token == "off" || token == "false") {
            return 0.0F;
        }
    }
    const auto value = finiteNumber(token);
    if (!value || !std::isfinite(*value * multiplier)) {
        return std::nullopt;
    }
    return *value * multiplier;
}

/// Formats a frequency parameter value for the host.
juce::String formatFrequencyValue(const float frequency, const int /*maximumLength*/)
{
    return formatFrequency(frequency);
}

/// Formats a gain, showing the Off value at the bottom of the Mid and Side range as off.
juce::String formatGainValue(const float decibels, const int /*maximumLength*/)
{
    if (decibels <= GAIN_OFF_DB) {
        return "-inf dB";
    }
    // Rounding to the shown tenth and adding zero turns a negative zero into a positive one,
    // so a gain a hair below 0 dB on the parameter grid shows as 0.0 dB, not -0.0 dB.
    const float shown = std::round(decibels * TENTHS_PER_DECIBEL) / TENTHS_PER_DECIBEL + 0.0F;
    return juce::String(shown, 1) + " dB";
}

/// Formats a pan parameter value for the host.
juce::String formatPanValue(const float percent, const int /*maximumLength*/)
{
    return formatPan(percent);
}

/// Formats Width as the independent linear multiplier, preserving its hundredth-step precision.
juce::String formatWidthValue(const float width, const int /*maximumLength*/)
{
    return {width, 2};
}

/// Formats recovery as a whole percentage with an adjacent percent sign, including its zero default.
juce::String formatRecoveryValue(const float percent, const int /*maximumLength*/)
{
    return juce::String(juce::roundToInt(percent)) + "%";
}
}  // namespace

/// Keeps the public ids, version hints, ranges, and display attributes of the host parameter.
/// A choice parameter also keeps the names of its choices, which its text and value strings use.
FiniteParameter::FiniteParameter(
    const juce::ParameterID& parameterId,
    const juce::String& parameterName,
    juce::NormalisableRange<float> range,
    const float defaultValue,
    const juce::AudioParameterFloatAttributes& attributes,
    const ParameterKind parameterKind,
    juce::StringArray choiceNames
) :
    juce::RangedAudioParameter(parameterId, parameterName, attributes.getAudioProcessorParameterWithIDAttributes()),
    choices(std::move(choiceNames)),
    valueRange(std::move(range)),
    formatter(attributes.getStringFromValueFunction()),
    value(defaultValue),
    kind(parameterKind),
    initialValue(defaultValue)
{}

/// Exposes the original range for attachments and host normalization.
const juce::NormalisableRange<float>& FiniteParameter::getNormalisableRange() const
{
    return valueRange;
}

/// Formats a finite host value using the control's units, or the name of a choice.
juce::String FiniteParameter::getText(const float normalized, const int length) const
{
    const auto plain = std::isfinite(normalized) ? convertFrom0to1(normalized) : value.load(std::memory_order_relaxed);
    if (isBoolean()) {
        return plain >= 0.5F ? "On" : "Off";
    }
    if (kind == ParameterKind::choice) {
        return choices[std::clamp(juce::roundToInt(plain), 0, choices.size() - 1)];
    }
    return formatter ? formatter(plain, length) : juce::String(plain, 2);
}

/// Reports boolean host metadata without exposing an unsafe bool conversion of NaN.
bool FiniteParameter::isBoolean() const
{
    return kind == ParameterKind::boolean;
}

/// Boolean and choice parameters are discrete. Continuous controls preserve their original host metadata.
bool FiniteParameter::isDiscrete() const
{
    return isBoolean() || kind == ParameterKind::choice;
}

/// Boolean parameters have exactly two host steps, and choice parameters one per choice.
int FiniteParameter::getNumSteps() const
{
    if (kind == ParameterKind::choice) {
        return choices.size();
    }
    return isBoolean() ? 2 : getDefaultNumParameterSteps();
}

/// Keeps the default independent of the current parameter state.
float FiniteParameter::getDefaultValue() const
{
    return convertTo0to1(initialValue);
}

/// Returns the finite value normalized for the host and APVTS.
float FiniteParameter::getValue() const
{
    return convertTo0to1(value.load(std::memory_order_relaxed));
}

/// Returns the current normalized value on rejection, so text edits do not jump to zero.
float FiniteParameter::getValueForText(const juce::String& text) const
{
    const auto plain = kind == ParameterKind::choice ? choiceValueFromText(text.trim().toLowerCase(), choices)
                                                     : parameterValueFromText(text, kind);
    return plain ? convertTo0to1(*plain) : getValue();
}

/// Non-finite automation is ignored before range conversion can assert or poison DSP state.
/// Boolean values snap to off or on, and choices to the nearest whole choice.
void FiniteParameter::setValue(const float normalized)
{
    if (!std::isfinite(normalized)) {
        return;
    }
    const auto plain = convertFrom0to1(std::clamp(normalized, 0.0F, 1.0F));
    if (isBoolean()) {
        value.store(plain >= 0.5F ? 1.0F : 0.0F, std::memory_order_relaxed);
    } else if (kind == ParameterKind::choice) {
        value.store(std::round(plain), std::memory_order_relaxed);
    } else {
        value.store(plain, std::memory_order_relaxed);
    }
}

/// Returns the range of the frequency parameters: a logarithmically skewed range from MIN_FREQUENCY to MAX_FREQUENCY.
juce::NormalisableRange<float> frequencyRange()
{
    juce::NormalisableRange<float> range(MIN_FREQUENCY, MAX_FREQUENCY);
    range.setSkewForCentre(std::sqrt(MIN_FREQUENCY * MAX_FREQUENCY));
    return range;
}

/// Returns the range of a gain parameter in dB, in steps of a hundredth of a dB.
juce::NormalisableRange<float> gainRange(const float minDecibels, const float maxDecibels)
{
    return {minDecibels, maxDecibels, GAIN_STEP_DB};
}

/// Returns the range of the pan parameters: -100 to 100 percent in whole steps, so the centre is exactly 0.
juce::NormalisableRange<float> panRange()
{
    return {-PAN_MAX_PERCENT, PAN_MAX_PERCENT, PAN_STEP_PERCENT};
}

/// Creates an Off and On parameter that defaults to Off.
std::unique_ptr<FiniteParameter> makeBooleanParameter(
    const juce::String& parameterId,
    const juce::String& name,
    const int version
)
{
    return std::make_unique<FiniteParameter>(
        juce::ParameterID {parameterId, version},
        name,
        juce::NormalisableRange<float>(0.0F, 1.0F, 1.0F),
        0.0F,
        juce::AudioParameterFloatAttributes(),
        ParameterKind::boolean
    );
}

/// Creates a parameter that selects one of the named choices, stored as the whole index of the choice.
/// A choice that switches the topology or the law of the processing is not automatable, so hosts never ramp it.
std::unique_ptr<FiniteParameter> makeChoiceParameter(
    const juce::String& parameterId,
    const juce::String& name,
    const juce::StringArray& choiceNames,
    const int defaultIndex,
    const int version,
    const bool automatable
)
{
    return std::make_unique<FiniteParameter>(
        juce::ParameterID {parameterId, version},
        name,
        juce::NormalisableRange<float>(0.0F, static_cast<float>(choiceNames.size() - 1), 1.0F),
        static_cast<float>(defaultIndex),
        juce::AudioParameterFloatAttributes().withAutomatable(automatable),
        ParameterKind::choice,
        choiceNames
    );
}

/// Creates the phase mode parameter, Linear or Minimum, with a default that keeps older projects sounding the same.
/// Changing the mode changes the latency, so hosts never automate it.
std::unique_ptr<FiniteParameter> makePhaseParameter(const PhaseMode defaultMode, const int version)
{
    return makeChoiceParameter(PHASE_ID, "Phase", {"Linear", "Minimum"}, static_cast<int>(defaultMode), version, false);
}

/// Creates the slope parameter of the minimum-phase crossovers, 24 or 48 dB per octave, defaulting to 24.
/// Changing it switches the filter topology, so hosts never automate it.
std::unique_ptr<FiniteParameter> makeSlopeParameter(const int version)
{
    return makeChoiceParameter(
        SLOPE_ID, "Slope", {"24 dB/oct", "48 dB/oct"}, static_cast<int>(CrossoverSlope::decibels24), version, false
    );
}

/// Returns the phase mode of a raw phase parameter value, rounding to the nearest choice.
PhaseMode phaseModeFromValue(const float value)
{
    return value >= 0.5F ? PhaseMode::minimum : PhaseMode::linear;
}

/// Returns the crossover slope of a raw slope parameter value, rounding to the nearest choice.
CrossoverSlope crossoverSlopeFromValue(const float value)
{
    return value >= 0.5F ? CrossoverSlope::decibels48 : CrossoverSlope::decibels24;
}

/// Creates a frequency parameter in Hz on the logarithmic frequency range.
std::unique_ptr<FiniteParameter> makeFrequencyParameter(
    const juce::String& parameterId,
    const juce::String& name,
    const float defaultFrequency,
    const int version
)
{
    return std::make_unique<FiniteParameter>(
        juce::ParameterID {parameterId, version},
        name,
        frequencyRange(),
        defaultFrequency,
        juce::AudioParameterFloatAttributes().withLabel("Hz").withStringFromValueFunction(formatFrequencyValue),
        ParameterKind::frequency
    );
}

/// Creates a gain parameter in dB with a 0 dB default and the given host version hint.
std::unique_ptr<FiniteParameter> makeGainParameter(
    const juce::String& parameterId,
    const juce::String& name,
    const float minDecibels,
    const float maxDecibels,
    const int version
)
{
    return std::make_unique<FiniteParameter>(
        juce::ParameterID {parameterId, version},
        name,
        gainRange(minDecibels, maxDecibels),
        0.0F,
        juce::AudioParameterFloatAttributes().withLabel("dB").withStringFromValueFunction(formatGainValue),
        ParameterKind::gain
    );
}

/// Creates a pan parameter in percent, centred by default.
std::unique_ptr<FiniteParameter> makePanParameter(
    const juce::String& parameterId,
    const juce::String& name,
    const int version
)
{
    return std::make_unique<FiniteParameter>(
        juce::ParameterID {parameterId, version},
        name,
        panRange(),
        0.0F,
        juce::AudioParameterFloatAttributes().withStringFromValueFunction(formatPanValue),
        ParameterKind::pan
    );
}

/// Creates a recovery parameter from 0% to RECOVER_MAX_PERCENT in whole percent, off by default.
std::unique_ptr<FiniteParameter> makeRecoverParameter(
    const juce::String& parameterId,
    const juce::String& name,
    const int version
)
{
    return std::make_unique<FiniteParameter>(
        juce::ParameterID {parameterId, version},
        name,
        juce::NormalisableRange<float>(0.0F, RECOVER_MAX_PERCENT, RECOVER_STEP_PERCENT),
        0.0F,
        juce::AudioParameterFloatAttributes().withLabel("%").withStringFromValueFunction(formatRecoveryValue),
        ParameterKind::recovery
    );
}

/// Creates an independent Width multiplier from 0 to WIDTH_MAX, unchanged at its default of 1.
std::unique_ptr<FiniteParameter> makeWidthParameter(
    const juce::String& parameterId,
    const juce::String& name,
    const int version
)
{
    return std::make_unique<FiniteParameter>(
        juce::ParameterID {parameterId, version},
        name,
        juce::NormalisableRange<float>(0.0F, WIDTH_MAX, WIDTH_STEP),
        1.0F,
        juce::AudioParameterFloatAttributes().withStringFromValueFunction(formatWidthValue),
        ParameterKind::width
    );
}

/// Formats a frequency in Hz below 1 kHz and in kHz above, with two decimals below 10 kHz and one above.
juce::String formatFrequency(const float frequency)
{
    // Comparing the rounded value keeps a frequency just below 1 kHz from showing as 1000 Hz.
    if (static_cast<float>(juce::roundToInt(frequency)) < HERTZ_PER_KILOHERTZ) {
        return juce::String(juce::roundToInt(frequency)) + " Hz";
    }
    const float kilohertz = frequency / HERTZ_PER_KILOHERTZ;
    return juce::String(kilohertz, kilohertz < TWO_DECIMALS_BELOW_KILOHERTZ ? 2 : 1) + " kHz";
}

/// Formats a pan in percent as `C` at the centre, and otherwise as the rounded percent and the side,
/// such as `35L` or `100R`.
juce::String formatPan(const float percent)
{
    const int rounded = juce::roundToInt(percent);
    if (rounded == 0) {
        return "C";
    }
    return juce::String(std::abs(rounded)) + (rounded < 0 ? "L" : "R");
}

/// Parses a strict locale-independent decimal token into a finite double without requiring macOS 26 libc++ symbols.
std::optional<double> parseFiniteDouble(const std::string_view token, const bool allowLeadingPlus)
{
    if (!isDecimalFloatToken(token, allowLeadingPlus)) {
        return std::nullopt;
    }
    const auto normalized = !token.empty() && token.front() == '+' ? token.substr(1) : token;
    std::istringstream stream {std::string(normalized)};
    stream.imbue(std::locale::classic());
    double result = 0.0;
    if (!(stream >> result) || stream.peek() != std::char_traits<char>::eof() || !std::isfinite(result)) {
        return std::nullopt;
    }
    return result;
}

/// Parses a strict locale-independent decimal token into a finite float without requiring macOS 26 libc++ symbols.
std::optional<float> parseFiniteFloat(const std::string_view token, const bool allowLeadingPlus)
{
    if (!isDecimalFloatToken(token, allowLeadingPlus)) {
        return std::nullopt;
    }
    const auto normalized = !token.empty() && token.front() == '+' ? token.substr(1) : token;
    std::istringstream stream {std::string(normalized)};
    stream.imbue(std::locale::classic());
    float result = 0.0F;
    if (!(stream >> result) || stream.peek() != std::char_traits<char>::eof() || !std::isfinite(result)) {
        return std::nullopt;
    }
    return result;
}

/// Returns a boolean editor setting, false when the property is missing.
/// Reads the live editor state, so it runs on the message thread.
bool booleanSetting(const juce::ValueTree& editorState, const char* property)
{
    return static_cast<bool>(editorState.getProperty(property));
}

/// Converts a gain in dB to linear, treating values within half a parameter step of 0 dB as exactly unity.
/// The parameter grid starts at the bottom of the range, so its 0 dB step comes back with a rounding error,
/// and an exact unity gain is what lets the plugins pass the input through bit for bit.
float gainFromDecibels(const float decibels, const float minusInfinityDecibels)
{
    if (!std::isfinite(decibels) || std::abs(decibels) < GAIN_STEP_DB * 0.5F) {
        return 1.0F;
    }
    return juce::Decibels::decibelsToGain(decibels, minusInfinityDecibels);
}

/// Converts a pan in percent to the pan the DSP applies, from -1 for fully left to 1 for fully right.
/// Values within half a parameter step of the centre are exactly 0,
/// which lets the plugins pass the input through bit for bit.
float panFromPercent(const float percent)
{
    if (!std::isfinite(percent) || std::abs(percent) < PAN_STEP_PERCENT * 0.5F) {
        return 0.0F;
    }
    return std::clamp(percent / PAN_MAX_PERCENT, -1.0F, 1.0F);
}

/// Parses a pan typed by the user into percent:
/// `C` is the centre, a number followed by `L` or `R` is that far to the left or right,
/// and a plain number is a signed percent, negative to the left.
/// Invalid text returns NaN for callers to reject. The parameter parser preserves the previous value instead.
float panPercentFromText(const juce::String& text)
{
    const auto percent = parameterValueFromText(text, ParameterKind::pan);
    return percent ? std::clamp(*percent, -PAN_MAX_PERCENT, PAN_MAX_PERCENT) : std::numeric_limits<float>::quiet_NaN();
}

/// Returns the plain value of a parameter, such as a frequency in Hz or a gain in dB.
float plainValue(const juce::RangedAudioParameter& parameter)
{
    return parameter.convertFrom0to1(parameter.getValue());
}

/// Sets a parameter to a plain value in a host change gesture of its own.
void setParameterInGesture(juce::RangedAudioParameter& parameter, const float value)
{
    if (!std::isfinite(value)) {
        return;
    }
    parameter.beginChangeGesture();
    parameter.setValueNotifyingHost(parameter.convertTo0to1(value));
    parameter.endChangeGesture();
}
}  // namespace esgrove::plugin_shared
