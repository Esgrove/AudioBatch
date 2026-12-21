/// Declares the helpers that turn a drawable button into the headphone Solo toggle of a band,
/// which both plugins' editors show beside each band they can solo.

#pragma once

#include <juce_gui_basics/juce_gui_basics.h>

namespace esgrove::plugin_shared
{
void configureSoloButton(juce::DrawableButton& button);
void setSoloButtonImages(juce::DrawableButton& button);
}  // namespace esgrove::plugin_shared
