/// Implements Direct3DParticlePasses: the device and its states, the float textures and the glow chain,
/// and the passes of one frame.
/// The particles add up in linear light, and the composite encodes the result as sRGB for the display.

#include "plugin-shared/ui/particles/direct3d/Direct3DParticlePasses.h"

#include "plugin-shared/ui/particles/direct3d/Direct3DSupport.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"
#include "plugin-shared/ui/Theme.h"
#include <type_traits>

#include <juce_core/juce_core.h>
#include <juce_graphics/juce_graphics.h>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstring>
#include <optional>
#include <span>
#include <utility>

// Bytecode that the build compiles from the shaders directory. Each header defines one array.
#include "ParticleShaders/CompositeParticlesPixel.h"
#include "ParticleShaders/CompositeSolidPixel.h"
#include "ParticleShaders/CopyPixel.h"
#include "ParticleShaders/DownsamplePixel.h"
#include "ParticleShaders/FadePixel.h"
#include "ParticleShaders/ParticlePixel.h"
#include "ParticleShaders/ParticleVertex.h"
#include "ParticleShaders/ScreenVertex.h"
#include "ParticleShaders/UpsamplePixel.h"

namespace esgrove::plugin_shared
{
namespace
{
/// Format of the glow chain and the solid field.
constexpr DXGI_FORMAT GLOW_FORMAT {DXGI_FORMAT_R16G16B16A16_FLOAT};
/// Smallest instance buffer, in particles.
constexpr std::size_t MIN_INSTANCE_CAPACITY {4096};
/// Bytes of a constant buffer register, which every constant buffer is a multiple of.
constexpr std::size_t CONSTANT_REGISTER_BYTES {16};
/// Corners of a sprite and of the triangle that covers the target.
constexpr UINT SPRITE_VERTEX_COUNT {4};
constexpr UINT SCREEN_VERTEX_COUNT {3};

/// Constants of Particle.hlsl.
struct ParticleConstants {
    std::array<float, 2> targetSize {};
    float coreSigma {0.0F};
    float maxSigma {0.0F};
    float haloSigma {0.0F};
    float hazeSigma {0.0F};
    float reach {PARTICLE_SPRITE_REACH_SIGMAS};
    float haloWeight {0.0F};
};

/// Constants of Glow.hlsl.
struct GlowConstants {
    std::array<float, 2> sourceTexel {};
    float radius {PARTICLE_UPSAMPLE_RADIUS};
    float unused {0.0F};
};

/// Constants of Composite.hlsl.
struct CompositeConstants {
    std::array<float, PARTICLE_SOLID_LAYER_COUNT> layerLevels {};
    std::array<float, PARTICLE_SOLID_LAYER_COUNT> layerAlphas {PARTICLE_SOLID_LAYER_ALPHAS};
    std::array<float, PARTICLE_SOLID_LAYER_COUNT> outlineStrengths {PARTICLE_SOLID_OUTLINE_STRENGTHS};
    std::array<float, 3> background {};
    float exposure {0.0F};
    std::array<float, 3> highlight {};
    float glowStrength {0.0F};
    std::array<float, 2> plotSize {};
    std::array<float, 2> fieldSize {};
    std::array<float, 2> solidHighlight {PARTICLE_SOLID_HIGHLIGHT_START, PARTICLE_SOLID_HIGHLIGHT_END};
    float fieldGain {PARTICLE_SOLID_FIELD_GAIN};
    float cornerRadius {0.0F};
    float outlineWidth {0.0F};
    float reachGain {0.0F};
    std::array<float, 2> unused {};
};

static_assert(sizeof(ParticleConstants) == 2 * CONSTANT_REGISTER_BYTES);
static_assert(sizeof(GlowConstants) == CONSTANT_REGISTER_BYTES);
static_assert(sizeof(CompositeConstants) == 8 * CONSTANT_REGISTER_BYTES);
static_assert(PARTICLE_SOLID_LAYER_COUNT == 4);

/// Describes a field of Particle, which advances once per instance.
constexpr D3D11_INPUT_ELEMENT_DESC particleElement(const char* name, const DXGI_FORMAT format, const std::size_t offset)
{
    return {
        .SemanticName = name,
        .SemanticIndex = 0,
        .Format = format,
        .InputSlot = 0,
        .AlignedByteOffset = static_cast<UINT>(offset),
        .InputSlotClass = D3D11_INPUT_PER_INSTANCE_DATA,
        .InstanceDataStepRate = 1,
    };
}

/// Layout of Particle in the instance buffer.
constexpr std::array PARTICLE_ELEMENTS {
    particleElement("PLACEMENT", DXGI_FORMAT_R32G32B32_FLOAT, offsetof(Particle, x)),
    particleElement("TINT", DXGI_FORMAT_R32G32B32_FLOAT, offsetof(Particle, red)),
    particleElement("SIZE", DXGI_FORMAT_R32_FLOAT, offsetof(Particle, size)),
    particleElement("EMPHASIS", DXGI_FORMAT_R32_FLOAT, offsetof(Particle, emphasis)),
    particleElement("HAZE", DXGI_FORMAT_R32_FLOAT, offsetof(Particle, haze)),
};

/// Returns the texel size of a texture in texture coordinates.
std::array<float, 2> texelOf(const Direct3DParticleTarget& target)
{
    return {1.0F / static_cast<float>(target.width), 1.0F / static_cast<float>(target.height)};
}

/// Creates a buffer that the CPU rewrites before each use. Returns a null pointer on failure.
ComPtr<ID3D11Buffer> createDynamicBuffer(ID3D11Device& device, const std::size_t bytes, const D3D11_BIND_FLAG binding)
{
    const CD3D11_BUFFER_DESC description(
        static_cast<UINT>(bytes), static_cast<UINT>(binding), D3D11_USAGE_DYNAMIC, D3D11_CPU_ACCESS_WRITE
    );
    ComPtr<ID3D11Buffer> buffer;
    if (FAILED(device.CreateBuffer(&description, nullptr, buffer.GetAddressOf()))) {
        buffer.Reset();
    }
    return buffer;
}

/// Replaces the contents of a dynamic buffer without waiting for the GPU, which keeps reading the old contents.
/// Returns false when the memory cannot be mapped, such as after the device is lost.
bool writeBuffer(ID3D11DeviceContext& context, ID3D11Buffer& buffer, const std::span<const std::byte> bytes)
{
    D3D11_MAPPED_SUBRESOURCE mapped {};
    if (FAILED(context.Map(&buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, &mapped))) {
        return false;
    }
    std::memcpy(mapped.pData, bytes.data(), bytes.size());
    context.Unmap(&buffer, 0);
    return true;
}

/// Writes a constant buffer and binds it to both shader stages.
template<typename Constants>
    requires std::is_trivially_copyable_v<Constants>
void useConstants(ID3D11DeviceContext& context, ID3D11Buffer& buffer, const Constants& constants)
{
    static_cast<void>(writeBuffer(context, buffer, std::as_bytes(std::span(&constants, 1))));
    const std::array buffers {&buffer};
    context.VSSetConstantBuffers(0, 1, buffers.data());
    context.PSSetConstantBuffers(0, 1, buffers.data());
}

/// Creates a blend state that uses the same factors for the colour and the alpha. Returns a null pointer on failure.
ComPtr<ID3D11BlendState> createBlend(ID3D11Device& device, const D3D11_RENDER_TARGET_BLEND_DESC& blend)
{
    CD3D11_BLEND_DESC description(D3D11_DEFAULT);
    description.RenderTarget[0] = blend;
    ComPtr<ID3D11BlendState> state;
    if (FAILED(device.CreateBlendState(&description, state.GetAddressOf()))) {
        state.Reset();
    }
    return state;
}

/// Returns whether a texture of a format can be drawn into with blending and read with interpolation.
bool canAccumulateIn(ID3D11Device& device, const DXGI_FORMAT format)
{
    constexpr UINT needed = static_cast<UINT>(D3D11_FORMAT_SUPPORT_TEXTURE2D)
        | static_cast<UINT>(D3D11_FORMAT_SUPPORT_RENDER_TARGET) | static_cast<UINT>(D3D11_FORMAT_SUPPORT_BLENDABLE)
        | static_cast<UINT>(D3D11_FORMAT_SUPPORT_SHADER_SAMPLE);
    UINT support {0};
    return SUCCEEDED(device.CheckFormatSupport(format, &support)) && (support & needed) == needed;
}
}  // namespace

/// Creates the shaders, states, and constant buffers on a device, which may be null.
/// isReady tells whether that worked. The textures follow with the first frame.
Direct3DParticlePasses::Direct3DParticlePasses(ComPtr<ID3D11Device> deviceToUse, const ParticleRendererStyle& style) :
    rendererStyle(style),
    device(std::move(deviceToUse))
{
    if (device == nullptr) {
        return;
    }
    device->GetImmediateContext(context.GetAddressOf());
    // Full floats keep the small steps of a slow fade. Feature level 11.0 leaves blending them to the device.
    if (!canAccumulateIn(*device.Get(), pictureFormat)) {
        pictureFormat = DXGI_FORMAT_R16G16B16A16_FLOAT;
    }
    ready = context != nullptr && createShaders() && createStates();
}

/// Returns the immediate context that the passes draw with. Only valid when the passes are ready.
ID3D11DeviceContext& Direct3DParticlePasses::getContext() const noexcept
{
    return *context.Get();
}

/// Returns the format of the accumulated picture on this device.
DXGI_FORMAT Direct3DParticlePasses::accumulationFormat() const noexcept
{
    return pictureFormat;
}

/// Returns whether the passes can draw.
bool Direct3DParticlePasses::isReady() const noexcept
{
    return ready;
}

/// Draws one frame into an output that is exactly as large as the plot.
/// The scale turns the logical sizes of the look into physical pixels.
/// Returns false when the textures of this size cannot be created, and then only clears the output.
bool Direct3DParticlePasses::draw(
    const ParticleWork& work,
    ID3D11RenderTargetView& output,
    const juce::Point<int> plotSize,
    const float scale
)
{
    // The corners outside the plot show the panel that the plot lies on.
    const auto panel = juce::Colour(activePalette().panel);
    const std::array clear {panel.getFloatRed(), panel.getFloatGreen(), panel.getFloatBlue(), 1.0F};
    if (!ready) {
        return false;
    }
    context->ClearRenderTargetView(&output, clear.data());
    if (failedTargetSize == plotSize) {
        return false;
    }
    if (!resizeTargets(plotSize)) {
        // The shaders and buffers stay, so another size can still be drawn.
        releaseTargets();
        failedTargetSize = plotSize;
        return false;
    }
    failedTargetSize.reset();

    context->RSSetState(rasterizer.Get());
    context->PSSetSamplers(0, 1, linearClamp.GetAddressOf());
    if (work.clear) {
        constexpr std::array<float, 4> nothing {};
        context->ClearRenderTargetView(accumulation.target.Get(), nothing.data());
    }
    const bool solid = work.frame.mode == ParticleRenderMode::solid;
    const bool drawingParticles = work.frame.mode == ParticleRenderMode::particles || solid;
    const float sizeScale = scale * work.frame.sizeScale;
    if (drawingParticles) {
        fade(work.frame.fadeSeconds, work.frame.persistenceSeconds);
        drawParticles(work.particles, sizeScale);
        drawBloom(solid);
    }
    drawComposite(output, plotSize, drawingParticles ? rendererStyle.exposure : 0.0F, solid, sizeScale);
    context->OMSetRenderTargets(0, nullptr, nullptr);
    return true;
}

/// Creates the shaders from the embedded bytecode, and the layout of the particles.
bool Direct3DParticlePasses::createShaders()
{
    const auto vertex = [this](const std::span<const BYTE> code, ComPtr<ID3D11VertexShader>& shader) {
        return SUCCEEDED(device->CreateVertexShader(code.data(), code.size(), nullptr, shader.GetAddressOf()));
    };
    const auto pixel = [this](const std::span<const BYTE> code, ComPtr<ID3D11PixelShader>& shader) {
        return SUCCEEDED(device->CreatePixelShader(code.data(), code.size(), nullptr, shader.GetAddressOf()));
    };
    const std::span<const BYTE> particleVertexCode(PARTICLE_VERTEX_SHADER);
    return vertex(particleVertexCode, shaders.particleVertex) && vertex(SCREEN_VERTEX_SHADER, shaders.screenVertex)
        && pixel(COMPOSITE_PARTICLES_PIXEL_SHADER, shaders.compositeParticles)
        && pixel(COMPOSITE_SOLID_PIXEL_SHADER, shaders.compositeSolid) && pixel(COPY_PIXEL_SHADER, shaders.copy)
        && pixel(DOWNSAMPLE_PIXEL_SHADER, shaders.downsample) && pixel(FADE_PIXEL_SHADER, shaders.fade)
        && pixel(PARTICLE_PIXEL_SHADER, shaders.particle) && pixel(UPSAMPLE_PIXEL_SHADER, shaders.upsample)
        && SUCCEEDED(device->CreateInputLayout(
            PARTICLE_ELEMENTS.data(),
            static_cast<UINT>(PARTICLE_ELEMENTS.size()),
            particleVertexCode.data(),
            particleVertexCode.size(),
            particleLayout.GetAddressOf()
        ));
}

/// Creates the blend, rasterizer, and sampler states, and the constant buffers.
bool Direct3DParticlePasses::createStates()
{
    addBlend = createBlend(
        *device.Get(),
        {
            .BlendEnable = TRUE,
            .SrcBlend = D3D11_BLEND_ONE,
            .DestBlend = D3D11_BLEND_ONE,
            .BlendOp = D3D11_BLEND_OP_ADD,
            .SrcBlendAlpha = D3D11_BLEND_ONE,
            .DestBlendAlpha = D3D11_BLEND_ONE,
            .BlendOpAlpha = D3D11_BLEND_OP_ADD,
            .RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL,
        }
    );
    fadeBlend = createBlend(
        *device.Get(),
        {
            .BlendEnable = TRUE,
            .SrcBlend = D3D11_BLEND_ZERO,
            .DestBlend = D3D11_BLEND_BLEND_FACTOR,
            .BlendOp = D3D11_BLEND_OP_ADD,
            .SrcBlendAlpha = D3D11_BLEND_ZERO,
            .DestBlendAlpha = D3D11_BLEND_BLEND_FACTOR,
            .BlendOpAlpha = D3D11_BLEND_OP_ADD,
            .RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL,
        }
    );
    // The output stays opaque, because the particles are the lowest layer of the window.
    coverBlend = createBlend(
        *device.Get(),
        {
            .BlendEnable = TRUE,
            .SrcBlend = D3D11_BLEND_SRC_ALPHA,
            .DestBlend = D3D11_BLEND_INV_SRC_ALPHA,
            .BlendOp = D3D11_BLEND_OP_ADD,
            .SrcBlendAlpha = D3D11_BLEND_ONE,
            .DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA,
            .BlendOpAlpha = D3D11_BLEND_OP_ADD,
            .RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL,
        }
    );
    CD3D11_RASTERIZER_DESC rasterizerDescription(D3D11_DEFAULT);
    rasterizerDescription.CullMode = D3D11_CULL_NONE;
    // The default sampler interpolates and stops at the edges.
    const CD3D11_SAMPLER_DESC samplerDescription(D3D11_DEFAULT);
    particleConstants = createDynamicBuffer(*device.Get(), sizeof(ParticleConstants), D3D11_BIND_CONSTANT_BUFFER);
    glowConstants = createDynamicBuffer(*device.Get(), sizeof(GlowConstants), D3D11_BIND_CONSTANT_BUFFER);
    compositeConstants = createDynamicBuffer(*device.Get(), sizeof(CompositeConstants), D3D11_BIND_CONSTANT_BUFFER);
    return addBlend != nullptr && fadeBlend != nullptr && coverBlend != nullptr && particleConstants != nullptr
        && glowConstants != nullptr && compositeConstants != nullptr
        && SUCCEEDED(device->CreateRasterizerState(&rasterizerDescription, rasterizer.GetAddressOf()))
        && SUCCEEDED(device->CreateSamplerState(&samplerDescription, linearClamp.GetAddressOf()));
}

/// Replaces a target with an empty one of another size. Returns false when the device cannot create it.
bool Direct3DParticlePasses::createTarget(
    Direct3DParticleTarget& target,
    const int width,
    const int height,
    const DXGI_FORMAT format
)
{
    target = {};
    const CD3D11_TEXTURE2D_DESC description(
        format,
        static_cast<UINT>(width),
        static_cast<UINT>(height),
        1,
        1,
        static_cast<UINT>(D3D11_BIND_RENDER_TARGET) | static_cast<UINT>(D3D11_BIND_SHADER_RESOURCE)
    );
    Direct3DParticleTarget created;
    if (FAILED(device->CreateTexture2D(&description, nullptr, created.texture.GetAddressOf()))
        || FAILED(device->CreateRenderTargetView(created.texture.Get(), nullptr, created.target.GetAddressOf()))
        || FAILED(device->CreateShaderResourceView(created.texture.Get(), nullptr, created.source.GetAddressOf())))
    {
        return false;
    }
    created.width = width;
    created.height = height;
    constexpr std::array<float, 4> nothing {};
    context->ClearRenderTargetView(created.target.Get(), nothing.data());
    target = std::move(created);
    return true;
}

/// Sizes the accumulated picture to the plot in physical pixels and the glow chain to fractions of it.
/// The picture is scaled into the new size, so resizing the window keeps what is shown.
/// Returns false when a texture cannot be created.
bool Direct3DParticlePasses::resizeTargets(const juce::Point<int> size)
{
    if (size.x <= 0 || size.y <= 0) {
        return false;
    }
    if (accumulation.width == size.x && accumulation.height == size.y) {
        return true;
    }
    Direct3DParticleTarget resized;
    if (!createTarget(resized, size.x, size.y, pictureFormat)) {
        return false;
    }
    if (accumulation.texture != nullptr) {
        context->RSSetState(rasterizer.Get());
        context->PSSetSamplers(0, 1, linearClamp.GetAddressOf());
        bindTarget(*resized.target.Get(), resized.width, resized.height);
        context->OMSetBlendState(nullptr, nullptr, D3D11_DEFAULT_SAMPLE_MASK);
        context->PSSetShaderResources(0, 1, accumulation.source.GetAddressOf());
        drawScreen(*shaders.copy.Get());
    }
    accumulation = std::move(resized);

    int levelWidth = size.x;
    int levelHeight = size.y;
    for (auto& level : bloomLevels) {
        levelWidth = std::max(1, levelWidth / 2);
        levelHeight = std::max(1, levelHeight / 2);
        if (!createTarget(level, levelWidth, levelHeight, GLOW_FORMAT)) {
            return false;
        }
    }
    const auto& fieldLevel = bloomLevels.at(PARTICLE_SOLID_FIELD_LEVEL);
    return createTarget(solidField, fieldLevel.width, fieldLevel.height, GLOW_FORMAT);
}

/// Copies the particles into the instance buffer, which grows to the next power of two.
/// Returns false when the memory is not available, and then the particles are skipped.
bool Direct3DParticlePasses::uploadParticles(const std::span<const Particle> particles)
{
    if (particles.size() > instanceCapacity) {
        const auto capacity = std::bit_ceil(std::max(particles.size(), MIN_INSTANCE_CAPACITY));
        instances = createDynamicBuffer(*device.Get(), capacity * sizeof(Particle), D3D11_BIND_VERTEX_BUFFER);
        instanceCapacity = instances != nullptr ? capacity : 0;
    }
    return instances != nullptr && writeBuffer(*context.Get(), *instances.Get(), std::as_bytes(particles));
}

/// Draws into a texture from now on.
/// The sources are unbound first, because a texture cannot be read and drawn into at once.
void Direct3DParticlePasses::bindTarget(ID3D11RenderTargetView& target, const int width, const int height)
{
    constexpr std::array<ID3D11ShaderResourceView*, 3> noSources {};
    context->PSSetShaderResources(0, static_cast<UINT>(noSources.size()), noSources.data());
    const std::array targets {&target};
    context->OMSetRenderTargets(1, targets.data(), nullptr);
    const CD3D11_VIEWPORT viewport(0.0F, 0.0F, static_cast<float>(width), static_cast<float>(height));
    context->RSSetViewports(1, &viewport);
}

/// Builds the glow: halves the picture through the chain, then adds each level back into the one above it,
/// so the first level holds a wide, smooth blur of the particles.
/// When solid, it copies the field level into the solid field between the two,
/// so the layers have only that level's own blur.
void Direct3DParticlePasses::drawBloom(const bool solid)
{
    context->OMSetBlendState(nullptr, nullptr, D3D11_DEFAULT_SAMPLE_MASK);
    const auto* source = &accumulation;
    for (const auto& level : bloomLevels) {
        bindTarget(*level.target.Get(), level.width, level.height);
        context->PSSetShaderResources(0, 1, source->source.GetAddressOf());
        useConstants(*context.Get(), *glowConstants.Get(), GlowConstants {.sourceTexel = texelOf(*source)});
        drawScreen(*shaders.downsample.Get());
        source = &level;
    }
    if (solid) {
        context->CopyResource(solidField.texture.Get(), bloomLevels.at(PARTICLE_SOLID_FIELD_LEVEL).texture.Get());
    }

    context->OMSetBlendState(addBlend.Get(), nullptr, D3D11_DEFAULT_SAMPLE_MASK);
    for (std::size_t level = bloomLevels.size() - 1; level > 0; --level) {
        const auto& smaller = bloomLevels.at(level);
        const auto& larger = bloomLevels.at(level - 1);
        bindTarget(*larger.target.Get(), larger.width, larger.height);
        context->PSSetShaderResources(0, 1, smaller.source.GetAddressOf());
        useConstants(*context.Get(), *glowConstants.Get(), GlowConstants {.sourceTexel = texelOf(smaller)});
        drawScreen(*shaders.upsample.Get());
    }
}

/// Tone maps the accumulated picture and its glow into the plot, over the plot background,
/// as particles or, when solid, as stacked layers with outlines under the strongest particles.
/// An exposure of 0 draws only the background.
void Direct3DParticlePasses::drawComposite(
    ID3D11RenderTargetView& output,
    const juce::Point<int> plotSize,
    const float exposure,
    const bool solid,
    const float scale
)
{
    bindTarget(output, plotSize.x, plotSize.y);
    context->OMSetBlendState(coverBlend.Get(), nullptr, D3D11_DEFAULT_SAMPLE_MASK);
    const std::array sources {accumulation.source.Get(), bloomLevels.front().source.Get(), solidField.source.Get()};
    context->PSSetShaderResources(0, static_cast<UINT>(sources.size()), sources.data());

    const auto background = juce::Colour(PLOT_BACKGROUND);
    // The glow chain adds up one blurred copy per level, so its strength is shared between them.
    const float glowPerLevel = rendererStyle.glowStrength / static_cast<float>(PARTICLE_BLOOM_LEVEL_COUNT);
    useConstants(
        *context.Get(),
        *compositeConstants.Get(),
        CompositeConstants {
            .layerLevels = rendererStyle.solidLayerLevels,
            .background = {background.getFloatRed(), background.getFloatGreen(), background.getFloatBlue()},
            .exposure = exposure,
            .highlight = {PARTICLE_HIGHLIGHT_START, PARTICLE_HIGHLIGHT_END, rendererStyle.highlightMix},
            .glowStrength = solid ? glowPerLevel * PARTICLE_SOLID_GLOW_SHARE : glowPerLevel,
            .plotSize = {static_cast<float>(plotSize.x), static_cast<float>(plotSize.y)},
            .fieldSize = {static_cast<float>(solidField.width), static_cast<float>(solidField.height)},
            .cornerRadius = rendererStyle.plotCornerRadius * scale,
            .outlineWidth = PARTICLE_SOLID_OUTLINE_PIXELS * scale,
            .reachGain = rendererStyle.solidReachGain,
        }
    );
    drawScreen(solid ? *shaders.compositeSolid.Get() : *shaders.compositeParticles.Get());
}

/// Adds this frame's particles to the accumulated picture as sprites with additive blending.
/// Their sizes are in logical pixels times the display scale, so they look the same on every display.
void Direct3DParticlePasses::drawParticles(const std::span<const Particle> particles, const float scale)
{
    if (particles.empty() || !uploadParticles(particles)) {
        return;
    }
    bindTarget(*accumulation.target.Get(), accumulation.width, accumulation.height);
    context->OMSetBlendState(addBlend.Get(), nullptr, D3D11_DEFAULT_SAMPLE_MASK);
    useConstants(
        *context.Get(),
        *particleConstants.Get(),
        ParticleConstants {
            .targetSize = {static_cast<float>(accumulation.width), static_cast<float>(accumulation.height)},
            .coreSigma = PARTICLE_CORE_SIGMA_PIXELS * scale,
            .maxSigma = PARTICLE_MAX_SIGMA_PIXELS * scale,
            .haloSigma = PARTICLE_HALO_SIGMA_PIXELS * scale,
            .hazeSigma = PARTICLE_HAZE_SIGMA_PIXELS * scale,
            .haloWeight = rendererStyle.haloWeight,
        }
    );
    constexpr UINT stride = sizeof(Particle);
    constexpr UINT offset = 0;
    context->IASetInputLayout(particleLayout.Get());
    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    context->IASetVertexBuffers(0, 1, instances.GetAddressOf(), &stride, &offset);
    context->VSSetShader(shaders.particleVertex.Get(), nullptr, 0);
    context->PSSetShader(shaders.particle.Get(), nullptr, 0);
    context->DrawInstanced(SPRITE_VERTEX_COUNT, static_cast<UINT>(particles.size()), 0, 0);
}

/// Runs a pixel shader over the whole target.
void Direct3DParticlePasses::drawScreen(ID3D11PixelShader& shader)
{
    context->IASetInputLayout(nullptr);
    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    context->VSSetShader(shaders.screenVertex.Get(), nullptr, 0);
    context->PSSetShader(&shader, nullptr, 0);
    context->Draw(SCREEN_VERTEX_COUNT, 0);
}

/// Fades the accumulated picture by the time that passed, with the persistence as time constant.
void Direct3DParticlePasses::fade(const double seconds, const double persistenceSeconds)
{
    if (seconds <= 0.0) {
        return;
    }
    const auto factor = static_cast<float>(std::exp(-seconds / persistenceSeconds));
    const std::array factors {factor, factor, factor, factor};
    bindTarget(*accumulation.target.Get(), accumulation.width, accumulation.height);
    context->OMSetBlendState(fadeBlend.Get(), factors.data(), D3D11_DEFAULT_SAMPLE_MASK);
    drawScreen(*shaders.fade.Get());
}

/// Frees the textures of the plot.
void Direct3DParticlePasses::releaseTargets()
{
    accumulation = {};
    solidField = {};
    bloomLevels = {};
}

/// Creates a device with feature level 11.0, for one thread at a time.
/// Returns a null pointer when the driver offers no such device.
ComPtr<ID3D11Device> createParticleDevice(const D3D_DRIVER_TYPE driver, const UINT flags)
{
    constexpr std::array levels {D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0};
    ComPtr<ID3D11Device> device;
    if (FAILED(D3D11CreateDevice(
            nullptr,
            driver,
            nullptr,
            flags | static_cast<UINT>(D3D11_CREATE_DEVICE_BGRA_SUPPORT),
            levels.data(),
            static_cast<UINT>(levels.size()),
            D3D11_SDK_VERSION,
            device.GetAddressOf(),
            nullptr,
            nullptr
        )))
    {
        device.Reset();
    }
    return device;
}
}  // namespace esgrove::plugin_shared
