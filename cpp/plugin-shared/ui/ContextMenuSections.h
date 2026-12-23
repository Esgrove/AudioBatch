/// Declares the context menu sections of the controls and meters that both plugins share,
/// so an element offers the same items in either editor:
/// ControlSlider, a parameter button, the peak meters with their scale, and the correlation meter.
/// An editor registers each section with its ContextMenuRouter.
/// A section refers to its controls, so each one lives as long as the element it is registered for.
/// A disabled control gets no item that changes it.

#pragma once

#include "plugin-shared/ui/ContextMenu.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/CorrelationMeter.h"
#include "plugin-shared/ui/PeakMeter.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <functional>
#include <optional>
#include <vector>

namespace esgrove::plugin_shared
{
/// The peak meters that one menu resets together.
using PeakMeterGroup = std::vector<std::reference_wrapper<PeakMeter>>;

[[nodiscard]] ContextMenuSection sliderMenuSection(ControlSlider& slider, const juce::RangedAudioParameter& parameter);
[[nodiscard]] ContextMenuSection parameterButtonMenuSection(
    juce::Button& button,
    const juce::RangedAudioParameter& parameter
);
[[nodiscard]] ContextMenuSection peakMeterMenuSection(PeakMeterGroup meters);
[[nodiscard]] ContextMenuSection correlationMeterMenuSection(
    const CorrelationMeter& meter,
    std::optional<juce::String> smoothNumbersProperty = std::nullopt
);
}  // namespace esgrove::plugin_shared
