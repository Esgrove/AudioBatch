/// Implements SpectrogramRenderer: the shaders, the float render targets and the glow chain,
/// the hand-off of particles from the analysis worker, and the passes of one frame:
/// fade, particles, glow, and the tone-mapped composite into the plot.
/// The particles add up in linear light, and the composite encodes the result as sRGB for the display.

#include "ui/SpectrogramRenderer.h"

#include "ImageControlBinaryData.h"
#include "Parameters.h"
#include "shared/ui/PluginLookAndFeel.h"
#include "ui/SpatialSpectrogramView.h"
#include "ui/SpectrogramParticles.h"
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
#include <type_traits>

#include <iterator>
#include <string>
#endif

#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <utility>
#include <vector>

namespace esgrove::image_control
{
namespace
{
/// Restores the host framebuffer and viewport, then leaves the renderer's object bindings cleared for JUCE.
/// It must be created and destroyed while the same OpenGL context is current.
class ScopedSpectrogramBindings
{
public:
    /// Captures only the framebuffers and viewport, avoiding per-frame queries for known cleanup bindings.
    ScopedSpectrogramBindings()
    {
        juce::gl::glGetIntegerv(juce::gl::GL_DRAW_FRAMEBUFFER_BINDING, &drawFramebufferBinding);
        juce::gl::glGetIntegerv(juce::gl::GL_READ_FRAMEBUFFER_BINDING, &readFramebufferBinding);
        juce::gl::glGetIntegerv(juce::gl::GL_VIEWPORT, savedViewport.data());
    }

    /// Restores the host target and clears renderer bindings even when resize fails before the normal draw path.
    ~ScopedSpectrogramBindings()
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

    ScopedSpectrogramBindings(const ScopedSpectrogramBindings&) = delete;
    ScopedSpectrogramBindings(ScopedSpectrogramBindings&&) = delete;
    ScopedSpectrogramBindings& operator=(const ScopedSpectrogramBindings&) = delete;
    ScopedSpectrogramBindings& operator=(ScopedSpectrogramBindings&&) = delete;

    /// Returns the caller's viewport for converting surface coordinates to the framebuffer's bottom-left origin.
    [[nodiscard]] const std::array<GLint, 4>& viewport() const noexcept
    {
        return savedViewport;
    }

