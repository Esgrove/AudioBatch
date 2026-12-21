/// Declares the render targets of SpectrogramRenderer and the OpenGL state helpers its passes share:
/// SpectrogramRenderTarget, a float texture with its framebuffer,
/// ScopedSpectrogramBindings, which restores JUCE's framebuffer and viewport after the offscreen passes,
/// and the functions that create, free, and bind the targets.
/// Every function runs on JUCE's OpenGL thread with the renderer's context current.

#pragma once

#include <juce_opengl/juce_opengl.h>

#include <array>

namespace esgrove::image_control
{
/// A texture with a framebuffer that renders into it.
struct SpectrogramRenderTarget {
    GLuint framebuffer {0};
    GLuint texture {0};
    int width {0};
    int height {0};
};

/// Restores the host framebuffer and viewport, then leaves the renderer's object bindings cleared for JUCE.
/// It must be created and destroyed while the same OpenGL context is current.
class ScopedSpectrogramBindings
{
public:
    ScopedSpectrogramBindings();

    ~ScopedSpectrogramBindings();

    ScopedSpectrogramBindings(const ScopedSpectrogramBindings&) = delete;
    ScopedSpectrogramBindings(ScopedSpectrogramBindings&&) = delete;
    ScopedSpectrogramBindings& operator=(const ScopedSpectrogramBindings&) = delete;
    ScopedSpectrogramBindings& operator=(ScopedSpectrogramBindings&&) = delete;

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

[[nodiscard]] bool createRenderTarget(SpectrogramRenderTarget& target, int width, int height, GLint format);
void bindRenderTarget(const SpectrogramRenderTarget& target);
void bindRenderTexture(const SpectrogramRenderTarget& target, GLenum unit = juce::gl::GL_TEXTURE0);
void releaseRenderTarget(SpectrogramRenderTarget& target);
}  // namespace esgrove::image_control
