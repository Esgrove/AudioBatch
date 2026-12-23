/// Declares Direct3DParticlePasses, the drawing passes of the Direct3D 11 backend of ParticleRenderer.
/// They draw into any render target, so the presenter, the tests, and the benchmark use the same code.

#pragma once

#include "plugin-shared/ui/particles/direct3d/Direct3DSupport.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"

#include <juce_graphics/juce_graphics.h>

#include <array>
#include <cstddef>
#include <optional>
#include <span>

namespace esgrove::plugin_shared
{
/// A texture that a pass draws into and a later pass reads.
struct Direct3DParticleTarget {
    /// The texture.
    ComPtr<ID3D11Texture2D> texture;
    /// Access for drawing.
    ComPtr<ID3D11RenderTargetView> target;
    /// Access for reading.
    ComPtr<ID3D11ShaderResourceView> source;
    /// Width in pixels.
    int width {0};
    /// Height in pixels.
    int height {0};
};

/// The compiled shaders of the passes.
struct Direct3DParticleShaders {
    /// Draws the sprites of the particles.
    ComPtr<ID3D11VertexShader> particleVertex;
    /// Draws a triangle that covers the target.
    ComPtr<ID3D11VertexShader> screenVertex;
    /// Tone maps the particles into the plot.
    ComPtr<ID3D11PixelShader> compositeParticles;
    /// Tone maps the solid layers into the plot.
    ComPtr<ID3D11PixelShader> compositeSolid;
    /// Copies a picture into another size.
    ComPtr<ID3D11PixelShader> copy;
    /// Halves a level of the glow chain.
    ComPtr<ID3D11PixelShader> downsample;
    /// Multiplies the picture by the blend factor.
    ComPtr<ID3D11PixelShader> fade;
    /// Draws the light of a particle.
    ComPtr<ID3D11PixelShader> particle;
    /// Adds a level of the glow chain to the next larger one.
    ComPtr<ID3D11PixelShader> upsample;
};

/// Draws the particles in these passes, all on the immediate context of its device:
/// fade the accumulated picture, add the new particles, build the glow, and tone map the result into the plot.
/// The accumulated picture is as large as the plot in physical pixels.
/// Used on one thread at a time.
class Direct3DParticlePasses final
{
public:
    Direct3DParticlePasses(ComPtr<ID3D11Device> deviceToUse, const ParticleRendererStyle& style);

    ~Direct3DParticlePasses() = default;

    Direct3DParticlePasses(const Direct3DParticlePasses&) = delete;
    Direct3DParticlePasses(Direct3DParticlePasses&&) = delete;
    Direct3DParticlePasses& operator=(const Direct3DParticlePasses&) = delete;
    Direct3DParticlePasses& operator=(Direct3DParticlePasses&&) = delete;

    [[nodiscard]] ID3D11DeviceContext& getContext() const noexcept;
    [[nodiscard]] DXGI_FORMAT accumulationFormat() const noexcept;
    [[nodiscard]] bool isReady() const noexcept;

    [[nodiscard]] bool draw(
        const ParticleWork& work,
        ID3D11RenderTargetView& output,
        juce::Point<int> plotSize,
        float scale
    );

private:
    [[nodiscard]] bool createShaders();
    [[nodiscard]] bool createStates();
    [[nodiscard]] bool createTarget(Direct3DParticleTarget& target, int width, int height, DXGI_FORMAT format);
    [[nodiscard]] bool resizeTargets(juce::Point<int> size);
    [[nodiscard]] bool uploadParticles(std::span<const Particle> particles);

    void bindTarget(ID3D11RenderTargetView& target, int width, int height);
    void drawBloom(bool solid);
    void drawComposite(
        ID3D11RenderTargetView& output,
        juce::Point<int> plotSize,
        float exposure,
        bool solid,
        float scale
    );
    void drawParticles(std::span<const Particle> particles, float scale);
    void drawScreen(ID3D11PixelShader& shader);
    void fade(double seconds, double persistenceSeconds);
    void releaseTargets();

    /// Look of the plugin.
    ParticleRendererStyle rendererStyle;
    /// Device that owns every resource.
    ComPtr<ID3D11Device> device;
    /// The immediate context of the device.
    ComPtr<ID3D11DeviceContext> context;

    /// Shaders of the passes.
    Direct3DParticleShaders shaders;
    /// Layout of a particle in the instance buffer.
    ComPtr<ID3D11InputLayout> particleLayout;
    /// Adds the output of a pass to its target.
    ComPtr<ID3D11BlendState> addBlend;
    /// Multiplies the target by the blend factor.
    ComPtr<ID3D11BlendState> fadeBlend;
    /// Covers the target by the alpha of the output.
    ComPtr<ID3D11BlendState> coverBlend;
    /// Draws triangles of either winding.
    ComPtr<ID3D11RasterizerState> rasterizer;
    /// Interpolates and stops at the edges.
    ComPtr<ID3D11SamplerState> linearClamp;

    /// Constants of the particle shaders.
    ComPtr<ID3D11Buffer> particleConstants;
    /// Constants of the glow shaders.
    ComPtr<ID3D11Buffer> glowConstants;
    /// Constants of the composite shaders.
    ComPtr<ID3D11Buffer> compositeConstants;
    /// Particles of the frame being drawn.
    ComPtr<ID3D11Buffer> instances;

    /// The picture that the particles add up in.
    Direct3DParticleTarget accumulation;
    /// Copy of a glow level before the smaller levels are added, for the solid layers.
    Direct3DParticleTarget solidField;
    /// Glow chain, each level half as large as the one before.
    std::array<Direct3DParticleTarget, PARTICLE_BLOOM_LEVEL_COUNT> bloomLevels;
    /// Size whose textures could not be created, so it is not tried again every frame.
    std::optional<juce::Point<int>> failedTargetSize;
    /// How many particles the instance buffer holds.
    std::size_t instanceCapacity {0};
    /// Format of the accumulated picture.
    DXGI_FORMAT pictureFormat {DXGI_FORMAT_R32G32B32A32_FLOAT};
    /// Whether the shaders, states, and constant buffers exist.
    bool ready {false};
};

[[nodiscard]] ComPtr<ID3D11Device> createParticleDevice(D3D_DRIVER_TYPE driver, UINT flags = 0);
}  // namespace esgrove::plugin_shared
