/// Declares the render targets of OpenGLParticleRenderer and the OpenGL state helpers its passes share:
/// ParticleRenderTarget, a float texture with its framebuffer,
/// ScopedParticleBindings, which restores JUCE's framebuffer and viewport after the offscreen passes,
/// and the functions that create, free, and bind the targets.
/// Every function runs on JUCE's OpenGL thread with the renderer's context current.

#pragma once

#include <juce_opengl/juce_opengl.h>

#include <array>

namespace esgrove::plugin_shared
{
/// A texture with a framebuffer that renders into it.
struct ParticleRenderTarget {
    GLuint framebuffer {0};
    GLuint texture {0};
    int width {0};
    int height {0};
};

/// Restores the host framebuffer and viewport, then leaves the renderer's object bindings cleared for JUCE.
/// It must be created and destroyed while the same OpenGL context is current.
class ScopedParticleBindings
{
public:
    ScopedParticleBindings();

    ~ScopedParticleBindings();

    ScopedParticleBindings(const ScopedParticleBindings&) = delete;
    ScopedParticleBindings(ScopedParticleBindings&&) = delete;
    ScopedParticleBindings& operator=(const ScopedParticleBindings&) = delete;
    ScopedParticleBindings& operator=(ScopedParticleBindings&&) = delete;

    [[nodiscard]] const std::array<GLint, 4>& viewport() const noexcept;
    [[nodiscard]] GLuint drawFramebuffer() const noexcept;

private:
    /// Caller viewport, restored after offscreen passes.
    std::array<GLint, 4> savedViewport {};
    /// Caller draw framebuffer binding.
    GLint drawFramebufferBinding {0};
    /// Caller read framebuffer binding.
    GLint readFramebufferBinding {0};
};

[[nodiscard]] bool createRenderTarget(ParticleRenderTarget& target, int width, int height, GLint format);
void bindRenderTarget(const ParticleRenderTarget& target);
void bindRenderTexture(const ParticleRenderTarget& target, GLenum unit = juce::gl::GL_TEXTURE0);
void releaseRenderTarget(ParticleRenderTarget& target);
}  // namespace esgrove::plugin_shared