    /// Returns the framebuffer into which JUCE expects this renderer to composite.
    [[nodiscard]] GLuint drawFramebuffer() const noexcept
    {
        return static_cast<GLuint>(drawFramebufferBinding);
    }

private:
    /// Caller viewport, restored after offscreen passes.
    std::array<GLint, 4> savedViewport {};
    /// Caller draw framebuffer binding.
    GLint drawFramebufferBinding {0};
    /// Caller read framebuffer binding.
    GLint readFramebufferBinding {0};
};

/// Sharp core of the loudest particles, in logical pixels, so dots look the same size on every display scale.
/// Quieter particles are smaller, down to the builder's smallest particle size.
constexpr float CORE_SIGMA_PIXELS {1.3F};
/// Widest horizontal spread of a particle, in logical pixels, which bounds the widest low-frequency bins,
/// so a large window does not smear the bass into wide blurs.
constexpr float MAX_SIGMA_PIXELS {6.0F};
/// Spread of the faint halo around the loudest particles, in logical pixels,
/// so neighbouring dots join softly without losing their sharp cores.
constexpr float HALO_SIGMA_PIXELS {4.0F};
/// Brightness of the halo of the most emphasised particles relative to the core.
/// The halo scales with the particle's emphasis, so faint particles draw only their cores.
constexpr float HALO_WEIGHT {0.2F};
/// Spread of the haze of content below the display range, in logical pixels,
/// wide and coreless so faint content shows as a dim cloud rather than as dots.
constexpr float HAZE_SIGMA_PIXELS {3.5F};
/// How many spreads a sprite reaches before it is cut off.
constexpr float SPRITE_REACH_SIGMAS {3.0F};
/// Scale from the accumulated particle energy to the tone curve.
constexpr float EXPOSURE {1.2F};
/// Strength of the glow relative to the sharp particles, for a soft bloom around dense content.
constexpr float GLOW_STRENGTH {0.8F};
/// Exposed energy where the brightest colours start to lighten towards white.
constexpr float HIGHLIGHT_START {2.0F};
/// Exposed energy where the lightening towards white is complete.
constexpr float HIGHLIGHT_END {8.0F};
/// Share of white mixed into the brightest colours, so dense clusters get white-hot cores.
/// Single dots stay coloured.
constexpr float HIGHLIGHT_MIX {0.6F};
/// Spread of the tent filter of the glow upsampling, in source texels.
constexpr float UPSAMPLE_RADIUS {1.0F};
/// Longest pending fade, in seconds. A longer fade leaves nothing visible anyway.
constexpr double MAX_PENDING_FADE_SECONDS {10.0};
/// Floats per particle instance, matching SpectrogramParticle.
constexpr int PARTICLE_FLOATS {9};
/// Vertex attribute location of the particle haze share in the particle vertex shader.
constexpr GLuint HAZE_ATTRIBUTE {5};
/// Glow chain level the solid mode draws its layers from: a quarter of the plot size,
/// smooth enough for calm outlines while still following the shapes of the particles.
/// The field copies the level before the upsampling adds the smaller levels into it,
/// since their wide blurs would spread a narrow mono line into wide layers.
constexpr std::size_t SOLID_FIELD_LEVEL {1};
/// Scale from the glow chain level to the exposed density of the solid layers.
/// The blur spreads the particles' energy, so the field needs more gain than the sharp picture.
constexpr float SOLID_FIELD_GAIN {1.5F};
/// Tone-mapped density from 0 to 1 at which each solid layer starts, from the outermost to the innermost.
constexpr std::array<float, 4> SOLID_LAYER_LEVELS {0.06F, 0.18F, 0.38F, 0.62F};
/// Opacity of each solid layer, from the outermost to the innermost,
/// so weak content draws faint shapes and strong content dense stacked solids.
constexpr std::array<float, 4> SOLID_LAYER_ALPHAS {0.16F, 0.26F, 0.38F, 0.52F};
/// Brightness of the outline of each solid layer, from the outermost to the innermost.
constexpr std::array<float, 4> SOLID_OUTLINE_STRENGTHS {0.25F, 0.4F, 0.6F, 0.85F};
/// Width of the solid layer outlines, in logical pixels.
constexpr float SOLID_OUTLINE_PIXELS {1.25F};
/// Tone-mapped brightness of the sharp particles where they start and finish showing over the solid layers,
/// so only the strongest content draws as bright traces on top.
constexpr float SOLID_HIGHLIGHT_START {0.35F};
/// Tone-mapped brightness of the sharp particles where they show fully over the solid layers.
constexpr float SOLID_HIGHLIGHT_END {0.75F};
/// Strength of the glow in the solid mode relative to the particle mode.
constexpr float SOLID_GLOW_SHARE {0.5F};
#if defined(JUCE_DEBUG) || defined(IMAGE_CONTROL_RENDER_BENCHMARK)
/// Nanoseconds in a millisecond, for the GPU timer.
constexpr double NANOSECONDS_PER_MILLISECOND {1.0e6};
#endif
/// Background of the plot, as ARGB.
constexpr juce::uint32 BACKGROUND {0xff050608};

static_assert(sizeof(SpectrogramParticle) == sizeof(float) * PARTICLE_FLOATS);

/// Returns a byte offset into a vertex buffer in the form glVertexAttribPointer takes.
const void* bufferOffset(const std::size_t bytes)
{
    // OpenGL interprets this pointer representation as a buffer offset. It is never dereferenced by C++.
    static_assert(sizeof(const void*) == sizeof(std::uintptr_t));
    return std::bit_cast<const void*>(static_cast<std::uintptr_t>(bytes));
}

/// Reads what the current context offers, calling only functions that exist in every OpenGL version.
/// A context without OpenGL 3.3, such as Windows' software fallback, can leave the later entry points null,
/// so the renderer checks their pointers before it calls any of them.
SpectrogramContextCapabilities readContextCapabilities(const juce::OpenGLContext& context)
{
    const bool functionsLoaded = juce::gl::glCreateShader != nullptr && juce::gl::glGenVertexArrays != nullptr
        && juce::gl::glVertexAttribDivisor != nullptr && juce::gl::glDrawArraysInstanced != nullptr
        && juce::gl::glGenFramebuffers != nullptr && juce::gl::glBlitFramebuffer != nullptr
        && juce::gl::glBufferData != nullptr && juce::gl::glActiveTexture != nullptr;
    const auto version = context.getVersion();
    return {
        .desktopOpenGL = context.getAPI() == juce::OpenGLAPI::openGL,
        .shadersAvailable = context.areShadersAvailable(),
        .majorVersion = version.major,
        .minorVersion = version.minor,
        .requiredFunctionsLoaded = functionsLoaded,
    };
}

/// Compiles and links a shader program, or returns null and logs why it failed.
std::unique_ptr<juce::OpenGLShaderProgram> buildProgram(
    const juce::OpenGLContext& context,
    const juce::String& vertexShader,
    const juce::String& fragmentShader
)
{
    auto program = std::make_unique<juce::OpenGLShaderProgram>(context);
    if (!program->addVertexShader(vertexShader) || !program->addFragmentShader(fragmentShader) || !program->link()) {
        DBG("[ERROR] Spectrogram shader failed: " << program->getLastError());
        return nullptr;
    }
    return program;
}

/// Accumulation format: full float precision keeps long, faint fades free of banding.
/// Apple GPUs blend half floats natively, so macOS uses those.
GLint accumulationFormat()
{
#if JUCE_MAC
    return static_cast<GLint>(juce::gl::GL_RGBA16F);
#else
    return static_cast<GLint>(juce::gl::GL_RGBA32F);
#endif
}

/// Frees a render target's framebuffer and texture.
void releaseTarget(SpectrogramRenderTarget& target)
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
bool createTarget(SpectrogramRenderTarget& target, const int width, const int height, const GLint format)
{
    releaseTarget(target);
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
        releaseTarget(target);
        return false;
    }
    juce::gl::glClearColor(0.0F, 0.0F, 0.0F, 0.0F);
    juce::gl::glClear(juce::gl::GL_COLOR_BUFFER_BIT);
    return true;
}

/// Binds a render target for drawing, with a viewport over all of it.
void bindTarget(const SpectrogramRenderTarget& target)
{
    juce::gl::glBindFramebuffer(juce::gl::GL_FRAMEBUFFER, target.framebuffer);
    juce::gl::glViewport(0, 0, target.width, target.height);
}

/// Binds a render target's texture to texture unit 0 for sampling.
void bindTexture(const SpectrogramRenderTarget& target, const GLenum unit = juce::gl::GL_TEXTURE0)
{
    juce::gl::glActiveTexture(unit);
    juce::gl::glBindTexture(juce::gl::GL_TEXTURE_2D, target.texture);
}
}  // namespace

/// Resolves particle uniform locations once, after its shader has linked successfully.
SpectrogramParticleUniforms::SpectrogramParticleUniforms(const juce::OpenGLShaderProgram& program) :
    coreSigma(program, "coreSigma"),
    haloSigma(program, "haloSigma"),
    haloWeight(program, "haloWeight"),
    hazeSigma(program, "hazeSigma"),
    maxSigma(program, "maxSigma"),
    reach(program, "reach"),
    targetSize(program, "targetSize")
{}

/// Resolves downsampling uniform locations once, after its shader has linked successfully.
SpectrogramDownsampleUniforms::SpectrogramDownsampleUniforms(const juce::OpenGLShaderProgram& program) :
    source(program, "source"),
    sourceTexel(program, "sourceTexel")
{}

