/// Implements ParticleRenderThread: it sleeps until a frame is requested,
/// and repeats a frame that the surface did not take yet until it does or the thread ends.

#include "plugin-shared/ui/particles/ParticleRenderThread.h"

#include <juce_core/juce_core.h>

#include <functional>
#include <utility>

namespace esgrove::plugin_shared
{
/// Starts the thread, which sleeps until the first request.
/// It runs above the analysis worker, because a late frame is visible and a late analysis is not.
/// The drawing function returns false when the surface takes no frame yet.
/// It must wait a short time for the surface before that, because the thread calls it again at once.
ParticleRenderThread::ParticleRenderThread(std::function<bool()> frameToDraw) :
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
        static_cast<void>(wait(-1));
        while (!threadShouldExit() && !drawFrame()) {
        }
    }
}
}  // namespace esgrove::plugin_shared
