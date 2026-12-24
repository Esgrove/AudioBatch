/// Declares the readout that both plugins paint over their plots, such as the frame rate.

#pragma once

#include <juce_graphics/juce_graphics.h>

namespace esgrove::plugin_shared
{
void paintPlotReadout(juce::Graphics& graphics, const juce::String& text, juce::Rectangle<float> area);
[[nodiscard]] juce::Rectangle<float> plotReadoutBounds(const juce::String& text, juce::Rectangle<float> area);
}  // namespace esgrove::plugin_shared
