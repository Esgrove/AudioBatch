/// Native message dispatch for the GUI integration tests and the unit suites that need queued callbacks.
/// JUCE offers this only with JUCE_MODAL_LOOPS_PERMITTED, which also changes how dialogs behave,
/// so the tests would otherwise need a JUCE build of their own that differs from the shipped one.

#pragma once

#include <chrono>

namespace audiobatch::tests
{
/// Dispatches window events, timers, and asynchronous callbacks for the given time.
/// Only the message thread may call it.
void dispatchMessagesFor(std::chrono::milliseconds duration);
}  // namespace audiobatch::tests
