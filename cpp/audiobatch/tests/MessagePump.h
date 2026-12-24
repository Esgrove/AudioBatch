/// Native message dispatch for the GUI integration tests and the unit suites that need queued callbacks.
/// JUCE offers this only with JUCE_MODAL_LOOPS_PERMITTED, which also changes how dialogs behave,
/// so the tests would otherwise need a JUCE build of their own that differs from the shipped one.

#pragma once

#include <chrono>
#include <functional>

namespace audiobatch::tests
{
/// Dispatches window events, timers, and asynchronous callbacks for the given time.
/// Only the message thread may call it.
void dispatchMessagesFor(std::chrono::milliseconds duration);

/// Dispatches queued messages until the condition holds, and returns false when it does not within 30 seconds.
/// Only the message thread may call it.
inline bool dispatchUntil(const std::function<bool()>& complete)
{
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(30);
    while (!complete() && std::chrono::steady_clock::now() < deadline) {
        dispatchMessagesFor(std::chrono::milliseconds(5));
    }
    return complete();
}
}  // namespace audiobatch::tests
