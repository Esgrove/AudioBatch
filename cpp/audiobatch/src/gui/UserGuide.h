/// Declares the user guide of the Help menu: the HTML page that is embedded in the application,
/// and the functions that write it to a file and open it in the browser.

#pragma once

#include <juce_gui_basics/juce_gui_basics.h>

#include <optional>

namespace audiobatch
{
[[nodiscard]] std::optional<juce::File> writeUserGuide(const juce::File& directory);
void openUserGuide(juce::Component* owner);
}  // namespace audiobatch
