/// The passes of the particle picture for Metal, in the order that MetalParticlePasses runs them:
/// the fade, the particle sprites, the glow chain, and the tone-mapped composite into the plot.
/// Texture coordinates and pixel positions have their origin at the top left, as the plot has.

#include "ParticleShaderInputs.h"
#include <metal_stdlib>

using namespace metal;
using namespace esgrove::plugin_shared;

/// One particle with the layout of the C++ type Particle.
struct ParticleInstance {
    /// Centre in shares of the plot, and the horizontal spread that the neighbouring particles ask for.
    packed_float3 placement;
    /// Colour in linear light, multiplied by the particle's weight.
    packed_float3 tint;
    /// Size relative to the loudest particle.
    float size;
    /// How strongly the particle is emphasised, which scales its halo.
    float emphasis;
    /// Share of the weight drawn as haze.
    float haze;
};

/// A corner of a sprite, and what every pixel of the sprite shares.
struct SpriteVertex {
    float4 position [[position]];
    float2 offset;
    float2 core [[flat]];
    float2 halo [[flat]];
    float2 hazeSpread [[flat]];
    float3 colour [[flat]];
    float emphasis [[flat]];
    float haze [[flat]];
};

/// A corner of the triangle that covers a whole target.
struct ScreenVertex {
    float4 position [[position]];
    float2 uv;
};