/// Resolves upsampling uniform locations once, after its shader has linked successfully.
SpectrogramUpsampleUniforms::SpectrogramUpsampleUniforms(const juce::OpenGLShaderProgram& program) :
    radius(program, "radius"),
    source(program, "source"),
    sourceTexel(program, "sourceTexel")
{}

/// Resolves composite uniform locations once, after its shader has linked successfully.
SpectrogramCompositeUniforms::SpectrogramCompositeUniforms(const juce::OpenGLShaderProgram& program) :
    accumulation(program, "accumulation"),
    bloom(program, "bloom"),
    field(program, "field"),
    cornerRadius(program, "cornerRadius"),
    fieldSize(program, "fieldSize"),
    outlineWidth(program, "outlineWidth"),
    plotOrigin(program, "plotOrigin"),
    plotSize(program, "plotSize"),
    exposure(program, "exposure"),
    glowStrength(program, "glowStrength"),
    solid(program, "solid"),
    background(program, "background"),
    fieldGain(program, "fieldGain"),
    highlight(program, "highlight"),
    solidHighlight(program, "solidHighlight"),
    layerAlphas(program, "layerAlphas"),
    layerLevels(program, "layerLevels"),
    outlineStrengths(program, "outlineStrengths")
{}

/// Creates the renderer for a context. The GL resources are created when the context starts.
SpectrogramRenderer::SpectrogramRenderer(juce::OpenGLContext& context) : openGLContext(context) {}

/// The context is detached before the renderer goes away, which already released the GL resources.
SpectrogramRenderer::~SpectrogramRenderer() = default;

/// Returns the GPU time of a recent frame in milliseconds, when it is measured.
std::optional<double> SpectrogramRenderer::gpuFrameMilliseconds() const
{
    const double milliseconds = gpuMilliseconds.load(std::memory_order_relaxed);
    return milliseconds < 0.0 ? std::nullopt : std::optional<double>(milliseconds);
}

/// Returns whether the shaders or framebuffers could not be created, such as without OpenGL 3.3.
bool SpectrogramRenderer::isUnavailable() const noexcept
{
    return unavailable.load(std::memory_order_relaxed);
}

/// Returns how many frames have been drawn, for the frame rate readout.
int SpectrogramRenderer::renderedFrameCount() const noexcept
{
    return renderedFrames.load(std::memory_order_relaxed);
}

/// Returns how many particles wait for the next frame, for the tests of the analysis worker.
std::size_t SpectrogramRenderer::pendingParticleCount()
{
    const std::scoped_lock lock(pendingMutex);
    return pending.particles.size();
}

/// Hands the time that passed, the persistence, the plot's place in the component the context is attached to,
/// what to draw, and the factor of the drawn sizes beyond the rendering scale to the OpenGL thread.
/// Called on the message thread once per display refresh.
/// Fade times add up until the next frame takes them.
void SpectrogramRenderer::submitFrame(
    const double fadeSeconds,
    const double persistenceSeconds,
    const juce::Rectangle<float> plotInSurface,
    const SpectrogramRenderMode mode,
    const float sizeScale
)
{
    const std::scoped_lock lock(pendingMutex);
    pending.fadeSeconds = std::min(pending.fadeSeconds + fadeSeconds, MAX_PENDING_FADE_SECONDS);
    pending.persistenceSeconds = std::clamp(persistenceSeconds, MIN_PERSISTENCE_SECONDS, MAX_PERSISTENCE_SECONDS);
    pending.plotInSurface = plotInSurface;
    pending.mode = mode;
    pending.sizeScale = std::isfinite(sizeScale) && sizeScale > 0.0F ? sizeScale : 1.0F;
}

/// Hands new particles to the OpenGL thread. Called on the analysis worker thread.
/// Particles add up until the next frame takes them, and clearing first drops the picture
/// and the particles that were still waiting, which belong to what came before the clear.
/// Overflow drops the older waiting batches. A single oversized submission retains only its newest capped tail.
/// The capacity check uses subtraction so even an oversized span cannot overflow the count calculation.
void SpectrogramRenderer::submitParticles(const std::span<const SpectrogramParticle> particles, const bool clear)
{
    const std::scoped_lock lock(pendingMutex);
    if (clear) {
        pending.particles.clear();
        pending.clear = true;
    }
    const auto newest = particles.last(std::min(particles.size(), SPECTROGRAM_MAX_PENDING_PARTICLES));
    if (newest.size() > SPECTROGRAM_MAX_PENDING_PARTICLES - pending.particles.size()) {
        pending.particles.clear();
    }
    pending.particles.insert(pending.particles.end(), newest.begin(), newest.end());
}

