/// Declares ParticleRenderer, which draws a fading, glowing picture of particles on the GPU.
/// A producer submits the particles to its queue on its own thread, the editor sets the fade
/// and the plot on the message thread, and a render thread draws the picture under the editor's components.
/// Only the backends behind ParticlePresenter know a graphics API.

#pragma once

#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <memory>
#include <optional>

namespace esgrove::plugin_shared
{
namespace test
{
struct ParticleRendererTestAccess;
}

/// Draws particles in the window of a component.
///
/// Every frame it fades the accumulated picture by the time that passed.
/// It adds the new particles as instanced Gaussian sprites with additive blending.
/// The sprites go into a float texture at the plot's full physical resolution, which keeps them sharp on any display.
/// It then builds a soft glow from a chain of downsampled copies,
/// and tone maps the picture into the plot with rounded corners.
/// Solid mode draws a smooth glow-chain level as stacked translucent layers with outlines.
/// Only the strongest particles remain as bright traces on top.
///
/// Everything but the queue belongs to the message thread.
class ParticleRenderer final
{
public:
    explicit ParticleRenderer(const ParticleRendererStyle& style = {});

    ~ParticleRenderer();

    ParticleRenderer(const ParticleRenderer&) = delete;
    ParticleRenderer(ParticleRenderer&&) = delete;
    ParticleRenderer& operator=(const ParticleRenderer&) = delete;
    ParticleRenderer& operator=(ParticleRenderer&&) = delete;

    [[nodiscard]] ParticleQueue& getQueue() noexcept;
    [[nodiscard]] std::optional<double> gpuFrameMilliseconds() const;
    [[nodiscard]] bool isAttached() const noexcept;
    [[nodiscard]] bool isPictureShown() const;
    [[nodiscard]] bool isUnavailable() const noexcept;
    [[nodiscard]] int renderedFrameCount() const noexcept;

    void attachTo(juce::Component& surface);
    void detach();
    void requestFrame();
    void submitFrame(const ParticleFrame& frame);

private:
    friend struct test::ParticleRendererTestAccess;

    /// The look the owning plugin chose.
    const ParticleRendererStyle rendererStyle;
    /// Work waiting for the render thread.
    ParticleQueue queue;
    /// What the render thread reports.
    ParticleStatus status;
    /// Draws while attached. Declared last, so its render thread ends before the queue and the status go away.
    std::unique_ptr<ParticlePresenter> presenter;
};

void openParticlePlot(juce::Graphics& graphics, juce::Rectangle<int> plot);
}  // namespace esgrove::plugin_shared
