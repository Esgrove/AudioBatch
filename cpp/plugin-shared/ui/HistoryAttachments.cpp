/// Implements local-only slider, button, and choice history using JUCE's parameter delivery and range conversions.
/// Host values update controls silently, so linked-control callbacks never interpret automation as user input.

#include "plugin-shared/ui/HistoryAttachments.h"

#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/RadioChoice.h"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <utility>

namespace esgrove::plugin_shared
{
namespace
{
/// Maximum parameter-name length used for local history descriptions.
constexpr int HISTORY_PARAMETER_NAME_LENGTH {128};

/// Copies JUCE SliderParameterAttachment's range adapter, including custom mappings and snapping.
void configureSliderRange(juce::Slider& slider, juce::RangedAudioParameter& parameter)
{
    slider.valueFromTextFunction = [&parameter](const juce::String& text) {
        return static_cast<double>(parameter.convertFrom0to1(parameter.getValueForText(text)));
    };
    slider.textFromValueFunction = [&parameter](const double value) {
        return parameter.getText(parameter.convertTo0to1(static_cast<float>(value)), 0);
    };
    slider.setDoubleClickReturnValue(true, static_cast<double>(parameter.convertFrom0to1(parameter.getDefaultValue())));
    auto range = parameter.getNormalisableRange();
    auto fromNormalised = [range](const double start, const double end, const double value) mutable {
        range.start = static_cast<float>(start);
        range.end = static_cast<float>(end);
        return static_cast<double>(range.convertFrom0to1(static_cast<float>(value)));
    };
    auto toNormalised = [range](const double start, const double end, const double value) mutable {
        range.start = static_cast<float>(start);
        range.end = static_cast<float>(end);
        return static_cast<double>(range.convertTo0to1(static_cast<float>(value)));
    };
    auto snap = [range](const double start, const double end, const double value) mutable {
        range.start = static_cast<float>(start);
        range.end = static_cast<float>(end);
        return static_cast<double>(range.snapToLegalValue(static_cast<float>(value)));
    };
    juce::NormalisableRange<double> sliderRange {
        static_cast<double>(range.start),
        static_cast<double>(range.end),
        std::move(fromNormalised),
        std::move(toNormalised),
        std::move(snap)
    };
    sliderRange.interval = static_cast<double>(range.interval);
    sliderRange.skew = static_cast<double>(range.skew);
    sliderRange.symmetricSkew = range.symmetricSkew;
    slider.setNormalisableRange(sliderRange);
}
}  // namespace

/// Initializes JUCE-compatible text, reset, and range behavior before installing the local-edit listener.
HistorySliderAttachment::HistorySliderAttachment(
    juce::AudioProcessorValueTreeState& parameters,
    const juce::String& parameterId,
    ControlSlider& control,
    ParameterHistory& localHistory
) :
    parameter(*parameters.getParameter(parameterId)),
    slider(control),
    id(parameterId),
    history(localHistory),
    attachment(parameter, [this](const float value) { setControlValue(value); }, nullptr)
{
    configureSliderRange(slider, parameter);
    attachment.sendInitialUpdate();
    slider.addListener(this);
}

/// Finishes a retained pointer gesture while callbacks still exist, then detaches before the control is destroyed.
HistorySliderAttachment::~HistorySliderAttachment()
{
    slider.endDrag();
    if (gestureActive) {
        sliderDragEnded(&slider);
    }
    slider.removeListener(this);
}

/// Updates the UI without running onValueChange, which may write linked parameters during an active drag.
void HistorySliderAttachment::setControlValue(const float value)
{
    const juce::ScopedValueSetter<bool> guard(ignoreCallbacks, true);
    slider.setValue(static_cast<double>(value), juce::dontSendNotification);
}

/// Opens the parameter gesture before local value notification and joins any explicit outer history command.
void HistorySliderAttachment::sliderDragStarted(juce::Slider* /*changed*/)
{
    if (ignoreCallbacks || gestureActive) {
        return;
    }
    gestureActive = true;
    gestureGeneration = history.generation();
    history.beginEdit(parameter.getName(HISTORY_PARAMETER_NAME_LENGTH));
    attachment.beginGesture();
}

/// Closes only this frame. Linked-control owners keep a nested frame open until their onDragEnd completes.
void HistorySliderAttachment::sliderDragEnded(juce::Slider* /*changed*/)
{
    if (!gestureActive) {
        return;
    }
    gestureActive = false;
    attachment.endGesture();
    if (gestureGeneration == history.generation()) {
        history.endEdit();
    }
}

/// Captures the old parameter before notifying the host. Ungrouped accessibility or value edits are complete gestures.
void HistorySliderAttachment::sliderValueChanged(juce::Slider* /*changed*/)
{
    if (ignoreCallbacks) {
        return;
    }
    if (gestureActive && gestureGeneration != history.generation()) {
        setControlValue(parameter.convertFrom0to1(parameter.getValue()));
        return;
    }
    const bool complete = !gestureActive;
    const auto generation = history.generation();
    if (complete) {
        history.beginEdit(parameter.getName(HISTORY_PARAMETER_NAME_LENGTH));
    }
    history.touch(id);
    const auto value = static_cast<float>(slider.getValue());
    if (complete) {
        attachment.beginGesture();
    }
    // A synchronous host listener may restore state from beginChangeGesture.
    if (generation == history.generation()) {
        attachment.setValueAsPartOfGesture(value);
    } else {
        setControlValue(parameter.convertFrom0to1(parameter.getValue()));
    }
    if (complete) {
        attachment.endGesture();
    }
    if (complete && generation == history.generation()) {
        history.endEdit();
    }
}

/// Installs a silent host-to-button binding and a listener for explicit local clicks.
HistoryButtonAttachment::HistoryButtonAttachment(
    juce::AudioProcessorValueTreeState& parameters,
    const juce::String& parameterId,
    juce::Button& control,
    ParameterHistory& localHistory
) :
    button(control),
    parameter(*parameters.getParameter(parameterId)),
    id(parameterId),
    history(localHistory),
    attachment(parameter, [this](const float value) { setControlValue(value); }, nullptr)
{
    attachment.sendInitialUpdate();
    button.addListener(this);
}

/// Removes the local listener before JUCE unregisters and cancels pending host updates.
HistoryButtonAttachment::~HistoryButtonAttachment()
{
    button.removeListener(this);
}

/// Reflects host automation without clicks, history commands, or editor callbacks.
void HistoryButtonAttachment::setControlValue(const float value)
{
    const juce::ScopedValueSetter<bool> guard(ignoreCallbacks, true);
    button.setToggleState(value >= 0.5F, juce::dontSendNotification);
}

/// Records only the parameter affected by a local click, before JUCE writes its new toggle value.
void HistoryButtonAttachment::buttonClicked(juce::Button* /*changed*/)
{
    if (ignoreCallbacks) {
        return;
    }
    const auto generation = history.generation();
    history.beginEdit(parameter.getName(HISTORY_PARAMETER_NAME_LENGTH));
    history.touch(id);
    const float value = button.getToggleState() ? 1.0F : 0.0F;
    attachment.beginGesture();
    if (generation == history.generation()) {
        attachment.setValueAsPartOfGesture(value);
    } else {
        setControlValue(parameter.convertFrom0to1(parameter.getValue()));
    }
    attachment.endGesture();
    if (generation == history.generation()) {
        history.endEdit();
    }
}

/// Installs a silent host-to-choice binding and the handler of explicit local selections.
HistoryChoiceAttachment::HistoryChoiceAttachment(
    juce::AudioProcessorValueTreeState& parameters,
    const juce::String& parameterId,
    RadioChoice& control,
    ParameterHistory& localHistory
) :
    choice(control),
    parameter(*parameters.getParameter(parameterId)),
    id(parameterId),
    history(localHistory),
    attachment(parameter, [this](const float value) { setControlValue(value); }, nullptr)
{
    attachment.sendInitialUpdate();
    choice.onChange = [this](const std::size_t index) { choiceChanged(index); };
}

/// Removes the local handler before JUCE unregisters and cancels pending host updates.
HistoryChoiceAttachment::~HistoryChoiceAttachment()
{
    choice.onChange = nullptr;
}

/// Records only the choice parameter, before writing the selected option as one complete host gesture.
void HistoryChoiceAttachment::choiceChanged(const std::size_t index)
{
    if (ignoreCallbacks) {
        return;
    }
    const auto generation = history.generation();
    history.beginEdit(parameter.getName(HISTORY_PARAMETER_NAME_LENGTH));
    history.touch(id);
    attachment.beginGesture();
    if (generation == history.generation()) {
        attachment.setValueAsPartOfGesture(static_cast<float>(index));
    } else {
        setControlValue(parameter.convertFrom0to1(parameter.getValue()));
    }
    attachment.endGesture();
    if (generation == history.generation()) {
        history.endEdit();
    }
}

/// Reflects host automation, restores, and history replays without recording them.
/// The parameter's choice index selects the option of the same index.
void HistoryChoiceAttachment::setControlValue(const float value)
{
    const juce::ScopedValueSetter<bool> guard(ignoreCallbacks, true);
    const auto lastOption = static_cast<long>(choice.optionCount()) - 1;
    choice.setSelectedIndex(
        static_cast<std::size_t>(std::clamp(std::lround(value), 0L, lastOption)), juce::dontSendNotification
    );
}
}  // namespace esgrove::plugin_shared