/// Creates the shaders, the vertex arrays, and the timer queries when the context starts.
/// The render targets follow the plot size, so the first frame creates them.
void SpectrogramRenderer::newOpenGLContextCreated()
{
    gpuMilliseconds = -1.0;
    // A context without OpenGL 3.3 marks rendering unavailable before any GL object is created,
    // so audio processing and the controls keep working without the spectrogram.
    if (!supportsSpectrogramRendering(readContextCapabilities(openGLContext))) {
        unavailable = true;
        return;
    }
    if (!createPrograms()) {
        unavailable = true;
        releaseResources();
        return;
    }

    constexpr std::array<float, 8> corners {-1.0F, -1.0F, 1.0F, -1.0F, -1.0F, 1.0F, 1.0F, 1.0F};
    juce::gl::glGenVertexArrays(1, &particleVertexArray);
    juce::gl::glGenVertexArrays(1, &screenVertexArray);
    juce::gl::glGenBuffers(1, &cornerBuffer);
    juce::gl::glGenBuffers(1, &instanceBuffer);

    juce::gl::glBindVertexArray(particleVertexArray);
    juce::gl::glBindBuffer(juce::gl::GL_ARRAY_BUFFER, cornerBuffer);
    juce::gl::glBufferData(
        juce::gl::GL_ARRAY_BUFFER, static_cast<GLsizeiptr>(sizeof(corners)), corners.data(), juce::gl::GL_STATIC_DRAW
    );
    juce::gl::glEnableVertexAttribArray(0);
    juce::gl::glVertexAttribPointer(0, 2, juce::gl::GL_FLOAT, juce::gl::GL_FALSE, 0, nullptr);

    juce::gl::glBindBuffer(juce::gl::GL_ARRAY_BUFFER, instanceBuffer);
    constexpr auto stride = static_cast<GLsizei>(sizeof(SpectrogramParticle));
    juce::gl::glEnableVertexAttribArray(1);
    juce::gl::glVertexAttribPointer(
        1, 3, juce::gl::GL_FLOAT, juce::gl::GL_FALSE, stride, bufferOffset(offsetof(SpectrogramParticle, x))
    );
    juce::gl::glVertexAttribDivisor(1, 1);
    juce::gl::glEnableVertexAttribArray(2);
    juce::gl::glVertexAttribPointer(
        2, 3, juce::gl::GL_FLOAT, juce::gl::GL_FALSE, stride, bufferOffset(offsetof(SpectrogramParticle, red))
    );
    juce::gl::glVertexAttribDivisor(2, 1);
    juce::gl::glEnableVertexAttribArray(3);
    juce::gl::glVertexAttribPointer(
        3, 1, juce::gl::GL_FLOAT, juce::gl::GL_FALSE, stride, bufferOffset(offsetof(SpectrogramParticle, size))
    );
    juce::gl::glVertexAttribDivisor(3, 1);
    juce::gl::glEnableVertexAttribArray(4);
    juce::gl::glVertexAttribPointer(
        4, 1, juce::gl::GL_FLOAT, juce::gl::GL_FALSE, stride, bufferOffset(offsetof(SpectrogramParticle, emphasis))
    );
    juce::gl::glVertexAttribDivisor(4, 1);
    juce::gl::glEnableVertexAttribArray(HAZE_ATTRIBUTE);
    juce::gl::glVertexAttribPointer(
        HAZE_ATTRIBUTE,
        1,
        juce::gl::GL_FLOAT,
        juce::gl::GL_FALSE,
        stride,
        bufferOffset(offsetof(SpectrogramParticle, haze))
    );
    juce::gl::glVertexAttribDivisor(HAZE_ATTRIBUTE, 1);
    juce::gl::glBindVertexArray(0);
    juce::gl::glBindBuffer(juce::gl::GL_ARRAY_BUFFER, 0);

#if defined(JUCE_DEBUG) || defined(IMAGE_CONTROL_RENDER_BENCHMARK)
    juce::gl::glGenQueries(static_cast<GLsizei>(timerQueries.size()), timerQueries.data());
#endif
    ready = true;
    unavailable = false;
}

/// Frees every GL resource while the context is still current.
void SpectrogramRenderer::openGLContextClosing()
{
    releaseResources();
}

/// Draws one frame: takes the pending work, fades the picture, adds the new particles, builds the glow,
/// and composites the picture into the plot. JUCE paints the components the context covers over it afterwards.
void SpectrogramRenderer::renderOpenGL()
{
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
// The helper window drives context lifetime only. Explicit offscreen batches own every measured draw.
#else
    static_cast<void>(renderFrame(static_cast<float>(openGLContext.getRenderingScale()), std::nullopt));
#endif
}

/// Runs the production passes on the current GL thread, returning true only after a composite was encoded.
/// An explicit physical plot is used only by the offscreen benchmark, independent of native window geometry.
bool SpectrogramRenderer::renderFrame(const float scale, const std::optional<juce::Rectangle<int>> physicalPlot)
{
    SpectrogramPendingWork work;
    juce::Rectangle<int> plot;
    bool canRender = false;
    {
        const std::scoped_lock lock(pendingMutex);
        work.fadeSeconds = std::exchange(pending.fadeSeconds, 0.0);
        work.persistenceSeconds = pending.persistenceSeconds;
        work.plotInSurface = pending.plotInSurface;
        work.mode = pending.mode;
        work.sizeScale = pending.sizeScale;
        plot = physicalPlot.value_or((work.plotInSurface * scale).getSmallestIntegerContainer());
        canRender = ready && work.mode != SpectrogramRenderMode::hidden && !plot.isEmpty();
        drawing.clear();
        if (canRender) {
            std::swap(drawing, pending.particles);
            work.clear = std::exchange(pending.clear, false);
        } else {
            pending.particles.clear();
        }
    }

    const auto background = juce::Colour(plugin_shared::palette::GREY_SEMI_DARK);
    juce::gl::glDisable(juce::gl::GL_SCISSOR_TEST);
    juce::gl::glDisable(juce::gl::GL_DEPTH_TEST);
    juce::gl::glClearColor(background.getFloatRed(), background.getFloatGreen(), background.getFloatBlue(), 1.0F);
    juce::gl::glClear(juce::gl::GL_COLOR_BUFFER_BIT);

    if (!canRender) {
        return false;
    }
    const ScopedSpectrogramBindings bindings;
    const auto& viewport = bindings.viewport();
    if (!resizeTargets(plot.getWidth(), plot.getHeight())) {
        unavailable = true;
        releaseResources();
        return false;
    }

    measureGpuTimeBegin();
    if (work.clear) {
        bindTarget(accumulation);
        juce::gl::glClearColor(0.0F, 0.0F, 0.0F, 0.0F);
        juce::gl::glClear(juce::gl::GL_COLOR_BUFFER_BIT);
    }
    const bool solid = work.mode == SpectrogramRenderMode::solid;
    const bool drawingParticles = work.mode == SpectrogramRenderMode::particles || solid;
    const float sizeScale = scale * work.sizeScale;
    juce::gl::glEnable(juce::gl::GL_BLEND);
    if (drawingParticles) {
        fade(work.fadeSeconds, work.persistenceSeconds);
        drawParticles(sizeScale);
        drawBloom(solid);
    }

    // The default framebuffer has its origin at the bottom left.
    juce::gl::glBindFramebuffer(juce::gl::GL_FRAMEBUFFER, bindings.drawFramebuffer());
    const juce::Rectangle<int> plotViewport(
        plot.getX(), viewport[3] - plot.getBottom(), plot.getWidth(), plot.getHeight()
    );
    drawComposite(plotViewport, drawingParticles ? EXPOSURE : 0.0F, solid, sizeScale);
    measureGpuTimeEnd();
    renderedFrames.fetch_add(1, std::memory_order_relaxed);
    return true;
}

