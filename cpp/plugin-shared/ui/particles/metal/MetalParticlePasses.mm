/// Implements MetalParticlePasses: the pipelines, the float textures, and the passes of one frame.
/// The clear, the fade, and the particles share one render pass, so the GPU blends them in its tile memory
/// and writes the accumulated picture out once.
/// The particles add up in linear light, and the composite encodes the result as sRGB for the display.

#include "plugin-shared/ui/particles/metal/MetalParticlePasses.h"

#include "plugin-shared/ui/gl/Particle.h"
#include "plugin-shared/ui/particles/metal/ParticleShaderInputs.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#include "plugin-shared/ui/Theme.h"
#include "PluginMetalShadersData.h"
#include <dispatch/dispatch.h>
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <simd/simd.h>

#include <juce_graphics/juce_graphics.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstring>
#include <utility>

namespace esgrove::plugin_shared
{
namespace
{
/// Format of the pictures between the passes, whose linear energies go far above 1.
constexpr MTLPixelFormat PICTURE_FORMAT {MTLPixelFormatRGBA16Float};
/// Largest width and height of a texture on every Apple GPU that macOS 15 supports.
constexpr int MAX_TEXTURE_SIZE {16'384};
/// Smallest instance buffer, in particles, so growing content does not reallocate on every frame.
constexpr std::size_t MIN_INSTANCE_CAPACITY {4096};
/// Corners of a sprite and of the triangle that covers a target.
constexpr NSUInteger SPRITE_CORNERS {4};
constexpr NSUInteger SCREEN_CORNERS {3};

/// Floats of one ParticleInstance in particles.metal, which has the layout of Particle.
constexpr std::size_t INSTANCE_FLOATS {9};
static_assert(sizeof(Particle) == INSTANCE_FLOATS * sizeof(float));

/// How a pass combines its colour with what the target holds.
struct Blending {
    MTLBlendFactor source {MTLBlendFactorOne};
    MTLBlendFactor destination {MTLBlendFactorZero};
};

constexpr Blending REPLACE {};
constexpr Blending ADD {.source = MTLBlendFactorOne, .destination = MTLBlendFactorOne};
constexpr Blending SCALE_BY_BLEND_COLOUR {.source = MTLBlendFactorZero, .destination = MTLBlendFactorBlendColor};
constexpr Blending COVER {.source = MTLBlendFactorSourceAlpha, .destination = MTLBlendFactorOneMinusSourceAlpha};

/// Loads the shader library that the build embeds.
id<MTLLibrary> loadLibrary(id<MTLDevice> device)
{
    // The bytes live as long as the plugin's binary, so the empty destructor leaves them alone.
    const dispatch_data_t data = dispatch_data_create(
        PluginMetalShadersData::particles_metallib,
        static_cast<std::size_t>(PluginMetalShadersData::particles_metallibSize),
        nullptr,
        ^{
        }
    );
    NSError* error = nil;
    id<MTLLibrary> library = [device newLibraryWithData:data error:&error];
    if (library == nil) {
        DBG("Particle shader library: " << juce::String::fromUTF8(error.localizedDescription.UTF8String));
    }
    return library;
}

/// Compiles one pass, or returns nil when that fails.
/// Blending leaves the alpha of the target alone, so an opaque picture stays opaque under translucent edges.
id<MTLRenderPipelineState> makePipeline(
    id<MTLLibrary> library,
    NSString* vertexName,
    NSString* fragmentName,
    const MTLPixelFormat format,
    const Blending blending
)
{
    auto* descriptor = [[MTLRenderPipelineDescriptor alloc] init];
    descriptor.label = fragmentName;
    descriptor.vertexFunction = [library newFunctionWithName:vertexName];
    descriptor.fragmentFunction = [library newFunctionWithName:fragmentName];
    if (descriptor.vertexFunction == nil || descriptor.fragmentFunction == nil) {
        return nil;
    }
    auto* attachment = descriptor.colorAttachments[0];
    attachment.pixelFormat = format;
    attachment.blendingEnabled = blending.source != MTLBlendFactorOne || blending.destination != MTLBlendFactorZero;
    attachment.sourceRGBBlendFactor = blending.source;
    attachment.destinationRGBBlendFactor = blending.destination;
    attachment.sourceAlphaBlendFactor = MTLBlendFactorZero;
    attachment.destinationAlphaBlendFactor = MTLBlendFactorOne;
    NSError* error = nil;
    id<MTLRenderPipelineState> pipeline = [library.device newRenderPipelineStateWithDescriptor:descriptor error:&error];
    if (pipeline == nil) {
        DBG("Particle pipeline: " << juce::String::fromUTF8(error.localizedDescription.UTF8String));
    }
    return pipeline;
}

/// Compiles every pass.
MetalParticlePipelines makePipelines(id<MTLDevice> device)
{
    id<MTLLibrary> library = loadLibrary(device);
    if (library == nil) {
        return {};
    }
    const auto onScreen = [&](NSString* fragmentName, const MTLPixelFormat format, const Blending blending) {
        return makePipeline(library, @"screenVertex", fragmentName, format, blending);
    };
    return {
        .background = onScreen(@"backgroundFragment", METAL_PARTICLE_OUTPUT_FORMAT, COVER),
        .composite = onScreen(@"compositeFragment", METAL_PARTICLE_OUTPUT_FORMAT, COVER),
        .compositeSolid = onScreen(@"compositeSolidFragment", METAL_PARTICLE_OUTPUT_FORMAT, COVER),
        .copy = onScreen(@"copyFragment", PICTURE_FORMAT, REPLACE),
        .downsample = onScreen(@"downsampleFragment", PICTURE_FORMAT, REPLACE),
        .fade = onScreen(@"fadeFragment", PICTURE_FORMAT, SCALE_BY_BLEND_COLOUR),
        .particle = makePipeline(library, @"particleVertex", @"particleFragment", PICTURE_FORMAT, ADD),
        .upsample = onScreen(@"upsampleFragment", PICTURE_FORMAT, ADD),
    };
}

/// Creates a picture that only the GPU reads and writes, or returns nil when that fails.
id<MTLTexture> makePicture(id<MTLDevice> device, const int width, const int height)
{
    auto* descriptor = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:PICTURE_FORMAT
                                                                          width:static_cast<NSUInteger>(width)
                                                                         height:static_cast<NSUInteger>(height)
                                                                      mipmapped:NO];
    descriptor.storageMode = MTLStorageModePrivate;
    descriptor.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
    return [device newTextureWithDescriptor:descriptor];
}

/// Starts a render pass into a texture, which stores what it draws.
id<MTLRenderCommandEncoder> beginPass(
    id<MTLCommandBuffer> commands,
    id<MTLTexture> target,
    const MTLLoadAction loadAction,
    const MTLClearColor clearColour = MTLClearColorMake(0.0, 0.0, 0.0, 0.0)
)
{
    auto* descriptor = [MTLRenderPassDescriptor renderPassDescriptor];
    auto* attachment = descriptor.colorAttachments[0];
    attachment.texture = target;
    attachment.loadAction = loadAction;
    attachment.storeAction = MTLStoreActionStore;
    attachment.clearColor = clearColour;
    return [commands renderCommandEncoderWithDescriptor:descriptor];
}

/// Draws the triangle that covers the target.
void drawScreen(id<MTLRenderCommandEncoder> encoder)
{
    [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:SCREEN_CORNERS];
}

/// Returns the size of a texture as shaders take it.
simd_float2 sizeOf(id<MTLTexture> texture)
{
    return simd_make_float2(static_cast<float>(texture.width), static_cast<float>(texture.height));
}

/// Returns the values of a colour or of four layers as shaders take them.
simd_float4 vectorOf(const std::array<float, PARTICLE_SOLID_LAYER_COUNT>& values)
{
    return simd_make_float4(values[0], values[1], values[2], values[3]);
}

/// Reads one picture of the glow chain and draws it into another with a filter.
void encodeFilter(
    id<MTLCommandBuffer> commands,
    id<MTLRenderPipelineState> pipeline,
    id<MTLTexture> source,
    id<MTLTexture> target,
    const MTLLoadAction loadAction
)
{
    const ParticleFilterInputs inputs {.sourceTexel = 1.0F / sizeOf(source), .radius = PARTICLE_UPSAMPLE_RADIUS};
    id<MTLRenderCommandEncoder> encoder = beginPass(commands, target, loadAction);
    [encoder setRenderPipelineState:pipeline];
    [encoder setFragmentTexture:source atIndex:0];
    [encoder setFragmentBytes:&inputs length:sizeof(inputs) atIndex:0];
    drawScreen(encoder);
    [encoder endEncoding];
}
}  // namespace

/// Compiles the passes, which isReady reports on.
MetalParticlePasses::MetalParticlePasses(id<MTLDevice> metalDevice, const ParticleRendererStyle& style) :
    device(metalDevice),
    freeInstanceBuffers(dispatch_semaphore_create(0)),
    pipelines(makePipelines(metalDevice)),
    rendererStyle(style),
    ready(
        pipelines.background != nil && pipelines.composite != nil && pipelines.compositeSolid != nil
        && pipelines.copy != nil && pipelines.downsample != nil && pipelines.fade != nil && pipelines.particle != nil
        && pipelines.upsample != nil
    )
{
    // A semaphore must not hold less than its initial count when it is released,
    // so it starts from zero to allow releasing it while frames are still running.
    for (std::size_t index = 0; index < instanceBuffers.size(); ++index) {
        dispatch_semaphore_signal(freeInstanceBuffers);
    }
}

/// Returns whether the device compiled every pass.
bool MetalParticlePasses::isReady() const noexcept
{
    return ready;
}

/// Creates the pictures of a plot size in physical pixels. Returns false when the device cannot.
/// The next frame scales the accumulated picture into the new size, so resizing the window keeps what is shown.
/// After a failure the passes keep the previous size, and only another size is tried.
bool MetalParticlePasses::resize(const int width, const int height)
{
    if (targets.accumulation != nil && targets.accumulation.width == static_cast<NSUInteger>(width)
        && targets.accumulation.height == static_cast<NSUInteger>(height))
    {
        return true;
    }
    const juce::Point size {width, height};
    if (failedSize == size) {
        return false;
    }
    failedSize = size;
    if (width < 1 || height < 1 || width > MAX_TEXTURE_SIZE || height > MAX_TEXTURE_SIZE) {
        return false;
    }

    MetalParticleTargets resized;
    resized.accumulation = makePicture(device, width, height);
    bool complete = resized.accumulation != nil;
    int levelWidth = width;
    int levelHeight = height;
    for (auto& level : resized.bloomLevels) {
        levelWidth = std::max(1, levelWidth / 2);
        levelHeight = std::max(1, levelHeight / 2);
        level = makePicture(device, levelWidth, levelHeight);
        complete = complete && level != nil;
    }
    if (!complete) {
        return false;
    }
    id<MTLTexture> fieldLevel = resized.bloomLevels.at(PARTICLE_SOLID_FIELD_LEVEL);
    resized.solidField = makePicture(device, static_cast<int>(fieldLevel.width), static_cast<int>(fieldLevel.height));
    if (resized.solidField == nil) {
        return false;
    }

    // A second change before the next frame keeps the picture that was last drawn.
    if (accumulated) {
        previousAccumulation = targets.accumulation;
        accumulated = false;
    }
    targets = std::move(resized);
    failedSize.reset();
    return true;
}

/// Encodes one frame into a texture of the size that resize last accepted, in METAL_PARTICLE_OUTPUT_FORMAT.
/// The scale is the number of physical pixels per logical pixel of the surface.
/// Waits while the GPU still reads the particles of too many earlier frames, so the caller must commit every buffer.
void MetalParticlePasses::encode(
    id<MTLCommandBuffer> commands,
    const ParticleWork& work,
    const float surfaceScale,
    id<MTLTexture> output
)
{
    jassert(ready && output.width == targets.accumulation.width && output.height == targets.accumulation.height);
    const bool solid = work.frame.mode == ParticleRenderMode::solid;
    const bool drawsParticles = solid || work.frame.mode == ParticleRenderMode::particles;
    const float scale = surfaceScale * work.frame.sizeScale;
    encodeAccumulation(commands, work, drawsParticles, scale);
    if (drawsParticles) {
        encodeGlow(commands, solid);
    }
    encodeComposite(commands, work.frame.mode, scale, output);
}

/// Copies the particles of a frame into memory that the GPU reads, or returns nil when there are none.
/// The memory is free again when the command buffer has finished.
id<MTLBuffer> MetalParticlePasses::uploadParticles(id<MTLCommandBuffer> commands, const ParticleWork& work)
{
    if (work.particles.empty()) {
        return nil;
    }
    dispatch_semaphore_t semaphore = freeInstanceBuffers;
    dispatch_semaphore_wait(semaphore, DISPATCH_TIME_FOREVER);
    [commands addCompletedHandler:^(id<MTLCommandBuffer>) {
        dispatch_semaphore_signal(semaphore);
    }];
    auto& buffer = instanceBuffers.at(nextInstanceBuffer);
    nextInstanceBuffer = (nextInstanceBuffer + 1) % instanceBuffers.size();
    const std::size_t bytes = work.particles.size() * sizeof(Particle);
    if (buffer == nil || buffer.length < bytes) {
        const std::size_t capacity = std::max(work.particles.size() + work.particles.size() / 2, MIN_INSTANCE_CAPACITY);
        buffer = [device newBufferWithLength:capacity * sizeof(Particle)
                                     options:MTLResourceStorageModeShared | MTLResourceCPUCacheModeWriteCombined];
        if (buffer == nil) {
            return nil;
        }
    }
    std::memcpy(buffer.contents, work.particles.data(), bytes);
    return buffer;
}

/// Brings the accumulated picture up to date in one render pass:
/// starts it empty or from the picture of the previous plot size, fades it by the time
/// that passed with the persistence as time constant, and adds the particles as sprites.
/// Their sizes are in logical pixels times the scale, so they look the same on every display.
/// Without particles to draw it only carries out a clear or a resize.
void MetalParticlePasses::encodeAccumulation(
    id<MTLCommandBuffer> commands,
    const ParticleWork& work,
    const bool drawsParticles,
    const float scale
)
{
    if (work.clear) {
        previousAccumulation = nil;
        accumulated = false;
    }
    const bool fades = drawsParticles && (accumulated || previousAccumulation != nil) && work.frame.fadeSeconds > 0.0;
    id<MTLBuffer> instances = drawsParticles ? uploadParticles(commands, work) : nil;
    if (accumulated && !fades && instances == nil) {
        return;
    }

    MTLLoadAction loadAction = MTLLoadActionLoad;
    if (!accumulated) {
        loadAction = previousAccumulation != nil ? MTLLoadActionDontCare : MTLLoadActionClear;
    }
    id<MTLRenderCommandEncoder> encoder = beginPass(commands, targets.accumulation, loadAction);
    if (previousAccumulation != nil) {
        [encoder setRenderPipelineState:pipelines.copy];
        [encoder setFragmentTexture:previousAccumulation atIndex:0];
        drawScreen(encoder);
        previousAccumulation = nil;
    }
    accumulated = true;
    if (fades) {
        const auto factor = static_cast<float>(std::exp(-work.frame.fadeSeconds / work.frame.persistenceSeconds));
        [encoder setRenderPipelineState:pipelines.fade];
        [encoder setBlendColorRed:factor green:factor blue:factor alpha:factor];
        drawScreen(encoder);
    }
    if (instances != nil) {
        const ParticleSpriteInputs inputs {
            .targetSize = sizeOf(targets.accumulation),
            .coreSigma = PARTICLE_CORE_SIGMA_PIXELS * scale,
            .maxSigma = PARTICLE_MAX_SIGMA_PIXELS * scale,
            .haloSigma = PARTICLE_HALO_SIGMA_PIXELS * scale,
            .hazeSigma = PARTICLE_HAZE_SIGMA_PIXELS * scale,
            .reach = PARTICLE_SPRITE_REACH_SIGMAS,
            .haloWeight = rendererStyle.haloWeight,
        };
        [encoder setRenderPipelineState:pipelines.particle];
        [encoder setVertexBuffer:instances offset:0 atIndex:0];
        [encoder setVertexBytes:&inputs length:sizeof(inputs) atIndex:1];
        [encoder setFragmentBytes:&inputs length:sizeof(inputs) atIndex:1];
        [encoder drawPrimitives:MTLPrimitiveTypeTriangleStrip
                    vertexStart:0
                    vertexCount:SPRITE_CORNERS
                  instanceCount:work.particles.size()];
    }
    [encoder endEncoding];
}

/// Tone maps the accumulated picture and its glow into the plot, over the plot background,
/// as particles or as stacked solid layers with outlines under the strongest particles.
/// The other modes draw only the background. The panel colour shows outside the rounded corners of the plot.
void MetalParticlePasses::encodeComposite(
    id<MTLCommandBuffer> commands,
    const ParticleRenderMode mode,
    const float scale,
    id<MTLTexture> output
) const
{
    const bool solid = mode == ParticleRenderMode::solid;
    const auto background = juce::Colour(PLOT_BACKGROUND);
    // The glow chain adds up one blurred copy per level, so its strength is shared between them.
    const float glowPerLevel = rendererStyle.glowStrength / static_cast<float>(PARTICLE_BLOOM_LEVEL_COUNT);
    const ParticleCompositeInputs inputs {
        .layerAlphas = vectorOf(PARTICLE_SOLID_LAYER_ALPHAS),
        .layerLevels = vectorOf(rendererStyle.solidLayerLevels),
        .outlineStrengths = vectorOf(PARTICLE_SOLID_OUTLINE_STRENGTHS),
        .background = simd_make_float3(background.getFloatRed(), background.getFloatGreen(), background.getFloatBlue()),
        .highlight = simd_make_float3(PARTICLE_HIGHLIGHT_START, PARTICLE_HIGHLIGHT_END, rendererStyle.highlightMix),
        .fieldSize = sizeOf(targets.solidField),
        .plotSize = sizeOf(output),
        .solidHighlight = simd_make_float2(PARTICLE_SOLID_HIGHLIGHT_START, PARTICLE_SOLID_HIGHLIGHT_END),
        .cornerRadius = rendererStyle.plotCornerRadius * scale,
        .exposure = rendererStyle.exposure,
        .fieldGain = PARTICLE_SOLID_FIELD_GAIN,
        .glowStrength = solid ? glowPerLevel * PARTICLE_SOLID_GLOW_SHARE : glowPerLevel,
        .outlineWidth = PARTICLE_SOLID_OUTLINE_PIXELS * scale,
    };
    const auto panel = juce::Colour(activePalette().panel);
    id<MTLRenderCommandEncoder> encoder = beginPass(
        commands,
        output,
        MTLLoadActionClear,
        MTLClearColorMake(
            static_cast<double>(panel.getFloatRed()),
            static_cast<double>(panel.getFloatGreen()),
            static_cast<double>(panel.getFloatBlue()),
            1.0
        )
    );
    if (solid) {
        [encoder setRenderPipelineState:pipelines.compositeSolid];
        [encoder setFragmentTexture:targets.solidField atIndex:2];
    } else {
        [encoder
            setRenderPipelineState:mode == ParticleRenderMode::particles ? pipelines.composite : pipelines.background];
    }
    if (solid || mode == ParticleRenderMode::particles) {
        [encoder setFragmentTexture:targets.accumulation atIndex:0];
        [encoder setFragmentTexture:targets.bloomLevels.front() atIndex:1];
    }
    [encoder setFragmentBytes:&inputs length:sizeof(inputs) atIndex:0];
    drawScreen(encoder);
    [encoder endEncoding];
}

/// Builds the glow: halves the picture through the chain, then adds each level back into the one above it,
/// so the first level holds a wide, smooth blur of the particles.
/// When solid, it copies the field level into the solid field between the two,
/// so the layers have only that level's own blur.
void MetalParticlePasses::encodeGlow(id<MTLCommandBuffer> commands, const bool solid) const
{
    id<MTLTexture> source = targets.accumulation;
    for (id<MTLTexture> level : targets.bloomLevels) {
        encodeFilter(commands, pipelines.downsample, source, level, MTLLoadActionDontCare);
        source = level;
    }
    if (solid) {
        id<MTLBlitCommandEncoder> encoder = [commands blitCommandEncoder];
        [encoder copyFromTexture:targets.bloomLevels.at(PARTICLE_SOLID_FIELD_LEVEL) toTexture:targets.solidField];
        [encoder endEncoding];
    }
    for (std::size_t level = targets.bloomLevels.size() - 1; level > 0; --level) {
        encodeFilter(
            commands,
            pipelines.upsample,
            targets.bloomLevels.at(level),
            targets.bloomLevels.at(level - 1),
            MTLLoadActionLoad
        );
    }
}
}  // namespace esgrove::plugin_shared
