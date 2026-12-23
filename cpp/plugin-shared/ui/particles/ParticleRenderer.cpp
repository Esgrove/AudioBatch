/// Implements ParticleRenderer, which owns the queue and the status and hands the drawing to the backend's presenter.

#include "plugin-shared/ui/particles/ParticleRenderer.h"

#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <atomic>
#include <optional>

namespace esgrove::plugin_shared
{
/// Creates a renderer with a plugin's look. It uses no graphics resources until it is attached.
ParticleRenderer::ParticleRenderer(const ParticleRendererStyle& style) : rendererStyle(style) {}

/// Detaches the renderer, whose surface must still exist if it is attached.
ParticleRenderer::~ParticleRenderer() = default;

/// Returns the queue that takes the particles, from any thread.
ParticleQueue& ParticleRenderer::getQueue() noexcept
{
    return queue;
}

/// Returns the GPU time of a recent frame in milliseconds, when it is measured.
std::optional<double> ParticleRenderer::gpuFrameMilliseconds() const
{
    const double milliseconds = status.gpuMilliseconds.load(std::memory_order_relaxed);
    return milliseconds < 0.0 ? std::nullopt : std::optional<double>(milliseconds);
}

/// Returns whether the renderer draws in the window of a component.
bool ParticleRenderer::isAttached() const noexcept
{
    return presenter != nullptr;
}

/// Returns whether the graphics API or the textures of the plot could not be used.
bool ParticleRenderer::isUnavailable() const noexcept
{
    return status.unavailable.load(std::memory_order_relaxed);
}

/// Returns how many frames have been drawn, for the frame rate readout.
int ParticleRenderer::renderedFrameCount() const noexcept
{
    return status.renderedFrames.load(std::memory_order_relaxed);
}

/// Draws in the window of a component from now on. The component must outlive the attachment.
void ParticleRenderer::attachTo(juce::Component& surface)
{
    detach();
    status.unavailable = false;
    presenter = createParticlePresenter(surface, queue, status, rendererStyle);
}

/// Ends the render thread and releases the graphics resources.
void ParticleRenderer::detach()
{
    presenter.reset();
}

/// Asks the render thread for a frame. A renderer that is not attached ignores it.
void ParticleRenderer::requestFrame()
{
    if (presenter != nullptr) {
        presenter->requestFrame();
    }
}

/// Sets what the next frame draws and where. Called once per display refresh, whether or not a frame is requested.
void ParticleRenderer::submitFrame(const ParticleFrame& frame)
{
    queue.submitFrame(frame);
    if (presenter != nullptr) {
        presenter->place(frame);
    }
}
}  // namespace esgrove::plugin_shared
