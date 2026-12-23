/// Windows implementation of the message dispatch for the GUI integration tests.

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
