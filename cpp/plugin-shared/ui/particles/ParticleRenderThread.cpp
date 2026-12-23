/// Implements ParticleRenderThread.

#include "plugin-shared/ui/particles/ParticleRenderThread.h"

#include <juce_core/juce_core.h>

#include <functional>
#include <utility>

namespace esgrove::plugin_shared
{
/// Starts the thread, which sleeps until the first request.
/// It runs above the analysis worker, because a late frame is visible and a late analysis is not.
ParticleRenderThread::ParticleRenderThread(std::function<void()> frameToDraw) :
    juce::Thread("Particle renderer"),
    drawFrame(std::move(frameToDraw))
{
    startThread(juce::Thread::Priority::high);
}

/// Ends the thread.
ParticleRenderThread::~ParticleRenderThread()
{
    stop();
}

/// Asks for a frame, from any thread, without waiting for it.
void ParticleRenderThread::requestFrame()
{
    notify();
}

/// Waits for a frame that is being drawn and ends the thread. No frame is drawn after this returns.
void ParticleRenderThread::stop()
{
    stopThread(-1);
}

/// Draws a frame for every request until the thread is stopped.
void ParticleRenderThread::run()
{
    while (!threadShouldExit()) {
        wait(-1);
        if (!threadShouldExit()) {
            drawFrame();
        }
    }
}
}  // namespace esgrove::plugin_shared
