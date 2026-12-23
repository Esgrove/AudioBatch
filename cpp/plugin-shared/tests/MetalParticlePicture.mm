/// Implements OffscreenParticles with the Metal passes.

#include "plugin-shared/tests/ParticlePictureSupport.h"
#include "plugin-shared/ui/particles/metal/MetalParticlePasses.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#import <Metal/Metal.h>

#include <cstddef>
#include <memory>
#include <optional>
#include <utility>

namespace esgrove::plugin_shared::test
{
namespace
{
/// Draws each frame into a texture of its own and reads that back.
class OffscreenMetalParticles final : public OffscreenParticles
{
public:
    OffscreenMetalParticles(id<MTLDevice> metalDevice, const ParticleRendererStyle& style) :
        device(metalDevice),
        commandQueue([metalDevice newCommandQueue]),
        passes(metalDevice, style)
    {}

    ~OffscreenMetalParticles() override = default;

    OffscreenMetalParticles(const OffscreenMetalParticles&) = delete;
    OffscreenMetalParticles(OffscreenMetalParticles&&) = delete;
    OffscreenMetalParticles& operator=(const OffscreenMetalParticles&) = delete;
    OffscreenMetalParticles& operator=(OffscreenMetalParticles&&) = delete;

    /// Returns whether the passes compiled.
    [[nodiscard]] bool isReady() const noexcept
    {
        return passes.isReady();
    }

    /// Draws one frame, waits for the GPU, and swaps the blue and red channels of the pixels it reads.
    [[nodiscard]] std::optional<ParticlePicture> draw(
        const ParticleWork& work,
        const int width,
        const int height,
        const float scale
    ) override
    {
        if (!passes.resize(width, height)) {
            return std::nullopt;
        }
        auto* descriptor = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:METAL_PARTICLE_OUTPUT_FORMAT
                                                                              width:static_cast<NSUInteger>(width)
                                                                             height:static_cast<NSUInteger>(height)
                                                                          mipmapped:NO];
        descriptor.storageMode = MTLStorageModeShared;
        descriptor.usage = MTLTextureUsageRenderTarget;
        id<MTLTexture> output = [device newTextureWithDescriptor:descriptor];
        id<MTLCommandBuffer> commands = [commandQueue commandBuffer];
        passes.encode(commands, work, scale, output);
        [commands commit];
        [commands waitUntilCompleted];
        if (commands.status != MTLCommandBufferStatusCompleted) {
            return std::nullopt;
        }

        ParticlePicture picture {.pixels = {}, .width = width, .height = height};
        picture.pixels.resize(static_cast<std::size_t>(width) * static_cast<std::size_t>(height));
        [output getBytes:picture.pixels.data()
             bytesPerRow:static_cast<NSUInteger>(width) * sizeof(ParticlePixel)
              fromRegion:MTLRegionMake2D(0, 0, static_cast<NSUInteger>(width), static_cast<NSUInteger>(height))
             mipmapLevel:0];
        for (auto& pixel : picture.pixels) {
            std::swap(pixel[0], pixel[2]);
        }
        return picture;
    }

private:
    id<MTLDevice> device;
    id<MTLCommandQueue> commandQueue;
    MetalParticlePasses passes;
};
}  // namespace

/// Creates the Metal passes on the default device.
std::unique_ptr<OffscreenParticles> createOffscreenParticles(const ParticleRendererStyle& style)
{
    id<MTLDevice> device = MTLCreateSystemDefaultDevice();
    if (device == nil) {
        return nullptr;
    }
    auto particles = std::make_unique<OffscreenMetalParticles>(device, style);
    return particles->isReady() ? std::move(particles) : nullptr;
}
}  // namespace esgrove::plugin_shared::test