/// Links the shaders and caches their locations, then initializes constants once for this context's programs.
/// Returns false when a shader fails. No cached uniform survives a context's resource teardown.
bool SpectrogramRenderer::createPrograms()
{
    const auto screenVertex
        = juce::String::fromUTF8(ImageControlBinaryData::screen_vert, ImageControlBinaryData::screen_vertSize);
    particleProgram = buildProgram(
        openGLContext,
        juce::String::fromUTF8(ImageControlBinaryData::particle_vert, ImageControlBinaryData::particle_vertSize),
        juce::String::fromUTF8(ImageControlBinaryData::particle_frag, ImageControlBinaryData::particle_fragSize)
    );
    fadeProgram = buildProgram(
        openGLContext,
        screenVertex,
        juce::String::fromUTF8(ImageControlBinaryData::fade_frag, ImageControlBinaryData::fade_fragSize)
    );
    downsampleProgram = buildProgram(
        openGLContext,
        screenVertex,
        juce::String::fromUTF8(ImageControlBinaryData::downsample_frag, ImageControlBinaryData::downsample_fragSize)
    );
    upsampleProgram = buildProgram(
        openGLContext,
        screenVertex,
        juce::String::fromUTF8(ImageControlBinaryData::upsample_frag, ImageControlBinaryData::upsample_fragSize)
    );
    compositeProgram = buildProgram(
        openGLContext,
        screenVertex,
        juce::String::fromUTF8(ImageControlBinaryData::composite_frag, ImageControlBinaryData::composite_fragSize)
    );
    if (particleProgram == nullptr || fadeProgram == nullptr || downsampleProgram == nullptr
        || upsampleProgram == nullptr || compositeProgram == nullptr)
    {
        return false;
    }

    particleUniforms = std::make_unique<SpectrogramParticleUniforms>(*particleProgram);
    downsampleUniforms = std::make_unique<SpectrogramDownsampleUniforms>(*downsampleProgram);
    upsampleUniforms = std::make_unique<SpectrogramUpsampleUniforms>(*upsampleProgram);
    compositeUniforms = std::make_unique<SpectrogramCompositeUniforms>(*compositeProgram);

    particleProgram->use();
    particleUniforms->reach.set(SPRITE_REACH_SIGMAS);
    particleUniforms->haloWeight.set(HALO_WEIGHT);
    downsampleProgram->use();
    downsampleUniforms->source.set(0);
    upsampleProgram->use();
    upsampleUniforms->source.set(0);
    upsampleUniforms->radius.set(UPSAMPLE_RADIUS);

    compositeProgram->use();
    compositeUniforms->accumulation.set(0);
    compositeUniforms->bloom.set(1);
    compositeUniforms->field.set(2);
    compositeUniforms->fieldGain.set(SOLID_FIELD_GAIN);
    compositeUniforms->highlight.set(HIGHLIGHT_START, HIGHLIGHT_END, HIGHLIGHT_MIX);
    compositeUniforms->layerLevels.set(
        SOLID_LAYER_LEVELS[0], SOLID_LAYER_LEVELS[1], SOLID_LAYER_LEVELS[2], SOLID_LAYER_LEVELS[3]
    );
    compositeUniforms->layerAlphas.set(
        SOLID_LAYER_ALPHAS[0], SOLID_LAYER_ALPHAS[1], SOLID_LAYER_ALPHAS[2], SOLID_LAYER_ALPHAS[3]
    );
    compositeUniforms->outlineStrengths.set(
        SOLID_OUTLINE_STRENGTHS[0], SOLID_OUTLINE_STRENGTHS[1], SOLID_OUTLINE_STRENGTHS[2], SOLID_OUTLINE_STRENGTHS[3]
    );
    compositeUniforms->solidHighlight.set(SOLID_HIGHLIGHT_START, SOLID_HIGHLIGHT_END);
    const auto background = juce::Colour(BACKGROUND);
    compositeUniforms->background.set(background.getFloatRed(), background.getFloatGreen(), background.getFloatBlue());
    juce::gl::glUseProgram(0);
    return true;
}

/// Sizes the accumulation target to the plot in physical pixels and the glow chain to fractions of it.
/// The accumulated picture is scaled into the new size, so resizing the window keeps what is shown.
/// Returns false when a framebuffer cannot be created.
bool SpectrogramRenderer::resizeTargets(const int width, const int height)
{
    if (accumulation.width == width && accumulation.height == height) {
        return true;
    }
    SpectrogramRenderTarget resized;
    if (!createTarget(resized, width, height, accumulationFormat())) {
        releaseTarget(resized);
        return false;
    }
    if (accumulation.framebuffer != 0) {
        juce::gl::glBindFramebuffer(juce::gl::GL_READ_FRAMEBUFFER, accumulation.framebuffer);
        juce::gl::glBindFramebuffer(juce::gl::GL_DRAW_FRAMEBUFFER, resized.framebuffer);
        juce::gl::glBlitFramebuffer(
            0,
            0,
            accumulation.width,
            accumulation.height,
            0,
            0,
            width,
            height,
            juce::gl::GL_COLOR_BUFFER_BIT,
            juce::gl::GL_LINEAR
        );
    }
    releaseTarget(accumulation);
    accumulation = resized;

    int levelWidth = width;
    int levelHeight = height;
    for (auto& level : bloomLevels) {
        levelWidth = std::max(1, levelWidth / 2);
        levelHeight = std::max(1, levelHeight / 2);
        if (!createTarget(level, levelWidth, levelHeight, static_cast<GLint>(juce::gl::GL_RGBA16F))) {
            return false;
        }
    }
    const auto& fieldLevel = bloomLevels.at(SOLID_FIELD_LEVEL);
    return createTarget(solidField, fieldLevel.width, fieldLevel.height, static_cast<GLint>(juce::gl::GL_RGBA16F));
}

