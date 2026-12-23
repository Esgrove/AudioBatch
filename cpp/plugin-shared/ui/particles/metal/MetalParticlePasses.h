/// Declares MetalParticlePasses, which draws the passes of the particle picture with Metal into any texture.
/// It knows nothing of windows, threads, or display timing, so the presenter, the tests, and the benchmark share it.

#pragma once

#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#import <Metal/Metal.h>

#include <array>
#include <cstddef>
#include <optional>

#if !__has_feature(objc_arc)
#error "The Metal particle backend needs automatic reference counting"
#endif

namespace esgrove::plugin_shared
{
/// Frames whose particles the GPU may still read while the next one is encoded.
/// The benchmark encodes a whole batch without waiting for the GPU.
#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
constexpr std::size_t METAL_PARTICLE_FRAMES_IN_FLIGHT {32};
#else
constexpr std::size_t METAL_PARTICLE_FRAMES_IN_FLIGHT {3};
#endif
/// Pixel format of the pictures that the passes draw into, which holds encoded sRGB values.
constexpr MTLPixelFormat METAL_PARTICLE_OUTPUT_FORMAT {MTLPixelFormatBGRA8Unorm};

/// The compiled pass of every shader in particles.metal.
struct MetalParticlePipelines {
    /// Draws only the plot background.
    id<MTLRenderPipelineState> background;
    /// Tone maps the particles and their glow into the plot.
    id<MTLRenderPipelineState> composite;
    /// Tone maps the particles as stacked solid layers into the plot.
    id<MTLRenderPipelineState> compositeSolid;
    /// Scales the picture of another plot size.
    id<MTLRenderPipelineState> copy;
    /// Halves a picture with a 13-tap filter, for the glow chain.
    id<MTLRenderPipelineState> downsample;
    /// Multiplies the accumulated picture by the fade.
    id<MTLRenderPipelineState> fade;
    /// Draws the particles as Gaussian sprites.
    id<MTLRenderPipelineState> particle;
    /// Doubles a picture with a tent filter and adds it to the next larger level of the glow chain.
    id<MTLRenderPipelineState> upsample;
};

/// The pictures between the passes, all sized for one plot.
struct MetalParticleTargets {
    /// The accumulated particles at the plot's physical size.
    id<MTLTexture> accumulation;
    /// Density field of the solid layers, copied from one glow chain level before the smaller levels are added to it.
    id<MTLTexture> solidField;
    /// The glow chain, each level half the size of the one before.
    std::array<id<MTLTexture>, PARTICLE_BLOOM_LEVEL_COUNT> bloomLevels {};
};

/// Encodes the frames of one particle picture, which it keeps between them.
/// One thread at a time uses it. The command buffers must run in the order they were encoded.
class MetalParticlePasses final
{
public:
    MetalParticlePasses(id<MTLDevice> metalDevice, const ParticleRendererStyle& style);

    ~MetalParticlePasses() = default;

    MetalParticlePasses(const MetalParticlePasses&) = delete;
    MetalParticlePasses(MetalParticlePasses&&) = delete;
    MetalParticlePasses& operator=(const MetalParticlePasses&) = delete;
    MetalParticlePasses& operator=(MetalParticlePasses&&) = delete;

    [[nodiscard]] bool isReady() const noexcept;
    [[nodiscard]] bool resize(int width, int height);

    void encode(id<MTLCommandBuffer> commands, const ParticleWork& work, float surfaceScale, id<MTLTexture> output);

private:
    [[nodiscard]] id<MTLBuffer> uploadParticles(id<MTLCommandBuffer> commands, const ParticleWork& work);

    void encodeAccumulation(id<MTLCommandBuffer> commands, const ParticleWork& work, bool drawsParticles, float scale);
    void encodeComposite(
        id<MTLCommandBuffer> commands,
        ParticleRenderMode mode,
        float scale,
        id<MTLTexture> output
    ) const;
    void encodeGlow(id<MTLCommandBuffer> commands, bool solid) const;

    /// The device that owns every resource.
    id<MTLDevice> device;
    /// The accumulated picture of the previous plot size, until the next frame scales it into the current one.
    id<MTLTexture> previousAccumulation;
    /// The compiled passes. Empty when one of them failed.
    MetalParticlePipelines pipelines;
    /// The look the owning plugin chose.
    const ParticleRendererStyle rendererStyle;
    /// The pictures of the current plot size.
    MetalParticleTargets targets;

    /// Memory of the particles of each frame in flight.
    std::array<id<MTLBuffer>, METAL_PARTICLE_FRAMES_IN_FLIGHT> instanceBuffers {};
    /// The last frame that reads each of the instance buffers.
    std::array<id<MTLCommandBuffer>, METAL_PARTICLE_FRAMES_IN_FLIGHT> instanceBufferReaders {};
    /// Physical plot size whose targets could not be created, so it is not tried again on every frame.
    std::optional<juce::Point<int>> failedSize;
    /// Instance buffer of the next frame with particles.
    std::size_t nextInstanceBuffer {0};

    /// Whether the accumulated picture has contents that a frame may continue from.
    bool accumulated {false};
    /// Whether every pass was compiled.
    bool ready {false};
};
}  // namespace esgrove::plugin_shared
