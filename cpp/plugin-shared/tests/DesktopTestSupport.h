/// Puts components on the desktop one test process at a time, for tests that need a native window.

#pragma once

#include <juce_core/juce_core.h>
#include <juce_gui_basics/juce_gui_basics.h>

namespace esgrove::plugin_shared::test
{
/// Adds the component to the desktop after waiting for the windows of other test processes to close.
///
/// CTest runs every test in a process of its own, and many of them at once.
/// A new native window takes the keyboard focus, which closes the text editor that another test is typing into.
/// The lock belongs to the process until it exits, so a test can open any number of windows.
inline void showOnDesktop(juce::Component& component, const int styleFlags = 0)
{
    static juce::InterProcessLock desktop("esgrove-plugin-tests-desktop");
    static const juce::InterProcessLock::ScopedLockType lock(desktop);
    component.addToDesktop(styleFlags);
}
}  // namespace esgrove::plugin_shared::test