/// Builds the glow: halves the picture through the chain, then adds each level back into the one above it,
/// so the first level holds a wide, smooth blur of the particles.
/// When solid, it copies the field level into the solid field between the two,
/// so the layers have only that level's own blur.
void SpectrogramRenderer::drawBloom(const bool solid)
{
    juce::gl::glBindVertexArray(screenVertexArray);
    juce::gl::glDisable(juce::gl::GL_BLEND);
    downsampleProgram->use();
    const SpectrogramRenderTarget* source = &accumulation;
    for (const auto& level : bloomLevels) {
        bindTarget(level);
        bindTexture(*source);
        downsampleUniforms->sourceTexel.set(
            1.0F / static_cast<float>(source->width), 1.0F / static_cast<float>(source->height)
        );
        juce::gl::glDrawArrays(juce::gl::GL_TRIANGLES, 0, 3);
        source = &level;
    }
    if (solid) {
        const auto& fieldLevel = bloomLevels.at(SOLID_FIELD_LEVEL);
        juce::gl::glBindFramebuffer(juce::gl::GL_READ_FRAMEBUFFER, fieldLevel.framebuffer);
        juce::gl::glBindFramebuffer(juce::gl::GL_DRAW_FRAMEBUFFER, solidField.framebuffer);
        juce::gl::glBlitFramebuffer(
            0,
            0,
            fieldLevel.width,
            fieldLevel.height,
            0,
            0,
            solidField.width,
            solidField.height,
            juce::gl::GL_COLOR_BUFFER_BIT,
            juce::gl::GL_NEAREST
        );
    }

    juce::gl::glEnable(juce::gl::GL_BLEND);
    juce::gl::glBlendFunc(juce::gl::GL_ONE, juce::gl::GL_ONE);
    upsampleProgram->use();
    for (std::size_t level = bloomLevels.size() - 1; level > 0; --level) {
        const auto& smaller = bloomLevels.at(level);
        bindTarget(bloomLevels.at(level - 1));
        bindTexture(smaller);
        upsampleUniforms->sourceTexel.set(
            1.0F / static_cast<float>(smaller.width), 1.0F / static_cast<float>(smaller.height)
        );
        juce::gl::glDrawArrays(juce::gl::GL_TRIANGLES, 0, 3);
    }
}

/// Tone maps the accumulated picture and its glow into the plot, over the plot background,
/// as particles or, when solid, as stacked layers with outlines under the strongest particles.
/// An exposure of 0 draws only the background.
void SpectrogramRenderer::drawComposite(
    const juce::Rectangle<int> plotViewport,
    const float exposure,
    const bool solid,
    const float scale
)
{
    juce::gl::glViewport(plotViewport.getX(), plotViewport.getY(), plotViewport.getWidth(), plotViewport.getHeight());
    juce::gl::glBindVertexArray(screenVertexArray);
    juce::gl::glEnable(juce::gl::GL_BLEND);
    juce::gl::glBlendFunc(juce::gl::GL_SRC_ALPHA, juce::gl::GL_ONE_MINUS_SRC_ALPHA);
    const auto& field = solidField;
    bindTexture(accumulation, juce::gl::GL_TEXTURE0);
    bindTexture(bloomLevels.front(), juce::gl::GL_TEXTURE1);
    bindTexture(field, juce::gl::GL_TEXTURE2);

    compositeProgram->use();
    compositeUniforms->plotOrigin.set(static_cast<float>(plotViewport.getX()), static_cast<float>(plotViewport.getY()));
    compositeUniforms->plotSize.set(
        static_cast<float>(plotViewport.getWidth()), static_cast<float>(plotViewport.getHeight())
    );
    compositeUniforms->cornerRadius.set(SPECTROGRAM_PLOT_CORNER_RADIUS * scale);
    compositeUniforms->exposure.set(exposure);
    // The glow chain adds up one blurred copy per level, so its strength is shared between them.
    constexpr float glowPerLevel {GLOW_STRENGTH / static_cast<float>(SPECTROGRAM_BLOOM_LEVEL_COUNT)};
    compositeUniforms->glowStrength.set(solid ? glowPerLevel * SOLID_GLOW_SHARE : glowPerLevel);
    compositeUniforms->solid.set(solid ? 1.0F : 0.0F);
    compositeUniforms->fieldSize.set(static_cast<float>(field.width), static_cast<float>(field.height));
    compositeUniforms->outlineWidth.set(SOLID_OUTLINE_PIXELS * scale);
    juce::gl::glDrawArrays(juce::gl::GL_TRIANGLES, 0, 3);
}

