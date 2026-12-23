/// Declares explicit local-history attachments for the sliders,
/// processing toggles, and radio choices of the plugins' editors.
/// JUCE ParameterAttachment delivers host updates without recording them or running local editing callbacks.

#pragma once

#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/RadioChoice.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <cstddef>
#include <cstdint>

namespace esgrove::plugin_shared
{
class ParameterHistory;
}  // namespace esgrove::plugin_shared

namespace esgrove::plugin_shared
{
/// Binds a slider to a parameter and records only local gestures, touching the parameter before each local write.
/// The APVTS, slider, and processor-owned history must outlive this attachment.
class HistorySliderAttachment final : private juce::Slider::Listener
{
public:
    HistorySliderAttachment(
        juce::AudioProcessorValueTreeState& parameters,
        const juce::String& parameterId,
        ControlSlider& control,
        ParameterHistory& history
    );

    ~HistorySliderAttachment() override;

    HistorySliderAttachment(const HistorySliderAttachment&) = delete;
    HistorySliderAttachment(HistorySliderAttachment&&) = delete;
    HistorySliderAttachment& operator=(const HistorySliderAttachment&) = delete;
    HistorySliderAttachment& operator=(HistorySliderAttachment&&) = delete;

private:
    void setControlValue(float value);

    void sliderDragEnded(juce::Slider* changed) override;
    void sliderDragStarted(juce::Slider* changed) override;
    void sliderValueChanged(juce::Slider* changed) override;

    /// Processor-owned parameter, which outlives the attachment and control.
    juce::RangedAudioParameter& parameter;
    /// Control owned by the editor or band strip, destroyed after this attachment.
    ControlSlider& slider;
    /// Stable parameter identity used for explicit pre-write capture.
    juce::String id;
    /// Processor-owned history, which outlives this attachment.
    ParameterHistory& history;
    /// JUCE handles only parameter delivery and balanced host notification, with no UndoManager.
    juce::ParameterAttachment attachment;
    /// Host-state generation when the current local gesture started.
    std::uint64_t gestureGeneration {0};
    /// Prevents parameter-originated UI synchronization from becoming a local edit.
    bool ignoreCallbacks {false};
    /// Whether this attachment has an open host gesture and a matching local history frame.
    bool gestureActive {false};
};

/// Binds a processing toggle to its parameter, recording each local click as one complete transaction.
/// The APVTS, button, and processor-owned history must outlive this attachment.
class HistoryButtonAttachment final : private juce::Button::Listener
{
public:
    HistoryButtonAttachment(
        juce::AudioProcessorValueTreeState& parameters,
        const juce::String& parameterId,
        juce::Button& control,
        ParameterHistory& history
    );

    ~HistoryButtonAttachment() override;

    HistoryButtonAttachment(const HistoryButtonAttachment&) = delete;
    HistoryButtonAttachment(HistoryButtonAttachment&&) = delete;
    HistoryButtonAttachment& operator=(const HistoryButtonAttachment&) = delete;
    HistoryButtonAttachment& operator=(HistoryButtonAttachment&&) = delete;

private:
    void setControlValue(float value);

    void buttonClicked(juce::Button* changed) override;

    /// Editor-owned button, which outlives this attachment.
    juce::Button& button;
    /// Processor-owned parameter, which outlives this attachment.
    juce::RangedAudioParameter& parameter;
    /// Stable parameter identity used for explicit pre-write capture.
    juce::String id;
    /// Processor-owned history, which outlives this attachment.
    ParameterHistory& history;
    /// Message-thread delivery of host values without any history listener.
    juce::ParameterAttachment attachment;
    /// Rejects callbacks caused by synchronizing a host value to the control.
    bool ignoreCallbacks {false};
};

/// Binds a radio choice to a choice parameter, recording each local selection as one complete transaction.
/// The APVTS, radio choice, and processor-owned history must outlive this attachment.
class HistoryChoiceAttachment final
{
public:
    HistoryChoiceAttachment(
        juce::AudioProcessorValueTreeState& parameters,
        const juce::String& parameterId,
        RadioChoice& control,
        ParameterHistory& history
    );

    ~HistoryChoiceAttachment();

    HistoryChoiceAttachment(const HistoryChoiceAttachment&) = delete;
    HistoryChoiceAttachment(HistoryChoiceAttachment&&) = delete;
    HistoryChoiceAttachment& operator=(const HistoryChoiceAttachment&) = delete;
    HistoryChoiceAttachment& operator=(HistoryChoiceAttachment&&) = delete;

private:
    void choiceChanged(std::size_t index);
    void setControlValue(float value);

    /// Editor-owned radio choice, which outlives this attachment.
    RadioChoice& choice;
    /// Processor-owned parameter, which outlives this attachment.
    juce::RangedAudioParameter& parameter;
    /// Stable parameter identity used for explicit pre-write capture.
    juce::String id;
    /// Processor-owned history, which outlives this attachment.
    ParameterHistory& history;
    /// Message-thread delivery of host values without any history listener.
    juce::ParameterAttachment attachment;
    /// Rejects callbacks caused by synchronizing a host value to the control.
    bool ignoreCallbacks {false};
};
}  // namespace esgrove::plugin_shared
