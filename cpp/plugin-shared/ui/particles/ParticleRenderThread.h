/// Declares ParticleRenderThread, the thread that draws the frames of a native particle backend.

#pragma once

#include <juce_core/juce_core.h>

#include <functional>

namespace esgrove::plugin_shared
{
/// Draws one frame at a time when asked to, and sleeps otherwise.
/// Requests that arrive while a frame is drawn become one more frame, which then takes all the newest work.
class ParticleRenderThread final : private juce::Thread
{
public:
    explicit ParticleRenderThread(std::function<bool()> frameToDraw);

    ~ParticleRenderThread() override;

    ParticleRenderThread(const ParticleRenderThread&) = delete;
    ParticleRenderThread(ParticleRenderThread&&) = delete;
    ParticleRenderThread& operator=(const ParticleRenderThread&) = delete;
    ParticleRenderThread& operator=(ParticleRenderThread&&) = delete;

    void requestFrame();
    void stop();

private:
    void run() override;

    /// Draws a frame, called only on this thread.
    /// Returns false when the surface takes no frame yet, after a short wait for it.
    const std::function<bool()> drawFrame;
};
}  // namespace esgrove::plugin_shared
