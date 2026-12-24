/// macOS implementation of the message dispatch for the tests.

#include "MessagePump.h"

#import <AppKit/AppKit.h>

#include <JuceHeader.h>

#include <algorithm>
#include <chrono>

namespace juce
{
/// Set by JUCE to keep events away from components behind a modal one.
extern bool (*isEventBlockedByModalComps)(NSEvent*);
}  // namespace juce

namespace audiobatch::tests
{
/// Dispatches window events, timers, and asynchronous callbacks for the given time.
/// Only the message thread may call it.
/// Follows the loop that JUCE compiles only when modal loops are permitted.
void dispatchMessagesFor(const std::chrono::milliseconds duration)
{
    const auto deadline = std::chrono::steady_clock::now() + duration;
    while (true) {
        @autoreleasepool {
            const std::chrono::duration<double> remaining = deadline - std::chrono::steady_clock::now();
            if (remaining.count() <= 0.0) {
                break;
            }
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, std::min(1.0, remaining.count()), true);

            NSEvent* event = [NSApp nextEventMatchingMask:NSEventMaskAny
                                                untilDate:[NSDate dateWithTimeIntervalSinceNow:0.001]
                                                   inMode:NSDefaultRunLoopMode
                                                  dequeue:YES];
            if (event != nil
                && (juce::isEventBlockedByModalComps == nullptr || !juce::isEventBlockedByModalComps(event)))
            {
                [NSApp sendEvent:event];
            }
        }
    }
}
}  // namespace audiobatch::tests
