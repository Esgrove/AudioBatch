/// Declares OpenGLParticleRenderer, which draws the passes of the particle picture with OpenGL.
/// It draws on JUCE's OpenGL thread, under the components of the surface, which JUCE paints over the GL picture.

#pragma once

#include "plugin-shared/ui/gl/OpenGLParticleTargets.h"
#include "plugin-shared/ui/particles/ParticleBenchmark.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticlePresenter.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"

#include <juce_gui_basics/juce_gui_basics.h>
#include <juce_opengl/juce_opengl.h>

#include <array>
#include <cstddef>
#include <memory>
#include <optional>
#include <vector>

namespace esgrove::plugin_shared
{
#if defined(JUCE_DEBUG) || defined(IMAGE_CONTROL_RENDER_BENCHMARK)
/// Delayed query storage. The benchmark holds a bounded batch while the editor retains its short debug ring.
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
constexpr std::size_t PARTICLE_TIMER_QUERY_COUNT {32};
#else
constexpr std::size_t PARTICLE_TIMER_QUERY_COUNT {4};
#endif
#endif

/// Cached locations for the particle program, valid only for that linked program and its context.
struct ParticleUniforms {
    explicit ParticleUniforms(const juce::OpenGLShaderProgram& program);

    /// Core spread in physical pixels, updated for the display scale.
    juce::OpenGLShaderProgram::Uniform coreSigma;
    /// Halo spread in physical pixels, updated for the display scale.
    juce::OpenGLShaderProgram::Uniform haloSigma;
    /// Constant halo brightness relative to the core.
    juce::OpenGLShaderProgram::Uniform haloWeight;
    /// Haze spread in physical pixels, updated for the display scale.
    juce::OpenGLShaderProgram::Uniform hazeSigma;
    /// Maximum horizontal spread in physical pixels, updated for the display scale.
    juce::OpenGLShaderProgram::Uniform maxSigma;
    /// Constant sprite reach in spreads.
    juce::OpenGLShaderProgram::Uniform reach;
    /// Current accumulation dimensions in physical pixels.
    juce::OpenGLShaderProgram::Uniform targetSize;
};

/// Cached locations for a downsampling pass, valid only for its linked program and context.
struct ParticleDownsampleUniforms {
    explicit ParticleDownsampleUniforms(const juce::OpenGLShaderProgram& program);

    /// Constant texture unit for the source image.
    juce::OpenGLShaderProgram::Uniform source;
    /// Inverse source dimensions, updated for each glow-chain level.
    juce::OpenGLShaderProgram::Uniform sourceTexel;
};

/// Cached locations for an upsampling pass, valid only for its linked program and context.
struct ParticleUpsampleUniforms {
    explicit ParticleUpsampleUniforms(const juce::OpenGLShaderProgram& program);

    /// Constant filter spread in source texels.
    juce::OpenGLShaderProgram::Uniform radius;
    /// Constant texture unit for the source image.
    juce::OpenGLShaderProgram::Uniform source;
    /// Inverse source dimensions, updated for each glow-chain level.
    juce::OpenGLShaderProgram::Uniform sourceTexel;
};

/// Cached locations for the composite program, valid only for that linked program and context.
struct ParticleCompositeUniforms {
    explicit ParticleCompositeUniforms(const juce::OpenGLShaderProgram& program);

    /// Constant texture unit for the accumulated particles.
    juce::OpenGLShaderProgram::Uniform accumulation;
    /// Constant texture unit for the glow.
    juce::OpenGLShaderProgram::Uniform bloom;
    /// Constant texture unit for the solid density field.
    juce::OpenGLShaderProgram::Uniform field;

    /// Plot corner radius in physical pixels, updated for the display scale.
    juce::OpenGLShaderProgram::Uniform cornerRadius;
    /// Current solid density field dimensions.
    juce::OpenGLShaderProgram::Uniform fieldSize;
    /// Outline width in physical pixels, updated for the display scale.
    juce::OpenGLShaderProgram::Uniform outlineWidth;
    /// Plot origin in the current framebuffer.
    juce::OpenGLShaderProgram::Uniform plotOrigin;
    /// Plot dimensions in physical pixels.
    juce::OpenGLShaderProgram::Uniform plotSize;