namespace
{
/// Reads between the texels of a picture, and repeats its edge outside of it.
constexpr sampler linearSampler(coord::normalized, address::clamp_to_edge, filter::linear);

/// Samples a picture with a bicubic B-spline, so contours of the result have no bilinear kinks.
float3 bicubic(texture2d<float> source, float2 uv, float2 size)
{
    const float2 position = uv * size - 0.5;
    const float2 cell = floor(position);
    const float2 f = position - cell;
    const float2 f2 = f * f;
    const float2 f3 = f2 * f;
    const float2 w0 = (1.0 - 3.0 * f + 3.0 * f2 - f3) / 6.0;
    const float2 w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
    const float2 w2 = (1.0 + 3.0 * f + 3.0 * f2 - 3.0 * f3) / 6.0;
    const float2 w3 = f3 / 6.0;
    const float2 g0 = w0 + w1;
    const float2 g1 = w2 + w3;
    const float2 h0 = (cell - 0.5 + w1 / g0) / size;
    const float2 h1 = (cell + 1.5 + w3 / g1) / size;
    return g0.y
        * (g0.x * source.sample(linearSampler, float2(h0.x, h0.y)).rgb
           + g1.x * source.sample(linearSampler, float2(h1.x, h0.y)).rgb)
        + g1.y
        * (g0.x * source.sample(linearSampler, float2(h0.x, h1.y)).rgb
           + g1.x * source.sample(linearSampler, float2(h1.x, h1.y)).rgb);
}

/// Returns the largest channel of a colour.
float peakOf(float3 colour)
{
    return max(max(colour.r, colour.g), colour.b);
}

/// Maps the brightest channel with 1 − exp(−energy) and scales the others with it,
/// so colours keep their hue and saturation, and only the brightest clusters lighten towards white.
float3 toneMap(float3 energy, float3 highlight)
{
    const float peak = peakOf(energy);
    if (peak <= 1.0e-6) {
        return float3(0.0);
    }
    const float toned = 1.0 - exp(-peak);
    const float3 mapped = energy * (toned / peak);
    return mix(mapped, float3(toned), smoothstep(highlight.x, highlight.y, peak) * highlight.z);
}

/// Returns the energy within a few pixels of a place, with the 13-tap filter of the glow chain.
float3 nearbyEnergy(texture2d<float> accumulation, float2 uv, float2 plotSize)
{
    const auto tap = [&](float x, float y) {
        return accumulation.sample(linearSampler, uv + float2(x, y) / plotSize, level(0.0)).rgb;
    };
    const float3 corners = tap(-2.0, 2.0) + tap(2.0, 2.0) + tap(-2.0, -2.0) + tap(2.0, -2.0);
    const float3 edges = tap(0.0, 2.0) + tap(-2.0, 0.0) + tap(2.0, 0.0) + tap(0.0, -2.0);
    const float3 inner = tap(-1.0, 1.0) + tap(1.0, 1.0) + tap(-1.0, -1.0) + tap(1.0, -1.0);
    return tap(0.0, 0.0) * 0.125 + corners * 0.03125 + edges * 0.0625 + inner * 0.125;
}

/// Returns the density field, which ends where the particles do when the look bounds its reach.
/// The bound scales the colour as a whole, so it keeps the hue.
float3 boundedField(
    texture2d<float> field,
    texture2d<float> accumulation,
    float2 uv,
    constant ParticleCompositeInputs& inputs
)
{
    const float3 density = max(bicubic(field, uv, inputs.fieldSize), float3(0.0));
    if (inputs.reachGain <= 0.0) {
        return density;
    }
    const float nearby = peakOf(nearbyEnergy(accumulation, uv, inputs.plotSize));
    return density * min(1.0, inputs.reachGain * nearby / max(peakOf(density), 1.0e-6));
}

/// Stacks the solid layers over each other.
/// Each layer fills where the tone-mapped density passes its level, tinted by the colour of the density field,
/// and is outlined with an antialiased line.
/// The derivative is taken before the early return, because it needs every pixel of its group.
float3 solidLayers(
    texture2d<float> field,
    texture2d<float> accumulation,
    float2 uv,
    constant ParticleCompositeInputs& inputs
)
{
    const float3 fieldEnergy = inputs.exposure * inputs.fieldGain * boundedField(field, accumulation, uv, inputs);
    const float fieldPeak = peakOf(fieldEnergy);
    const float density = 1.0 - exp(-fieldPeak);
    const float fieldStep = max(fwidth(density), 1.0e-5);
    if (fieldPeak <= 1.0e-6) {
        return float3(0.0);
    }
    const float3 hue = fieldEnergy / fieldPeak;
    float3 result = float3(0.0);
    for (int layer = 0; layer < 4; ++layer) {
        const float level = inputs.layerLevels[layer];
        const float inside = smoothstep(level - fieldStep, level + fieldStep, density);
        const float shade = 0.35 + 0.65 * float(layer) / 3.0;
        result = mix(result, hue * shade, inside * inputs.layerAlphas[layer]);
        const float lineDistance = abs(density - level) / fieldStep;
        const float line
            = 1.0 - smoothstep(inputs.outlineWidth * 0.5 - 0.5, inputs.outlineWidth * 0.5 + 0.5, lineDistance);
        result += hue * line * inputs.outlineStrengths[layer];
    }
    return result;
}

/// Returns the signed distance from a rounded box around the origin, negative inside.
float roundedBoxDistance(float2 position, float2 halfSize, float radius)
{
    const float2 outside = abs(position) - halfSize + radius;
    return length(max(outside, 0.0)) + min(max(outside.x, outside.y), 0.0) - radius;
}

/// Returns a pseudo-random value from 0 to 1 for a pixel.
float noise(float2 position)
{
    return fract(sin(dot(position, float2(12.9898, 78.233))) * 43758.5453);
}

/// Decodes sRGB values to linear light.
float3 srgbToLinear(float3 value)
{
    return mix(value / 12.92, pow((value + 0.055) / 1.055, float3(2.4)), step(float3(0.04045), value));
}

/// Encodes linear light as sRGB values.
float3 linearToSrgb(float3 value)
{
    return mix(value * 12.92, 1.055 * pow(value, float3(1.0 / 2.4)) - 0.055, step(float3(0.0031308), value));
}

/// Puts the tone-mapped light over the plot background in linear light and encodes the result as sRGB,
/// since the target stores the encoded values the display shows.
/// Faint particles so get their full perceived brightness instead of sinking into the background.
/// The alpha is the coverage of the rounded plot, and a little noise keeps the dark gradients from banding.
float4 plotColour(float3 mapped, float2 position, constant ParticleCompositeInputs& inputs)
{
    const float3 linearBackground = srgbToLinear(inputs.background);
    float3 result = linearToSrgb(clamp(linearBackground + mapped * (1.0 - linearBackground), 0.0, 1.0));
    result += (noise(position) - 0.5) / 255.0;
    const float2 halfSize = inputs.plotSize * 0.5;
    const float distance = roundedBoxDistance(position - halfSize, halfSize, inputs.cornerRadius);
    return float4(result, clamp(0.5 - distance, 0.0, 1.0));
}
}  // namespace