/// Adds this frame's particles to the accumulated picture as sprites with additive blending.
/// Their sizes are in logical pixels times the display scale, so they look the same on every display.
void SpectrogramRenderer::drawParticles(const float scale)
{
    if (drawing.empty()) {
        return;
    }
    const auto bytes = static_cast<GLsizeiptr>(drawing.size() * sizeof(SpectrogramParticle));
    juce::gl::glBindBuffer(juce::gl::GL_ARRAY_BUFFER, instanceBuffer);
    // Orphaning the buffer lets the driver hand out fresh memory instead of waiting for the previous frame.
    juce::gl::glBufferData(juce::gl::GL_ARRAY_BUFFER, bytes, nullptr, juce::gl::GL_STREAM_DRAW);
    juce::gl::glBufferSubData(juce::gl::GL_ARRAY_BUFFER, 0, bytes, drawing.data());
    juce::gl::glBindBuffer(juce::gl::GL_ARRAY_BUFFER, 0);

    bindTarget(accumulation);
    juce::gl::glBlendFunc(juce::gl::GL_ONE, juce::gl::GL_ONE);
    juce::gl::glBindVertexArray(particleVertexArray);
    particleProgram->use();
    particleUniforms->targetSize.set(static_cast<float>(accumulation.width), static_cast<float>(accumulation.height));
    particleUniforms->coreSigma.set(CORE_SIGMA_PIXELS * scale);
    particleUniforms->maxSigma.set(MAX_SIGMA_PIXELS * scale);
    particleUniforms->haloSigma.set(HALO_SIGMA_PIXELS * scale);
    particleUniforms->hazeSigma.set(HAZE_SIGMA_PIXELS * scale);
    juce::gl::glDrawArraysInstanced(juce::gl::GL_TRIANGLE_STRIP, 0, 4, static_cast<GLsizei>(drawing.size()));
}

/// Fades the accumulated picture by the time that passed, with the persistence as time constant.
void SpectrogramRenderer::fade(const double seconds, const double persistenceSeconds)
{
    if (seconds <= 0.0) {
        return;
    }
    const auto factor = static_cast<float>(std::exp(-seconds / persistenceSeconds));
    bindTarget(accumulation);
    juce::gl::glBlendFunc(juce::gl::GL_ZERO, juce::gl::GL_CONSTANT_COLOR);
    juce::gl::glBlendColor(factor, factor, factor, factor);
    juce::gl::glBindVertexArray(screenVertexArray);
    fadeProgram->use();
    juce::gl::glDrawArrays(juce::gl::GL_TRIANGLES, 0, 3);
}

/// Starts a delayed GPU query without reusing a query whose result is still pending.
/// Release builds execute this only in the isolated renderer benchmark with timing explicitly enabled.
void SpectrogramRenderer::measureGpuTimeBegin()
{
#if defined(JUCE_DEBUG) || defined(IMAGE_CONTROL_RENDER_BENCHMARK)
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
    if (!benchmarkGpuTiming) {
        return;
    }
#endif
    const GLuint query = timerQueries.at(nextTimerQuery);
    if (pendingTimerQueries.at(nextTimerQuery)) {
        GLint available {0};
        juce::gl::glGetQueryObjectiv(query, juce::gl::GL_QUERY_RESULT_AVAILABLE, &available);
        if (available == 0) {
            return;
        }
        GLuint64 nanoseconds {0};
        juce::gl::glGetQueryObjectui64v(query, juce::gl::GL_QUERY_RESULT, &nanoseconds);
        gpuMilliseconds = static_cast<double>(nanoseconds) / NANOSECONDS_PER_MILLISECOND;
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
        benchmarkGpuSamples.push_back(
            {.frameIndex = benchmarkQueryFrames.at(nextTimerQuery), .milliseconds = gpuMilliseconds.load()}
        );
#endif
        pendingTimerQueries.at(nextTimerQuery) = false;
    }
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
    benchmarkQueryFrames.at(nextTimerQuery) = benchmarkFrameIndex;
#endif
    juce::gl::glBeginQuery(juce::gl::GL_TIME_ELAPSED, query);
    timerQueryActive = true;
#endif
}

/// Ends only a query that began successfully. Unavailable queries never force a synchronous result read.
void SpectrogramRenderer::measureGpuTimeEnd()
{
#if defined(JUCE_DEBUG) || defined(IMAGE_CONTROL_RENDER_BENCHMARK)
    if (timerQueryActive) {
        juce::gl::glEndQuery(juce::gl::GL_TIME_ELAPSED);
        pendingTimerQueries.at(nextTimerQuery) = true;
        nextTimerQuery = (nextTimerQuery + 1) % timerQueries.size();
        timerQueryActive = false;
    }
#endif
}

#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
/// Reads real driver identity on the owning GL thread, never substituting invented adapter information.
SpectrogramBenchmarkDevice SpectrogramRenderer::benchmarkDevice()
{
    const auto read = [](const GLenum name) {
        const auto* value = juce::gl::glGetString(name);
        if (value == nullptr) {
            return juce::String("unavailable");
        }
        std::string text;
        for (const auto* cursor = value; *cursor != 0; cursor = std::next(cursor)) {
            text.push_back(static_cast<char>(*cursor));
        }
        return juce::String::fromUTF8(text.c_str());
    };
    return {
        .gpu = read(juce::gl::GL_RENDERER),
        .vendor = read(juce::gl::GL_VENDOR),
        .driver = read(juce::gl::GL_VERSION),
    };
}

/// Allocates an explicit RGBA8 composite target and production intermediate targets before measurement.
/// Called on the current JUCE GL thread, with no component access or native window-size assumptions.
bool SpectrogramRenderer::prepareBenchmark(
    const int physicalWidth,
    const int physicalHeight,
    const float scale,
    const bool gpuTiming
)
{
    if (!ready || physicalWidth <= 0 || physicalHeight <= 0 || !std::isfinite(scale) || scale <= 0.0F) {
        return false;
    }
    const ScopedSpectrogramBindings bindings;
    if (!finishBenchmarkBatch()) {
        return false;
    }
    pendingTimerQueries.fill(false);
    nextTimerQuery = 0;
    benchmarkScale = scale;
    benchmarkGpuTiming = gpuTiming;
    benchmarkGpuSamples.clear();
    benchmarkGpuSamples.reserve(timerQueries.size());
    benchmarkFrameIndex = 0;
    if ((benchmarkOutput.width != physicalWidth || benchmarkOutput.height != physicalHeight)
        && !createTarget(benchmarkOutput, physicalWidth, physicalHeight, static_cast<GLint>(juce::gl::GL_RGBA8)))
    {
        return false;
    }
    return resizeTargets(physicalWidth, physicalHeight) && juce::gl::glGetError() == juce::gl::GL_NO_ERROR;
}