    /// Particle exposure, zero when rendering only the background.
    juce::OpenGLShaderProgram::Uniform exposure;
    /// Glow strength, updated for the render mode.
    juce::OpenGLShaderProgram::Uniform glowStrength;
    /// Whether solid layers are selected for this pass.
    juce::OpenGLShaderProgram::Uniform solid;

    /// Constant plot background colour.
    juce::OpenGLShaderProgram::Uniform background;
    /// Constant solid density gain.
    juce::OpenGLShaderProgram::Uniform fieldGain;
    /// Constant highlight colour curve.
    juce::OpenGLShaderProgram::Uniform highlight;
    /// Constant brightness thresholds for sharp traces over the solid layers.
    juce::OpenGLShaderProgram::Uniform solidHighlight;

    /// Constant layer opacities.
    juce::OpenGLShaderProgram::Uniform layerAlphas;
    /// Constant layer density thresholds.
    juce::OpenGLShaderProgram::Uniform layerLevels;
    /// Constant layer outline brightnesses.
    juce::OpenGLShaderProgram::Uniform outlineStrengths;
};

/// What a newly created OpenGL context offers, read on the GL thread before any renderer resource is created.
struct ParticleContextCapabilities {
    /// Whether the context is desktop OpenGL rather than OpenGL ES.
    bool desktopOpenGL {false};
    /// Whether JUCE found a usable shading language on the context.
    bool shadersAvailable {false};
    /// Major version of the created context.
    int majorVersion {0};
    /// Minor version of the created context.
    int minorVersion {0};
    /// Whether every OpenGL 3.3 entry point the renderer calls was loaded.
    bool requiredFunctionsLoaded {false};
};

/// Draws particles with OpenGL, in the passes that ParticleRenderer describes.
/// The OpenGLRenderer callbacks run on JUCE's OpenGL thread and take their work from the queue.
class OpenGLParticleRenderer final : public juce::OpenGLRenderer
{
public:
    OpenGLParticleRenderer(
        juce::OpenGLContext& context,
        ParticleQueue& particleQueue,
        ParticleStatus& particleStatus,
        const ParticleRendererStyle& style
    );

    ~OpenGLParticleRenderer() override;

    OpenGLParticleRenderer(const OpenGLParticleRenderer&) = delete;
    OpenGLParticleRenderer(OpenGLParticleRenderer&&) = delete;
    OpenGLParticleRenderer& operator=(const OpenGLParticleRenderer&) = delete;
    OpenGLParticleRenderer& operator=(OpenGLParticleRenderer&&) = delete;

#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
    [[nodiscard]] static ParticleBenchmarkDevice benchmarkDevice();
#endif

#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
    [[nodiscard]] juce::Image readBenchmarkPicture() const;
    [[nodiscard]] std::vector<ParticleBenchmarkGpuSample> takeBenchmarkGpuSamples();
    [[nodiscard]] bool drawBenchmarkFrame();
    [[nodiscard]] bool finishBenchmarkBatch();
    [[nodiscard]] bool prepareBenchmark(int physicalWidth, int physicalHeight, float scale, bool gpuTiming);
#endif

    void newOpenGLContextCreated() override;
    void openGLContextClosing() override;
    void renderOpenGL() override;

private:
    [[nodiscard]] bool createPrograms();
    [[nodiscard]] bool renderFrame(float scale, std::optional<juce::Rectangle<int>> physicalPlot);
    [[nodiscard]] bool resizeTargets(int width, int height);

    void drawBloom(bool solid);
    void drawComposite(juce::Rectangle<int> plotViewport, float exposure, bool solid, float scale);
    void drawParticles(float scale);
    void fade(double seconds, double persistenceSeconds);
    void measureGpuTimeBegin();
    void measureGpuTimeEnd();
    void releaseResources();
    void releaseTargets();

    /// The context this renderer is attached to, owned by the editor.
    juce::OpenGLContext& openGLContext;
    /// Hands over the work of each frame.
    ParticleQueue& queue;
    /// Receives the frame count, the GPU time, and whether drawing works.
    ParticleStatus& status;
    /// The look the owning plugin chose.
    const ParticleRendererStyle rendererStyle;