/// Makes a triangle that covers the target from the vertex index, with texture coordinates from 0 to 1.
vertex ScreenVertex screenVertex(uint index [[vertex_id]])
{
    const float2 corner = float2(float((index << 1) & 2), float(index & 2));
    return {.position = float4(corner * 2.0 - 1.0, 0.0, 1.0), .uv = float2(corner.x, 1.0 - corner.y)};
}

/// Outputs white, which the blending turns into a multiplication of the target by the blend colour.
fragment float4 fadeFragment()
{
    return float4(1.0);
}

/// Copies a picture, scaled to the size of the target.
fragment float4 copyFragment(ScreenVertex in [[stage_in]], texture2d<float> source [[texture(0)]])
{
    return source.sample(linearSampler, in.uv);
}

/// Places a sprite around a particle: the centre from its plot shares, the spread from its bin spacing,
/// never narrower than the sharp core, and the size from the wider of the core and the halo.
/// The core and the halo scale with the particle's size, so louder content draws larger dots.
/// A particle with haze also draws a wide, fixed-size Gaussian, so the sprite then covers that too.
vertex SpriteVertex particleVertex(
    uint index [[vertex_id]],
    uint instance [[instance_id]],
    const device ParticleInstance* particles [[buffer(0)]],
    constant ParticleSpriteInputs& inputs [[buffer(1)]]
)
{
    const ParticleInstance particle = particles[instance];
    const float2 corner = float2(index & 1 ? 1.0 : -1.0, index & 2 ? 1.0 : -1.0);
    const float2 centre = float2(particle.placement[0], particle.placement[1]) * inputs.targetSize;
    const float sizedCore = inputs.coreSigma * particle.size;
    const float sizedHalo = inputs.haloSigma * particle.size;

    SpriteVertex out;
    out.core = float2(clamp(particle.placement[2] * inputs.targetSize.x, sizedCore, inputs.maxSigma), sizedCore);
    out.halo = float2(max(out.core.x, sizedHalo), sizedHalo);
    out.hazeSpread = float2(max(out.core.x, inputs.hazeSigma), inputs.hazeSigma);
    const float2 extent = particle.haze > 0.0 ? max(out.halo, out.hazeSpread) : out.halo;
    out.offset = corner * extent * inputs.reach;
    out.colour = particle.tint;
    out.emphasis = particle.emphasis;
    out.haze = particle.haze;
    const float2 share = (centre + out.offset) / inputs.targetSize;
    out.position = float4(share.x * 2.0 - 1.0, 1.0 - share.y * 2.0, 0.0, 1.0);
    return out;
}

/// A Gaussian core with a faint wider halo, evaluated at the exact sub-pixel offset from the centre,
/// sharing the particle's weight with a wide, coreless haze Gaussian by its haze share.
fragment float4 particleFragment(SpriteVertex in [[stage_in]], constant ParticleSpriteInputs& inputs [[buffer(1)]])
{
    const float2 inCore = in.offset / in.core;
    const float2 inHalo = in.offset / in.halo;
    const float2 inHaze = in.offset / in.hazeSpread;
    const float sprite
        = exp(-0.5 * dot(inCore, inCore)) + inputs.haloWeight * in.emphasis * exp(-0.5 * dot(inHalo, inHalo));
    const float weight = mix(sprite, exp(-0.5 * dot(inHaze, inHaze)), in.haze);
    return float4(in.colour * weight, 0.0);
}