/// Encodes exactly one production frame into the explicit offscreen target, never swapping the native surface.
bool SpectrogramRenderer::drawBenchmarkFrame()
{
    if (!ready || benchmarkOutput.framebuffer == 0) {
        return false;
    }
    const ScopedSpectrogramBindings bindings;
    bindTarget(benchmarkOutput);
    const bool encoded
        = renderFrame(benchmarkScale, juce::Rectangle<int>(0, 0, benchmarkOutput.width, benchmarkOutput.height));
    if (encoded) {
        ++benchmarkFrameIndex;
    }
    return encoded;
}

/// Waits for one bounded batch fence, not individual frames, and drains only available elapsed-time queries.
/// Throughput includes this completion wait. A failed or timed-out fence fails the benchmark.
bool SpectrogramRenderer::finishBenchmarkBatch()
{
    const auto releaseFence = [](GLsync sync) { juce::gl::glDeleteSync(sync); };
    const std::unique_ptr<std::remove_pointer_t<GLsync>, decltype(releaseFence)> fence(
        juce::gl::glFenceSync(juce::gl::GL_SYNC_GPU_COMMANDS_COMPLETE, 0), releaseFence
    );
    if (fence == nullptr) {
        return false;
    }
    constexpr int maximumWaits = 300;
    constexpr GLuint64 waitNanoseconds = 100'000'000;
    bool completed = false;
    juce::gl::glFlush();
    for (int attempt = 0; attempt < maximumWaits; ++attempt) {
        const auto status = juce::gl::glClientWaitSync(fence.get(), 0, waitNanoseconds);
        if (status == juce::gl::GL_ALREADY_SIGNALED || status == juce::gl::GL_CONDITION_SATISFIED) {
            completed = true;
            break;
        }
        if (status == juce::gl::GL_WAIT_FAILED) {
            break;
        }
    }
    if (!completed) {
        return false;
    }
    for (std::size_t index = 0; index < timerQueries.size(); ++index) {
        if (!pendingTimerQueries.at(index)) {
            continue;
        }
        GLint available {0};
        juce::gl::glGetQueryObjectiv(timerQueries.at(index), juce::gl::GL_QUERY_RESULT_AVAILABLE, &available);
        if (available != 0) {
            GLuint64 nanoseconds {0};
            juce::gl::glGetQueryObjectui64v(timerQueries.at(index), juce::gl::GL_QUERY_RESULT, &nanoseconds);
            benchmarkGpuSamples.push_back({
                .frameIndex = benchmarkQueryFrames.at(index),
                .milliseconds = static_cast<double>(nanoseconds) / NANOSECONDS_PER_MILLISECOND,
            });
            pendingTimerQueries.at(index) = false;
        }
    }
    return juce::gl::glGetError() == juce::gl::GL_NO_ERROR;
}

/// Transfers resolved samples to the harness outside the per-frame CPU timing interval, on the GL thread.
std::vector<SpectrogramBenchmarkGpuSample> SpectrogramRenderer::takeBenchmarkGpuSamples()
{
    auto samples = std::move(benchmarkGpuSamples);
    benchmarkGpuSamples.clear();
    benchmarkGpuSamples.reserve(timerQueries.size());
    return samples;
}
#endif

/// Frees cached uniforms before their programs, then buffers, vertex arrays, render targets and timer queries.
/// Only called on the OpenGL thread with the owning context current. Invalidates the reported GPU time as well.
void SpectrogramRenderer::releaseResources()
{
    particleUniforms.reset();
    downsampleUniforms.reset();
    upsampleUniforms.reset();
    compositeUniforms.reset();
    particleProgram.reset();
    fadeProgram.reset();
    downsampleProgram.reset();
    upsampleProgram.reset();
    compositeProgram.reset();
    for (auto* buffer : {&cornerBuffer, &instanceBuffer}) {
        if (*buffer != 0) {
            juce::gl::glDeleteBuffers(1, buffer);
            *buffer = 0;
        }
    }
    for (auto* vertexArray : {&particleVertexArray, &screenVertexArray}) {
        if (*vertexArray != 0) {
            juce::gl::glDeleteVertexArrays(1, vertexArray);
            *vertexArray = 0;
        }
    }
    releaseTarget(accumulation);
    for (auto& level : bloomLevels) {
        releaseTarget(level);
    }
    releaseTarget(solidField);
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
    releaseTarget(benchmarkOutput);
    benchmarkGpuSamples.clear();
    benchmarkFrameIndex = 0;
    benchmarkGpuTiming = false;
#endif
#if defined(JUCE_DEBUG) || defined(IMAGE_CONTROL_RENDER_BENCHMARK)
    if (timerQueries.front() != 0) {
        juce::gl::glDeleteQueries(static_cast<GLsizei>(timerQueries.size()), timerQueries.data());
        timerQueries = {};
    }
    nextTimerQuery = 0;
    pendingTimerQueries = {};
    timerQueryActive = false;
#endif
    gpuMilliseconds = -1.0;
    ready = false;
}

/// Returns whether a context can run the renderer: desktop OpenGL 3.3 or newer with shaders
/// and every entry point the renderer calls.
/// Kept free of GL calls, so the decision can be tested without a context.
bool supportsSpectrogramRendering(const SpectrogramContextCapabilities& capabilities)
{
    constexpr int requiredMajor {3};
    constexpr int requiredMinor {3};
    const bool versionSupported = capabilities.majorVersion > requiredMajor
        || (capabilities.majorVersion == requiredMajor && capabilities.minorVersion >= requiredMinor);
    return capabilities.desktopOpenGL && capabilities.shadersAvailable && versionSupported
        && capabilities.requiredFunctionsLoaded;
}
}  // namespace esgrove::image_control