    /// The work of the current frame, whose memory the queue reuses.
    ParticleWork work;

    /// Draws the particles as Gaussian sprites.
    std::unique_ptr<juce::OpenGLShaderProgram> particleProgram;
    /// Multiplies the accumulated picture by the fade.
    std::unique_ptr<juce::OpenGLShaderProgram> fadeProgram;
    /// Halves a picture with a 13-tap filter, for the glow chain.
    std::unique_ptr<juce::OpenGLShaderProgram> downsampleProgram;
    /// Doubles a picture with a tent filter and adds it to the next larger level of the glow chain.
    std::unique_ptr<juce::OpenGLShaderProgram> upsampleProgram;
    /// Tone maps the picture and its glow into the plot.
    std::unique_ptr<juce::OpenGLShaderProgram> compositeProgram;

    // Cached uniforms follow their programs so they are destroyed first.
    // releaseResources clears both groups while their context is current.
    /// Linked locations for the particle shader.
    std::unique_ptr<ParticleUniforms> particleUniforms;
    /// Linked locations for glow downsampling.
    std::unique_ptr<ParticleDownsampleUniforms> downsampleUniforms;
    /// Linked locations for glow upsampling.
    std::unique_ptr<ParticleUpsampleUniforms> upsampleUniforms;
    /// Linked locations for the tone-mapped composite.
    std::unique_ptr<ParticleCompositeUniforms> compositeUniforms;

    /// Vertex array with the sprite corners and the particle instances.
    GLuint particleVertexArray {0};
    /// Empty vertex array for the full-screen passes, which make their triangle from the vertex index.
    GLuint screenVertexArray {0};
    /// The four corners of a sprite.
    GLuint cornerBuffer {0};
    /// The particles of the current frame, one instance each.
    GLuint instanceBuffer {0};

    /// The accumulated particles at the plot's physical size.
    ParticleRenderTarget accumulation;
    /// The glow chain, each level half the size of the one before.
    std::array<ParticleRenderTarget, PARTICLE_BLOOM_LEVEL_COUNT> bloomLevels;
    /// Density field of the solid layers, copied from one glow-chain level before adding its smaller levels.
    ParticleRenderTarget solidField;
    /// Physical plot size whose render targets could not be created, empty while none failed.
    /// The renderer retries once the plot changes size, so a size that fits restores the picture.
    std::optional<juce::Point<int>> failedTargetSize;

#if defined(JUCE_DEBUG) || defined(IMAGE_CONTROL_RENDER_BENCHMARK)
    /// GPU timer queries in flight, read later only after availability is confirmed.
    std::array<GLuint, PARTICLE_TIMER_QUERY_COUNT> timerQueries {};
    /// Whether each query still has an unread result.
    std::array<bool, PARTICLE_TIMER_QUERY_COUNT> pendingTimerQueries {};
    /// Next timer query to start.
    std::size_t nextTimerQuery {0};
    /// Whether this frame successfully acquired a free timer query.
    bool timerQueryActive {false};
#endif
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
    /// Explicit offscreen composite target, owned and used only on the context's GL thread.
    ParticleRenderTarget benchmarkOutput;
    /// Completed query values, consumed after a bounded batch completes.
    std::vector<ParticleBenchmarkGpuSample> benchmarkGpuSamples;
    /// Original frame identity for each pending query.
    std::array<std::size_t, PARTICLE_TIMER_QUERY_COUNT> benchmarkQueryFrames {};
    /// Frame index within the current benchmark phase.
    std::size_t benchmarkFrameIndex {0};
    /// Physical-to-logical scale independent of the native helper window's display.
    float benchmarkScale {1.0F};
    /// Release timing is opt-in for the isolated benchmark executable only.
    bool benchmarkGpuTiming {false};
#endif

    /// Whether the GL resources exist.
    bool ready {false};
};

[[nodiscard]] bool supportsParticleRendering(const ParticleContextCapabilities& capabilities);
}  // namespace esgrove::plugin_shared