/// Halves a picture with the 13-tap filter of the Call of Duty bloom, which does not flicker as particles move.
fragment float4 downsampleFragment(
    ScreenVertex in [[stage_in]],
    texture2d<float> source [[texture(0)]],
    constant ParticleFilterInputs& inputs [[buffer(0)]]
)
{
    const auto tap
        = [&](float x, float y) { return source.sample(linearSampler, in.uv + float2(x, y) * inputs.sourceTexel).rgb; };
    const float3 outer = (tap(-2.0, 2.0) + tap(2.0, 2.0) + tap(-2.0, -2.0) + tap(2.0, -2.0)) * 0.03125;
    const float3 edges = (tap(0.0, 2.0) + tap(-2.0, 0.0) + tap(2.0, 0.0) + tap(0.0, -2.0)) * 0.0625;
    const float3 inner = (tap(-1.0, 1.0) + tap(1.0, 1.0) + tap(-1.0, -1.0) + tap(1.0, -1.0)) * 0.125;
    return float4(tap(0.0, 0.0) * 0.125 + outer + edges + inner, 1.0);
}

/// Doubles a picture with a 3×3 tent filter. The blending adds it to the next larger level.
fragment float4 upsampleFragment(
    ScreenVertex in [[stage_in]],
    texture2d<float> source [[texture(0)]],
    constant ParticleFilterInputs& inputs [[buffer(0)]]
)
{
    const auto tap = [&](float x, float y) {
        return source.sample(linearSampler, in.uv + float2(x, y) * inputs.sourceTexel * inputs.radius).rgb;
    };
    float3 sum = tap(0.0, 0.0) * 4.0;
    sum += (tap(0.0, 1.0) + tap(-1.0, 0.0) + tap(1.0, 0.0) + tap(0.0, -1.0)) * 2.0;
    sum += tap(-1.0, 1.0) + tap(1.0, 1.0) + tap(-1.0, -1.0) + tap(1.0, -1.0);
    return float4(sum / 16.0, 1.0);
}

/// Draws the plot background alone.
fragment float4 backgroundFragment(ScreenVertex in [[stage_in]], constant ParticleCompositeInputs& inputs [[buffer(0)]])
{
    return plotColour(float3(0.0), in.position.xy, inputs);
}

/// Tone maps the particles and their glow into the plot.
fragment float4 compositeFragment(
    ScreenVertex in [[stage_in]],
    texture2d<float> accumulation [[texture(0)]],
    texture2d<float> bloom [[texture(1)]],
    constant ParticleCompositeInputs& inputs [[buffer(0)]]
)
{
    const float2 uv = in.position.xy / inputs.plotSize;
    const float3 energy
        = accumulation.sample(linearSampler, uv).rgb + inputs.glowStrength * bloom.sample(linearSampler, uv).rgb;
    return plotColour(toneMap(inputs.exposure * energy, inputs.highlight), in.position.xy, inputs);
}

/// Draws a smooth level of the glow chain as stacked solid layers.
/// The sharp particles show over the layers only where they are bright, so the strongest content draws as traces.
fragment float4 compositeSolidFragment(
    ScreenVertex in [[stage_in]],
    texture2d<float> accumulation [[texture(0)]],
    texture2d<float> bloom [[texture(1)]],
    texture2d<float> field [[texture(2)]],
    constant ParticleCompositeInputs& inputs [[buffer(0)]]
)
{
    const float2 uv = in.position.xy / inputs.plotSize;
    const float3 sharp = toneMap(inputs.exposure * accumulation.sample(linearSampler, uv).rgb, inputs.highlight);
    const float3 glow
        = toneMap(inputs.exposure * inputs.glowStrength * bloom.sample(linearSampler, uv).rgb, inputs.highlight);
    const float3 mapped = solidLayers(field, accumulation, uv, inputs) + glow
        + sharp * smoothstep(inputs.solidHighlight.x, inputs.solidHighlight.y, peakOf(sharp));
    return plotColour(min(mapped, float3(1.0)), in.position.xy, inputs);
}
