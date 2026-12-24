/// Declares ParticlePresenter, what a graphics backend does for ParticleRenderer,
/// and ParticleStatus, what the backend reports from its render thread.
/// The build compiles one backend, which defines createParticlePresenter.

#pragma once

#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <atomic>
#include <memory>

namespace esgrove::plugin_shared
{
/// Results that the render thread publishes for the message thread.
struct ParticleStatus {
    /// GPU time of a recent frame in milliseconds, or negative when it is not measured.
    std::atomic<double> gpuMilliseconds {-1.0};
    /// Number of frames drawn, for the frame rate readout.
    std::atomic<int> renderedFrames {0};
    /// Whether the graphics API or a render target could not be used.
    std::atomic<bool> unavailable {false};
};

/// Shows the particles of a queue in the window of a component, and owns the graphics resources and the render thread.
/// The message thread creates, calls, and destroys it. Destruction ends the render thread.
class ParticlePresenter
{
public:
    ParticlePresenter() = default;

    virtual ~ParticlePresenter() = default;

    ParticlePresenter(const ParticlePresenter&) = delete;
    ParticlePresenter(ParticlePresenter&&) = delete;
    ParticlePresenter& operator=(const ParticlePresenter&) = delete;
    ParticlePresenter& operator=(ParticlePresenter&&) = delete;

    /// Returns whether the picture is behind the window's own drawing, so the plot must leave its area transparent.
    [[nodiscard]] virtual bool showsPicture() const = 0;
    /// Follows the plot, the window, and a recreated drawing surface. Called once per display refresh.
    virtual void place(const ParticleFrame& frame) = 0;
    /// Wakes the render thread to draw the pending work.
    virtual void requestFrame() = 0;
};

/// Returns the pixels of the window that the area of a component touches when the window paints itself.
[[nodiscard]] juce::Rectangle<int> paintedPixels(
    juce::ComponentPeer& peer,
    const juce::Component& surface,
    juce::Rectangle<float> area,
    float pixelScale
);

/// Creates the presenter of the backend this build uses. The surface, the queue, and the status must outlive it.
[[nodiscard]] std::unique_ptr<ParticlePresenter> createParticlePresenter(
    juce::Component& surface,
    ParticleQueue& queue,
    ParticleStatus& status,
    const ParticleRendererStyle& style
);
}  // namespace esgrove::plugin_shared
