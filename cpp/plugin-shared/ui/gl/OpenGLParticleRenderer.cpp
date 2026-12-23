/// Implements OpenGLParticleRenderer: the shaders, the float render targets and the glow chain,
/// and the passes of one frame: fade, particles, glow, and the tone-mapped composite into the plot.
/// The particles add up in linear light, and the composite encodes the result as sRGB for the display.

#include "plugin-shared/ui/gl/OpenGLParticleRenderer.h"

#include "plugin-shared/ui/gl/OpenGLParticleTargets.h"
#include "plugin-shared/ui/gl/Particle.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#include "plugin-shared/ui/Theme.h"
#include "PluginShadersData.h"
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
#include "plugin-shared/ui/particles/ParticleBenchmark.h"
#include <type_traits>

#include <iterator>
#include <string>
#include <utility>
#endif

#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <optional>
#include <vector>

namespace esgrove::plugin_shared
{
namespace
{
/// Floats per particle instance, matching Particle.
constexpr int PARTICLE_FLOATS {9};
/// Vertex attribute location of the particle haze share in the particle vertex shader.
constexpr GLuint HAZE_ATTRIBUTE {5};
#if defined(JUCE_DEBUG) || defined(IMAGE_CONTROL_RENDER_BENCHMARK)
/// Nanoseconds in a millisecond, for the GPU timer.
constexpr double NANOSECONDS_PER_MILLISECOND {1.0e6};
#endif

static_assert(sizeof(Particle) == sizeof(float) * PARTICLE_FLOATS);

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
/// The shader language version comes from OpenGL and not from `areShadersAvailable`,
/// because a context attached to a showing component starts the render thread
/// before `attachTo` has stored the attachment that `areShadersAvailable` reads.
ParticleContextCapabilities readContextCapabilities(const juce::OpenGLContext& context)
{
    const bool functionsLoaded = juce::gl::glCreateShader != nullptr && juce::gl::glGenVertexArrays != nullptr
        && juce::gl::glVertexAttribDivisor != nullptr && juce::gl::glDrawArraysInstanced != nullptr
        && juce::gl::glGenFramebuffers != nullptr && juce::gl::glBlitFramebuffer != nullptr
        && juce::gl::glBufferData != nullptr && juce::gl::glActiveTexture != nullptr;
    const auto version = context.getVersion();
    return {
        .desktopOpenGL = context.getAPI() == juce::OpenGLAPI::openGL,
        .shadersAvailable = juce::OpenGLShaderProgram::getLanguageVersion() > 0.0,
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
        DBG("[ERROR] Particle shader failed: " << program->getLastError());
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
}  // namespace

/// Resolves particle uniform locations once, after its shader has linked successfully.
ParticleUniforms::ParticleUniforms(const juce::OpenGLShaderProgram& program) :
    coreSigma(program, "coreSigma"),
    haloSigma(program, "haloSigma"),
    haloWeight(program, "haloWeight"),
    hazeSigma(program, "hazeSigma"),
    maxSigma(program, "maxSigma"),
    reach(program, "reach"),
    targetSize(program, "targetSize")
{}

/// Resolves downsampling uniform locations once, after its shader has linked successfully.
ParticleDownsampleUniforms::ParticleDownsampleUniforms(const juce::OpenGLShaderProgram& program) :
    source(program, "source"),
    sourceTexel(program, "sourceTexel")
{}

/// Resolves upsampling uniform locations once, after its shader has linked successfully.
ParticleUpsampleUniforms::ParticleUpsampleUniforms(const juce::OpenGLShaderProgram& program) :
    radius(program, "radius"),
    source(program, "source"),
    sourceTexel(program, "sourceTexel")
{}

/// Resolves composite uniform locations once, after its shader has linked successfully.
ParticleCompositeUniforms::ParticleCompositeUniforms(const juce::OpenGLShaderProgram& program) :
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

/// Creates the renderer for a context with a plugin's look. The GL resources are created when the context starts.
OpenGLParticleRenderer::OpenGLParticleRenderer(
    juce::OpenGLContext& context,
    ParticleQueue& particleQueue,
    ParticleStatus& particleStatus,
    const ParticleRendererStyle& style
) :
    openGLContext(context),
    queue(particleQueue),
    status(particleStatus),
    rendererStyle(style)
{}

/// The context is detached before the renderer goes away, which already released the GL resources.
OpenGLParticleRenderer::~OpenGLParticleRenderer() = default;

/// Creates the shaders, the vertex arrays, and the timer queries when the context starts.
/// The render targets follow the plot size, so the first frame creates them.
void OpenGLParticleRenderer::newOpenGLContextCreated()
{
    status.gpuMilliseconds = -1.0;
    // A context without OpenGL 3.3 marks rendering unavailable before any GL object is created,
    // so audio processing and the controls keep working without the picture.
    if (!supportsParticleRendering(readContextCapabilities(openGLContext))) {
        status.unavailable = true;
        return;
    }
    if (!createPrograms()) {
        status.unavailable = true;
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
    constexpr auto stride = static_cast<GLsizei>(sizeof(Particle));
    juce::gl::glEnableVertexAttribArray(1);
    juce::gl::glVertexAttribPointer(
        1, 3, juce::gl::GL_FLOAT, juce::gl::GL_FALSE, stride, bufferOffset(offsetof(Particle, x))
    );
    juce::gl::glVertexAttribDivisor(1, 1);
    juce::gl::glEnableVertexAttribArray(2);
    juce::gl::glVertexAttribPointer(
        2, 3, juce::gl::GL_FLOAT, juce::gl::GL_FALSE, stride, bufferOffset(offsetof(Particle, red))
    );
    juce::gl::glVertexAttribDivisor(2, 1);
    juce::gl::glEnableVertexAttribArray(3);
    juce::gl::glVertexAttribPointer(
        3, 1, juce::gl::GL_FLOAT, juce::gl::GL_FALSE, stride, bufferOffset(offsetof(Particle, size))
    );
    juce::gl::glVertexAttribDivisor(3, 1);
    juce::gl::glEnableVertexAttribArray(4);
    juce::gl::glVertexAttribPointer(
        4, 1, juce::gl::GL_FLOAT, juce::gl::GL_FALSE, stride, bufferOffset(offsetof(Particle, emphasis))
    );
    juce::gl::glVertexAttribDivisor(4, 1);
    juce::gl::glEnableVertexAttribArray(HAZE_ATTRIBUTE);
    juce::gl::glVertexAttribPointer(
        HAZE_ATTRIBUTE, 1, juce::gl::GL_FLOAT, juce::gl::GL_FALSE, stride, bufferOffset(offsetof(Particle, haze))
    );
    juce::gl::glVertexAttribDivisor(HAZE_ATTRIBUTE, 1);
    juce::gl::glBindVertexArray(0);
    juce::gl::glBindBuffer(juce::gl::GL_ARRAY_BUFFER, 0);

#if defined(JUCE_DEBUG) || defined(IMAGE_CONTROL_RENDER_BENCHMARK)
    juce::gl::glGenQueries(static_cast<GLsizei>(timerQueries.size()), timerQueries.data());
#endif
    ready = true;
    status.unavailable = false;
}

/// Frees every GL resource while the context is still current.
void OpenGLParticleRenderer::openGLContextClosing()
{
    releaseResources();
}

/// Draws one frame: takes the pending work, fades the picture, adds the new particles, builds the glow,
/// and composites the picture into the plot. JUCE paints the components the context covers over it afterwards.
void OpenGLParticleRenderer::renderOpenGL()
{
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
// The helper window drives context lifetime only. Explicit offscreen batches own every measured draw.
#else
    static_cast<void>(renderFrame(static_cast<float>(openGLContext.getRenderingScale()), std::nullopt));
#endif
}

/// Runs the production passes on the current GL thread, returning true only after a composite was encoded.
/// An explicit physical plot is used only by the offscreen benchmark, independent of native window geometry.
bool OpenGLParticleRenderer::renderFrame(const float scale, const std::optional<juce::Rectangle<int>> physicalPlot)
{
    const bool canRender = queue.take(work, ready);
    const auto plot = physicalPlot.value_or((work.frame.plotInSurface * scale).getSmallestIntegerContainer());

    const auto background = juce::Colour(activePalette().panel);
    juce::gl::glDisable(juce::gl::GL_SCISSOR_TEST);
    juce::gl::glDisable(juce::gl::GL_DEPTH_TEST);
    juce::gl::glClearColor(background.getFloatRed(), background.getFloatGreen(), background.getFloatBlue(), 1.0F);
    juce::gl::glClear(juce::gl::GL_COLOR_BUFFER_BIT);

    if (!canRender) {
        return false;
    }
    // A size whose targets failed is not retried every frame, only once the plot changes size.
    const juce::Point targetSize {plot.getWidth(), plot.getHeight()};
    if (failedTargetSize == targetSize) {
        return false;
    }
    const ScopedParticleBindings bindings;
    const auto& viewport = bindings.viewport();
    if (!resizeTargets(targetSize.x, targetSize.y)) {
        // The programs and buffers stay, so another size can render without a new context.
        releaseTargets();
        failedTargetSize = targetSize;
        status.unavailable = true;
        return false;
    }
    if (failedTargetSize.has_value()) {
        failedTargetSize.reset();
        status.unavailable = false;
    }

    measureGpuTimeBegin();
    if (work.clear) {
        bindRenderTarget(accumulation);
        juce::gl::glClearColor(0.0F, 0.0F, 0.0F, 0.0F);
        juce::gl::glClear(juce::gl::GL_COLOR_BUFFER_BIT);
    }
    const bool solid = work.frame.mode == ParticleRenderMode::solid;
    const bool drawingParticles = work.frame.mode == ParticleRenderMode::particles || solid;
    const float sizeScale = scale * work.frame.sizeScale;
    juce::gl::glEnable(juce::gl::GL_BLEND);
    if (drawingParticles) {
        fade(work.frame.fadeSeconds, work.frame.persistenceSeconds);
        drawParticles(sizeScale);
        drawBloom(solid);
    }

    // The default framebuffer has its origin at the bottom left.
    juce::gl::glBindFramebuffer(juce::gl::GL_FRAMEBUFFER, bindings.drawFramebuffer());
    const juce::Rectangle<int> plotViewport(
        plot.getX(), viewport[3] - plot.getBottom(), plot.getWidth(), plot.getHeight()
    );
    drawComposite(plotViewport, drawingParticles ? rendererStyle.exposure : 0.0F, solid, sizeScale);
    measureGpuTimeEnd();
    status.renderedFrames.fetch_add(1, std::memory_order_relaxed);
    return true;
}

/// Links the shaders and caches their locations, then initializes constants once for this context's programs.
/// Returns false when a shader fails. No cached uniform survives a context's resource teardown.
bool OpenGLParticleRenderer::createPrograms()
{
    const auto screenVertex
        = juce::String::fromUTF8(PluginShadersData::screen_vert, PluginShadersData::screen_vertSize);
    particleProgram = buildProgram(
        openGLContext,
        juce::String::fromUTF8(PluginShadersData::particle_vert, PluginShadersData::particle_vertSize),
        juce::String::fromUTF8(PluginShadersData::particle_frag, PluginShadersData::particle_fragSize)
    );
    fadeProgram = buildProgram(
        openGLContext,
        screenVertex,
        juce::String::fromUTF8(PluginShadersData::fade_frag, PluginShadersData::fade_fragSize)
    );
    downsampleProgram = buildProgram(
        openGLContext,
        screenVertex,
        juce::String::fromUTF8(PluginShadersData::downsample_frag, PluginShadersData::downsample_fragSize)
    );
    upsampleProgram = buildProgram(
        openGLContext,
        screenVertex,
        juce::String::fromUTF8(PluginShadersData::upsample_frag, PluginShadersData::upsample_fragSize)
    );
    compositeProgram = buildProgram(
        openGLContext,
        screenVertex,
        juce::String::fromUTF8(PluginShadersData::composite_frag, PluginShadersData::composite_fragSize)
    );
    if (particleProgram == nullptr || fadeProgram == nullptr || downsampleProgram == nullptr
        || upsampleProgram == nullptr || compositeProgram == nullptr)
    {
        return false;
    }

    particleUniforms = std::make_unique<ParticleUniforms>(*particleProgram);
    downsampleUniforms = std::make_unique<ParticleDownsampleUniforms>(*downsampleProgram);
    upsampleUniforms = std::make_unique<ParticleUpsampleUniforms>(*upsampleProgram);
    compositeUniforms = std::make_unique<ParticleCompositeUniforms>(*compositeProgram);

    particleProgram->use();
    particleUniforms->reach.set(PARTICLE_SPRITE_REACH_SIGMAS);
    particleUniforms->haloWeight.set(rendererStyle.haloWeight);
    downsampleProgram->use();
    downsampleUniforms->source.set(0);
    upsampleProgram->use();
    upsampleUniforms->source.set(0);
    upsampleUniforms->radius.set(PARTICLE_UPSAMPLE_RADIUS);

    compositeProgram->use();
    compositeUniforms->accumulation.set(0);
    compositeUniforms->bloom.set(1);
    compositeUniforms->field.set(2);
    compositeUniforms->fieldGain.set(PARTICLE_SOLID_FIELD_GAIN);
    compositeUniforms->highlight.set(PARTICLE_HIGHLIGHT_START, PARTICLE_HIGHLIGHT_END, rendererStyle.highlightMix);
    const auto& layerLevels = rendererStyle.solidLayerLevels;
    compositeUniforms->layerLevels.set(layerLevels[0], layerLevels[1], layerLevels[2], layerLevels[3]);
    compositeUniforms->layerAlphas.set(
        PARTICLE_SOLID_LAYER_ALPHAS[0],
        PARTICLE_SOLID_LAYER_ALPHAS[1],
        PARTICLE_SOLID_LAYER_ALPHAS[2],
        PARTICLE_SOLID_LAYER_ALPHAS[3]
    );
    compositeUniforms->outlineStrengths.set(
        PARTICLE_SOLID_OUTLINE_STRENGTHS[0],
        PARTICLE_SOLID_OUTLINE_STRENGTHS[1],
        PARTICLE_SOLID_OUTLINE_STRENGTHS[2],
        PARTICLE_SOLID_OUTLINE_STRENGTHS[3]
    );
    compositeUniforms->solidHighlight.set(PARTICLE_SOLID_HIGHLIGHT_START, PARTICLE_SOLID_HIGHLIGHT_END);
    const auto background = juce::Colour(PLOT_BACKGROUND);
    compositeUniforms->background.set(background.getFloatRed(), background.getFloatGreen(), background.getFloatBlue());
    juce::gl::glUseProgram(0);
    return true;
}

/// Sizes the accumulation target to the plot in physical pixels and the glow chain to fractions of it.
/// The accumulated picture is scaled into the new size, so resizing the window keeps what is shown.
/// Returns false when a framebuffer cannot be created.
bool OpenGLParticleRenderer::resizeTargets(const int width, const int height)
{
    if (accumulation.width == width && accumulation.height == height) {
        return true;
    }
    ParticleRenderTarget resized;
    if (!createRenderTarget(resized, width, height, accumulationFormat())) {
        releaseRenderTarget(resized);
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
    releaseRenderTarget(accumulation);
    accumulation = resized;

    int levelWidth = width;
    int levelHeight = height;
    for (auto& level : bloomLevels) {
        levelWidth = std::max(1, levelWidth / 2);
        levelHeight = std::max(1, levelHeight / 2);
        if (!createRenderTarget(level, levelWidth, levelHeight, static_cast<GLint>(juce::gl::GL_RGBA16F))) {
            return false;
        }
    }
    const auto& fieldLevel = bloomLevels.at(PARTICLE_SOLID_FIELD_LEVEL);
    return createRenderTarget(
        solidField, fieldLevel.width, fieldLevel.height, static_cast<GLint>(juce::gl::GL_RGBA16F)
    );
}

/// Builds the glow: halves the picture through the chain, then adds each level back into the one above it,
/// so the first level holds a wide, smooth blur of the particles.
/// When solid, it copies the field level into the solid field between the two,
/// so the layers have only that level's own blur.
void OpenGLParticleRenderer::drawBloom(const bool solid)
{
    juce::gl::glBindVertexArray(screenVertexArray);
    juce::gl::glDisable(juce::gl::GL_BLEND);
    downsampleProgram->use();
    const ParticleRenderTarget* source = &accumulation;
    for (const auto& level : bloomLevels) {
        bindRenderTarget(level);
        bindRenderTexture(*source);
        downsampleUniforms->sourceTexel.set(
            1.0F / static_cast<float>(source->width), 1.0F / static_cast<float>(source->height)
        );
        juce::gl::glDrawArrays(juce::gl::GL_TRIANGLES, 0, 3);
        source = &level;
    }
    if (solid) {
        const auto& fieldLevel = bloomLevels.at(PARTICLE_SOLID_FIELD_LEVEL);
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
        bindRenderTarget(bloomLevels.at(level - 1));
        bindRenderTexture(smaller);
        upsampleUniforms->sourceTexel.set(
            1.0F / static_cast<float>(smaller.width), 1.0F / static_cast<float>(smaller.height)
        );
        juce::gl::glDrawArrays(juce::gl::GL_TRIANGLES, 0, 3);
    }
}

/// Tone maps the accumulated picture and its glow into the plot, over the plot background,
/// as particles or, when solid, as stacked layers with outlines under the strongest particles.
/// An exposure of 0 draws only the background.
void OpenGLParticleRenderer::drawComposite(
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
    bindRenderTexture(accumulation, juce::gl::GL_TEXTURE0);
    bindRenderTexture(bloomLevels.front(), juce::gl::GL_TEXTURE1);
    bindRenderTexture(field, juce::gl::GL_TEXTURE2);

    compositeProgram->use();
    compositeUniforms->plotOrigin.set(static_cast<float>(plotViewport.getX()), static_cast<float>(plotViewport.getY()));
    compositeUniforms->plotSize.set(
        static_cast<float>(plotViewport.getWidth()), static_cast<float>(plotViewport.getHeight())
    );
    compositeUniforms->cornerRadius.set(rendererStyle.plotCornerRadius * scale);
    compositeUniforms->exposure.set(exposure);
    // The glow chain adds up one blurred copy per level, so its strength is shared between them.
    const float glowPerLevel = rendererStyle.glowStrength / static_cast<float>(PARTICLE_BLOOM_LEVEL_COUNT);
    compositeUniforms->glowStrength.set(solid ? glowPerLevel * PARTICLE_SOLID_GLOW_SHARE : glowPerLevel);
    compositeUniforms->solid.set(solid ? 1.0F : 0.0F);
    compositeUniforms->fieldSize.set(static_cast<float>(field.width), static_cast<float>(field.height));
    compositeUniforms->outlineWidth.set(PARTICLE_SOLID_OUTLINE_PIXELS * scale);
    juce::gl::glDrawArrays(juce::gl::GL_TRIANGLES, 0, 3);
}

/// Adds this frame's particles to the accumulated picture as sprites with additive blending.
/// Their sizes are in logical pixels times the display scale, so they look the same on every display.
void OpenGLParticleRenderer::drawParticles(const float scale)
{
    if (work.particles.empty()) {
        return;
    }
    const auto bytes = static_cast<GLsizeiptr>(work.particles.size() * sizeof(Particle));
    juce::gl::glBindBuffer(juce::gl::GL_ARRAY_BUFFER, instanceBuffer);
    // Orphaning the buffer lets the driver hand out fresh memory instead of waiting for the previous frame.
    juce::gl::glBufferData(juce::gl::GL_ARRAY_BUFFER, bytes, nullptr, juce::gl::GL_STREAM_DRAW);
    juce::gl::glBufferSubData(juce::gl::GL_ARRAY_BUFFER, 0, bytes, work.particles.data());
    juce::gl::glBindBuffer(juce::gl::GL_ARRAY_BUFFER, 0);

    bindRenderTarget(accumulation);
    juce::gl::glBlendFunc(juce::gl::GL_ONE, juce::gl::GL_ONE);
    juce::gl::glBindVertexArray(particleVertexArray);
    particleProgram->use();
    particleUniforms->targetSize.set(static_cast<float>(accumulation.width), static_cast<float>(accumulation.height));
    particleUniforms->coreSigma.set(PARTICLE_CORE_SIGMA_PIXELS * scale);
    particleUniforms->maxSigma.set(PARTICLE_MAX_SIGMA_PIXELS * scale);
    particleUniforms->haloSigma.set(PARTICLE_HALO_SIGMA_PIXELS * scale);
    particleUniforms->hazeSigma.set(PARTICLE_HAZE_SIGMA_PIXELS * scale);
    juce::gl::glDrawArraysInstanced(juce::gl::GL_TRIANGLE_STRIP, 0, 4, static_cast<GLsizei>(work.particles.size()));
}

/// Fades the accumulated picture by the time that passed, with the persistence as time constant.
void OpenGLParticleRenderer::fade(const double seconds, const double persistenceSeconds)
{
    if (seconds <= 0.0) {
        return;
    }
    const auto factor = static_cast<float>(std::exp(-seconds / persistenceSeconds));
    bindRenderTarget(accumulation);
    juce::gl::glBlendFunc(juce::gl::GL_ZERO, juce::gl::GL_CONSTANT_COLOR);
    juce::gl::glBlendColor(factor, factor, factor, factor);
    juce::gl::glBindVertexArray(screenVertexArray);
    fadeProgram->use();
    juce::gl::glDrawArrays(juce::gl::GL_TRIANGLES, 0, 3);
}

/// Starts a delayed GPU query without reusing a query whose result is still pending.
/// Release builds execute this only in the isolated renderer benchmark with timing explicitly enabled.
void OpenGLParticleRenderer::measureGpuTimeBegin()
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
        status.gpuMilliseconds = static_cast<double>(nanoseconds) / NANOSECONDS_PER_MILLISECOND;
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
        benchmarkGpuSamples.push_back(
            {.frameIndex = benchmarkQueryFrames.at(nextTimerQuery), .milliseconds = status.gpuMilliseconds.load()}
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
void OpenGLParticleRenderer::measureGpuTimeEnd()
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
ParticleBenchmarkDevice OpenGLParticleRenderer::benchmarkDevice()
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
bool OpenGLParticleRenderer::prepareBenchmark(
    const int physicalWidth,
    const int physicalHeight,
    const float scale,
    const bool gpuTiming
)
{
    if (!ready || physicalWidth <= 0 || physicalHeight <= 0 || !std::isfinite(scale) || scale <= 0.0F) {
        return false;
    }
    const ScopedParticleBindings bindings;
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
        && !createRenderTarget(benchmarkOutput, physicalWidth, physicalHeight, static_cast<GLint>(juce::gl::GL_RGBA8)))
    {
        return false;
    }
    return resizeTargets(physicalWidth, physicalHeight) && juce::gl::glGetError() == juce::gl::GL_NO_ERROR;
}

/// Encodes exactly one production frame into the explicit offscreen target, never swapping the native surface.
bool OpenGLParticleRenderer::drawBenchmarkFrame()
{
    if (!ready || benchmarkOutput.framebuffer == 0) {
        return false;
    }
    const ScopedParticleBindings bindings;
    bindRenderTarget(benchmarkOutput);
    const bool encoded
        = renderFrame(benchmarkScale, juce::Rectangle<int>(0, 0, benchmarkOutput.width, benchmarkOutput.height));
    if (encoded) {
        ++benchmarkFrameIndex;
    }
    return encoded;
}

/// Waits for one bounded batch fence, not individual frames, and drains only available elapsed-time queries.
/// Throughput includes this completion wait. A failed or timed-out fence fails the benchmark.
bool OpenGLParticleRenderer::finishBenchmarkBatch()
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
        const auto fenceStatus = juce::gl::glClientWaitSync(fence.get(), 0, waitNanoseconds);
        if (fenceStatus == juce::gl::GL_ALREADY_SIGNALED || fenceStatus == juce::gl::GL_CONDITION_SATISFIED) {
            completed = true;
            break;
        }
        if (fenceStatus == juce::gl::GL_WAIT_FAILED) {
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

/// Reads the offscreen target back on the GL thread, with its bottom row first as OpenGL stores it.
juce::Image OpenGLParticleRenderer::readBenchmarkPicture() const
{
    constexpr std::size_t bytesPerPixel = 4;
    const int width = benchmarkOutput.width;
    const int height = benchmarkOutput.height;
    std::vector<juce::uint8> bytes(static_cast<std::size_t>(width) * static_cast<std::size_t>(height) * bytesPerPixel);
    const ScopedParticleBindings bindings;
    juce::gl::glBindFramebuffer(juce::gl::GL_FRAMEBUFFER, benchmarkOutput.framebuffer);
    juce::gl::glReadPixels(0, 0, width, height, juce::gl::GL_RGBA, juce::gl::GL_UNSIGNED_BYTE, bytes.data());
    juce::Image picture(juce::Image::RGB, width, height, false, juce::SoftwareImageType());
    juce::Image::BitmapData pixels(picture, juce::Image::BitmapData::writeOnly);
    for (std::size_t index = 0; index + bytesPerPixel <= bytes.size(); index += bytesPerPixel) {
        const int pixel = static_cast<int>(index / bytesPerPixel);
        pixels.setPixelColour(
            pixel % width, height - 1 - (pixel / width), juce::Colour(bytes[index], bytes[index + 1], bytes[index + 2])
        );
    }
    return picture;
}

/// Transfers resolved samples to the harness outside the per-frame CPU timing interval, on the GL thread.
std::vector<ParticleBenchmarkGpuSample> OpenGLParticleRenderer::takeBenchmarkGpuSamples()
{
    auto samples = std::move(benchmarkGpuSamples);
    benchmarkGpuSamples.clear();
    benchmarkGpuSamples.reserve(timerQueries.size());
    return samples;
}
#endif

/// Frees cached uniforms before their programs, then buffers, vertex arrays, render targets and timer queries.
/// Only called on the OpenGL thread with the owning context current. Invalidates the reported GPU time as well.
void OpenGLParticleRenderer::releaseResources()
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
    releaseTargets();
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
    releaseRenderTarget(benchmarkOutput);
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
    failedTargetSize.reset();
    status.gpuMilliseconds = -1.0;
    ready = false;
}

/// Frees the accumulation target, the glow chain, and the solid field on the GL thread with the context current.
/// The next frame creates them again at the plot size.
void OpenGLParticleRenderer::releaseTargets()
{
    releaseRenderTarget(accumulation);
    for (auto& level : bloomLevels) {
        releaseRenderTarget(level);
    }
    releaseRenderTarget(solidField);
}

/// Returns whether a context can run the renderer: desktop OpenGL 3.3 or newer with shaders
/// and every entry point the renderer calls.
/// Kept free of GL calls, so the decision can be tested without a context.
bool supportsParticleRendering(const ParticleContextCapabilities& capabilities)
{
    constexpr int requiredMajor {3};
    constexpr int requiredMinor {3};
    const bool versionSupported = capabilities.majorVersion > requiredMajor
        || (capabilities.majorVersion == requiredMajor && capabilities.minorVersion >= requiredMinor);
    return capabilities.desktopOpenGL && capabilities.shadersAvailable && versionSupported
        && capabilities.requiredFunctionsLoaded;
}
}  // namespace esgrove::plugin_shared
