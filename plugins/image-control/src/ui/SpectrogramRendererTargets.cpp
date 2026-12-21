/// Implements the render targets of SpectrogramRenderer and the scoped restoration of JUCE's OpenGL bindings.

#include "ui/SpectrogramRendererTargets.h"

#include <juce_opengl/juce_opengl.h>

#include <array>

namespace esgrove::image_control
{
/// Captures only the framebuffers and viewport, avoiding per-frame queries for known cleanup bindings.
ScopedSpectrogramBindings::ScopedSpectrogramBindings()
{
    juce::gl::glGetIntegerv(juce::gl::GL_DRAW_FRAMEBUFFER_BINDING, &drawFramebufferBinding);
    juce::gl::glGetIntegerv(juce::gl::GL_READ_FRAMEBUFFER_BINDING, &readFramebufferBinding);
    juce::gl::glGetIntegerv(juce::gl::GL_VIEWPORT, savedViewport.data());
}

/// Restores the host target and clears renderer bindings even when resize fails before the normal draw path.
ScopedSpectrogramBindings::~ScopedSpectrogramBindings()
{
    juce::gl::glBindFramebuffer(juce::gl::GL_DRAW_FRAMEBUFFER, static_cast<GLuint>(drawFramebufferBinding));
    juce::gl::glBindFramebuffer(juce::gl::GL_READ_FRAMEBUFFER, static_cast<GLuint>(readFramebufferBinding));
    juce::gl::glViewport(savedViewport[0], savedViewport[1], savedViewport[2], savedViewport[3]);
    juce::gl::glDisable(juce::gl::GL_BLEND);
    juce::gl::glUseProgram(0);
    juce::gl::glBindVertexArray(0);
    juce::gl::glBindBuffer(juce::gl::GL_ARRAY_BUFFER, 0);
    for (const GLenum unit : {juce::gl::GL_TEXTURE2, juce::gl::GL_TEXTURE1, juce::gl::GL_TEXTURE0}) {
        juce::gl::glActiveTexture(unit);
        juce::gl::glBindTexture(juce::gl::GL_TEXTURE_2D, 0);
    }
}

/// Returns the caller's viewport for converting surface coordinates to the framebuffer's bottom-left origin.
const std::array<GLint, 4>& ScopedSpectrogramBindings::viewport() const noexcept
{
    return savedViewport;
}

/// Returns the framebuffer into which JUCE expects this renderer to composite.
GLuint ScopedSpectrogramBindings::drawFramebuffer() const noexcept
{
    return static_cast<GLuint>(drawFramebufferBinding);
}

/// Frees a render target's framebuffer and texture.
void releaseRenderTarget(SpectrogramRenderTarget& target)
{
    if (target.framebuffer != 0) {
        juce::gl::glDeleteFramebuffers(1, &target.framebuffer);
    }
    if (target.texture != 0) {
        juce::gl::glDeleteTextures(1, &target.texture);
    }
    target = {};
}

/// Creates a cleared float render target with linear filtering and clamped edges.
/// Returns false when the framebuffer is not complete.
bool createRenderTarget(SpectrogramRenderTarget& target, const int width, const int height, const GLint format)
{
    releaseRenderTarget(target);
    target.width = width;
    target.height = height;
    juce::gl::glGenTextures(1, &target.texture);
    juce::gl::glActiveTexture(juce::gl::GL_TEXTURE0);
    juce::gl::glBindTexture(juce::gl::GL_TEXTURE_2D, target.texture);
    juce::gl::glTexImage2D(
        juce::gl::GL_TEXTURE_2D, 0, format, width, height, 0, juce::gl::GL_RGBA, juce::gl::GL_FLOAT, nullptr
    );
    juce::gl::glTexParameteri(
        juce::gl::GL_TEXTURE_2D, juce::gl::GL_TEXTURE_MIN_FILTER, static_cast<GLint>(juce::gl::GL_LINEAR)
    );
    juce::gl::glTexParameteri(
        juce::gl::GL_TEXTURE_2D, juce::gl::GL_TEXTURE_MAG_FILTER, static_cast<GLint>(juce::gl::GL_LINEAR)
    );
    juce::gl::glTexParameteri(
        juce::gl::GL_TEXTURE_2D, juce::gl::GL_TEXTURE_WRAP_S, static_cast<GLint>(juce::gl::GL_CLAMP_TO_EDGE)
    );
    juce::gl::glTexParameteri(
        juce::gl::GL_TEXTURE_2D, juce::gl::GL_TEXTURE_WRAP_T, static_cast<GLint>(juce::gl::GL_CLAMP_TO_EDGE)
    );
    juce::gl::glBindTexture(juce::gl::GL_TEXTURE_2D, 0);

    juce::gl::glGenFramebuffers(1, &target.framebuffer);
    juce::gl::glBindFramebuffer(juce::gl::GL_FRAMEBUFFER, target.framebuffer);
    juce::gl::glFramebufferTexture2D(
        juce::gl::GL_FRAMEBUFFER, juce::gl::GL_COLOR_ATTACHMENT0, juce::gl::GL_TEXTURE_2D, target.texture, 0
    );
    const bool complete
        = juce::gl::glCheckFramebufferStatus(juce::gl::GL_FRAMEBUFFER) == juce::gl::GL_FRAMEBUFFER_COMPLETE;
    if (!complete) {
        releaseRenderTarget(target);
        return false;
    }
    juce::gl::glClearColor(0.0F, 0.0F, 0.0F, 0.0F);
    juce::gl::glClear(juce::gl::GL_COLOR_BUFFER_BIT);
    return true;
}

/// Binds a render target for drawing, with a viewport over all of it.
void bindRenderTarget(const SpectrogramRenderTarget& target)
{
    juce::gl::glBindFramebuffer(juce::gl::GL_FRAMEBUFFER, target.framebuffer);
    juce::gl::glViewport(0, 0, target.width, target.height);
}

/// Binds a render target's texture to texture unit 0 for sampling.
void bindRenderTexture(const SpectrogramRenderTarget& target, const GLenum unit)
{
    juce::gl::glActiveTexture(unit);
    juce::gl::glBindTexture(juce::gl::GL_TEXTURE_2D, target.texture);
}
}  // namespace esgrove::image_control
