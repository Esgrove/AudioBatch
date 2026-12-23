/// Draws the particles as instanced sprites, which the blend state adds to the picture.

cbuffer ParticleConstants : register(b0)
{
    /// Size of the picture in physical pixels.
    float2 targetSize;
    /// Spreads of the core, the widest core, the halo, and the haze, in physical pixels.
    float coreSigma;
    float maxSigma;
    float haloSigma;
    float hazeSigma;
    /// How many spreads a sprite reaches before it is cut off.
    float reach;
    /// Brightness of the halo relative to the core.
    float haloWeight;
};

/// One particle, in the layout of Particle.
struct ParticleInstance {
    float3 placement : PLACEMENT;
    float3 tint : TINT;
    float size : SIZE;
    float emphasis : EMPHASIS;
    float haze : HAZE;
};

struct ParticleVertex {
    float4 position : SV_Position;
    float2 offset : OFFSET;
    nointerpolation float2 core : CORE;
    nointerpolation float2 halo : HALO;
    nointerpolation float2 hazeSpread : HAZE_SPREAD;
    nointerpolation float3 tint : TINT;
    nointerpolation float emphasis : EMPHASIS;
    nointerpolation float haze : HAZE;
};

/// Places a sprite around a particle: the centre from its plot shares, the spread from its bin spacing,
/// never narrower than the sharp core, and the size from the wider of the core and the halo.
/// The core and the halo scale with the particle's size, so louder content draws larger dots,
/// and the halo's brightness scales with the particle's emphasis.
/// A particle with haze also draws a wide, fixed-size Gaussian, so the sprite then covers that too.
ParticleVertex particleVertex(ParticleInstance particle, uint index : SV_VertexID)
{
    const float2 corner = float2(index & 1, index >> 1) * 2.0 - 1.0;
    const float2 centre = particle.placement.xy * targetSize;
    const float sizedCore = coreSigma * particle.size;
    const float sizedHalo = haloSigma * particle.size;

    ParticleVertex output;
    output.core = float2(clamp(particle.placement.z * targetSize.x, sizedCore, maxSigma), sizedCore);
    output.halo = float2(max(output.core.x, sizedHalo), sizedHalo);
    output.hazeSpread = float2(max(output.core.x, hazeSigma), hazeSigma);
    const float2 extent = particle.haze > 0.0 ? max(output.halo, output.hazeSpread) : output.halo;
    output.offset = corner * extent * reach;
    output.tint = particle.tint;
    output.emphasis = particle.emphasis;
    output.haze = particle.haze;
    const float2 share = (centre + output.offset) / targetSize;
    output.position = float4(share.x * 2.0 - 1.0, 1.0 - share.y * 2.0, 0.0, 1.0);
    return output;
}

/// A Gaussian core with a faint wider halo, evaluated at the exact sub-pixel offset from the centre,
/// sharing the particle's weight with a wide, coreless haze Gaussian by its haze share.
float4 particlePixel(ParticleVertex input) : SV_Target
{
    const float2 inCore = input.offset / input.core;
    const float2 inHalo = input.offset / input.halo;
    const float2 inHaze = input.offset / input.hazeSpread;
    const float sprite
        = exp(-0.5 * dot(inCore, inCore)) + haloWeight * input.emphasis * exp(-0.5 * dot(inHalo, inHalo));
    const float weight = lerp(sprite, exp(-0.5 * dot(inHaze, inHaze)), input.haze);
    return float4(input.tint * weight, 0.0);
}
