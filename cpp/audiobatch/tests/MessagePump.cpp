/// Windows implementation of the message dispatch for the tests.

#include "MessagePump.h"

#include <JuceHeader.h>

#include <chrono>

namespace juce::detail
{
/// JUCE's own dispatch step, which its file chooser declares in the same way.
/// It returns false when no message was pending.
bool dispatchNextMessageOnSystemQueue(bool returnIfNoPendingMessages);
}  // namespace juce::detail

namespace audiobatch::tests
{
/// Dispatches window events, timers, and asynchronous callbacks for the given time.
/// Only the message thread may call it.
void dispatchMessagesFor(const std::chrono::milliseconds duration)
{
    const auto deadline = std::chrono::steady_clock::now() + duration;
    do {
        if (!juce::detail::dispatchNextMessageOnSystemQueue(true)) {
            juce::Thread::sleep(1);
        }
    } while (std::chrono::steady_clock::now() < deadline);
}
}  // namespace audiobatch::tests
