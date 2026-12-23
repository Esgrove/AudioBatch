/// Implements the OpenGL backend of ParticleRenderer:
/// a presenter that owns the OpenGL context of a component and the renderer that draws in it.

#include "plugin-shared/ui/gl/OpenGLParticleRenderer.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"

#include <juce_gui_basics/juce_gui_basics.h>
#include <juce_opengl/juce_opengl.h>

#include <memory>

namespace esgrove::plugin_shared
{
namespace
{
/// Attaches an OpenGL context to the surface, which JUCE then paints with OpenGL over the particles.
class OpenGLParticlePresenter final : public ParticlePresenter
{
public:
    /// Attaches the context to the surface.
    /// OpenGL 4.1 core is the newest macOS offers, and the shaders need 3.3.
    /// The frames follow the editor's display refresh instead of a free-running render loop.
    OpenGLParticlePresenter(
        juce::Component& surface,
        ParticleQueue& queue,
        ParticleStatus& status,
        const ParticleRendererStyle& style
    ) :
        renderer(context, queue, status, style)
    {
        context.setPreferredVersion({4, 1});
        context.setPreferredProfile(juce::OpenGLProfile::core);
        context.setRenderer(&renderer);
        context.setComponentPaintingEnabled(true);
        context.setContinuousRepainting(false);
        context.attachTo(surface);
    }

    /// Detaches the context, which stops the render thread and releases the GL resources.
    ~OpenGLParticlePresenter() override
    {
        context.detach();
    }

    OpenGLParticlePresenter(const OpenGLParticlePresenter&) = delete;
    OpenGLParticlePresenter(OpenGLParticlePresenter&&) = delete;
    OpenGLParticlePresenter& operator=(const OpenGLParticlePresenter&) = delete;
    OpenGLParticlePresenter& operator=(OpenGLParticlePresenter&&) = delete;

    /// Returns whether the context draws its picture under the components of the surface.
    [[nodiscard]] bool showsPicture() const override
    {
        return context.isAttached();
    }

    /// Does nothing, because the context follows its component, and the renderer takes the plot from the queue.
    void place(const ParticleFrame& /*frame*/) override {}

    /// Draws one frame on JUCE's OpenGL thread.
    void requestFrame() override
    {
        context.triggerRepaint();
    }

private:
    /// The context of the surface. Declared before the renderer, which refers to it.
    juce::OpenGLContext context;
    /// Draws the particles on the context's thread.
    OpenGLParticleRenderer renderer;
};
}  // namespace

/// Creates the OpenGL presenter.
std::unique_ptr<ParticlePresenter> createParticlePresenter(
    juce::Component& surface,
    ParticleQueue& queue,
    ParticleStatus& status,
    const ParticleRendererStyle& style
)
{
    return std::make_unique<OpenGLParticlePresenter>(surface, queue, status, style);
}
}  // namespace esgrove::plugin_shared
