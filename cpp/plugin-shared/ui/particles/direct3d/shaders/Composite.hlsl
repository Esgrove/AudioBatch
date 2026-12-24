/// Tone maps the particles and their glow into the plot, which the target covers exactly.
/// The curve maps the brightest channel with 1 − exp(−energy) and scales the others with it,
/// so colours keep their hue and saturation instead of washing out,
/// and only the brightest clusters lighten towards white.
/// The result goes over the plot background in linear light and is encoded as sRGB,
/// since the target stores the encoded values the display shows,
/// so faint particles get their full perceived brightness instead of sinking into the background.
/// It is drawn inside rounded corners with an antialiased edge,
/// and a little noise keeps the dark gradients from banding.

cbuffer CompositeConstants : register(b0)
{
    /// Tone-mapped density where each solid layer starts, its opacity, and the brightness of its outline.
    float4 layerLevels;
    float4 layerAlphas;
    float4 outlineStrengths;
    /// Plot background as encoded sRGB.
    float3 background;
    /// Scale from the accumulated energy to the tone curve.
    float exposure;
    /// Exposed energy where colours start and finish lightening towards white, and the share of white.
    float3 highlight;
    /// Strength of the glow relative to the sharp particles.
    float glowStrength;
    /// Size of the plot and of the density field, in pixels.
    float2 plotSize;
    float2 fieldSize;
    /// Tone-mapped brightness where the sharp particles start and finish showing over the solid layers.
    float2 solidHighlight;
    /// Scale from the density field to the exposed density.
    float fieldGain;
    /// Corner radius of the plot and width of the outlines, in physical pixels.
    float cornerRadius;
    float outlineWidth;
    /// Limit of the density field relative to the energy right around a pixel, or 0 for none.
    float reachGain;
    float2 unused;
};

Texture2D<float4> accumulation : register(t0);
Texture2D<float4> bloom : register(t1);
Texture2D<float4> field : register(t2);
SamplerState linearClamp : register(s0);

struct ScreenVertex {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

/// Samples the density field with a bicubic B-spline, so its contours have no bilinear kinks.
float3 sampleField(float2 uv)
{
    const float2 position = uv * fieldSize - 0.5;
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
    const float2 h0 = (cell - 0.5 + w1 / g0) / fieldSize;
    const float2 h1 = (cell + 1.5 + w3 / g1) / fieldSize;
    const float3 top = g0.x * field.SampleLevel(linearClamp, float2(h0.x, h0.y), 0.0).rgb
        + g1.x * field.SampleLevel(linearClamp, float2(h1.x, h0.y), 0.0).rgb;
    const float3 bottom = g0.x * field.SampleLevel(linearClamp, float2(h0.x, h1.y), 0.0).rgb
        + g1.x * field.SampleLevel(linearClamp, float2(h1.x, h1.y), 0.0).rgb;
    return g0.y * top + g1.y * bottom;
}

/// Returns the brightest channel.
float peakOf(float3 value)
{
    return max(max(value.r, value.g), value.b);
}

/// Samples the accumulated picture at an offset in its pixels.
float3 tapPicture(float2 uv, float x, float y)
{
    return accumulation.SampleLevel(linearClamp, uv + float2(x, y) / plotSize, 0.0).rgb;
}

/// Returns the energy within a few pixels of a place, with the 13-tap filter of the glow chain.
float3 nearbyEnergy(float2 uv)
{
    const float3 corners
        = tapPicture(uv, -2.0, 2.0) + tapPicture(uv, 2.0, 2.0) + tapPicture(uv, -2.0, -2.0) + tapPicture(uv, 2.0, -2.0);
    const float3 edges
        = tapPicture(uv, 0.0, 2.0) + tapPicture(uv, -2.0, 0.0) + tapPicture(uv, 2.0, 0.0) + tapPicture(uv, 0.0, -2.0);
    const float3 inner
        = tapPicture(uv, -1.0, 1.0) + tapPicture(uv, 1.0, 1.0) + tapPicture(uv, -1.0, -1.0) + tapPicture(uv, 1.0, -1.0);
    return tapPicture(uv, 0.0, 0.0) * 0.125 + corners * 0.03125 + edges * 0.0625 + inner * 0.125;
}

/// Returns the density field, which ends where the particles do when the look bounds its reach.
/// The bound scales the colour as a whole, so it keeps the hue.
float3 boundedField(float2 uv)
{
    const float3 density = max(sampleField(uv), float3(0.0, 0.0, 0.0));
    if (reachGain <= 0.0) {
        return density;
    }
    return density * min(1.0, reachGain * peakOf(nearbyEnergy(uv)) / max(peakOf(density), 1.0e-6));
}

/// Maps energy to brightness from 0 to 1.
float3 toneMap(float3 energy)
{
    const float peak = peakOf(energy);
    if (peak <= 1.0e-6) {
        return float3(0.0, 0.0, 0.0);
    }
    const float toned = 1.0 - exp(-peak);
    const float3 mapped = energy * (toned / peak);
    return lerp(mapped, float3(toned, toned, toned), smoothstep(highlight.x, highlight.y, peak) * highlight.z);
}

/// Draws the density field as stacked layers.
/// Each layer fills where the tone-mapped density passes its level, tinted by the field's colour,
/// and is outlined with an antialiased line one to two pixels wide.
float3 solidLayers(float2 uv)
{
    const float3 fieldEnergy = exposure * fieldGain * boundedField(uv);
    const float fieldPeak = peakOf(fieldEnergy);
    const float density = 1.0 - exp(-fieldPeak);
    // Derivatives need every pixel, so this comes before the exit of the empty ones.
    // The coarse ones that fwidth takes are the same for a block of four pixels, which roughens the outlines.
    const float fieldStep = max(abs(ddx_fine(density)) + abs(ddy_fine(density)), 1.0e-5);
    if (fieldPeak <= 1.0e-6) {
        return float3(0.0, 0.0, 0.0);
    }
    const float3 hue = fieldEnergy / fieldPeak;
    float3 result = float3(0.0, 0.0, 0.0);
    [unroll] for (int layer = 0; layer < 4; ++layer)
    {
        const float level = layerLevels[layer];
        const float inside = smoothstep(level - fieldStep, level + fieldStep, density);
        const float shade = 0.35 + 0.65 * float(layer) / 3.0;
        result = lerp(result, hue * shade, inside * layerAlphas[layer]);
        const float lineDistance = abs(density - level) / fieldStep;
        const float outline = 1.0 - smoothstep(outlineWidth * 0.5 - 0.5, outlineWidth * 0.5 + 0.5, lineDistance);
        result += hue * outline * outlineStrengths[layer];
    }
    return result;
}

/// Returns the distance to the edge of a rounded box around the origin, negative inside.
float roundedBoxDistance(float2 position, float2 halfSize, float radius)
{
    const float2 outside = abs(position) - halfSize + radius;
    return length(max(outside, 0.0)) + min(max(outside.x, outside.y), 0.0) - radius;
}

/// Returns a fixed pseudorandom value from 0 to 1 for a pixel.
float noise(float2 position)
{
    return frac(sin(dot(position, float2(12.9898, 78.233))) * 43758.5453);
}

float3 srgbToLinear(float3 value)
{
    return lerp(value / 12.92, pow((value + 0.055) / 1.055, 2.4), step(0.04045, value));
}

float3 linearToSrgb(float3 value)
{
    return lerp(value * 12.92, 1.055 * pow(value, 1.0 / 2.4) - 0.055, step(0.0031308, value));
}

/// Puts tone-mapped light over the plot background and cuts the corners of the plot.
float4 finish(float3 mapped, float2 local)
{
    const float3 linearBackground = srgbToLinear(saturate(background));
    float3 result = linearToSrgb(saturate(linearBackground + mapped * (1.0 - linearBackground)));
    result += (noise(local) - 0.5) / 255.0;
    const float edge = roundedBoxDistance(local - plotSize * 0.5, plotSize * 0.5, cornerRadius);
    return float4(result, saturate(0.5 - edge));
}

/// Draws the particles with their glow.
float4 compositeParticlesPixel(ScreenVertex input) : SV_Target
{
    const float3 sharp = accumulation.SampleLevel(linearClamp, input.uv, 0.0).rgb;
    const float3 glow = bloom.SampleLevel(linearClamp, input.uv, 0.0).rgb;
    return finish(toneMap(exposure * (sharp + glowStrength * glow)), input.position.xy);
}

/// Draws the solid layers. The sharp particles show over them only where they are bright,
/// so the strongest content draws as traces.
float4 compositeSolidPixel(ScreenVertex input) : SV_Target
{
    const float3 layers = solidLayers(input.uv);
    const float3 sharp = toneMap(exposure * accumulation.SampleLevel(linearClamp, input.uv, 0.0).rgb);
    const float3 glow = toneMap(exposure * glowStrength * bloom.SampleLevel(linearClamp, input.uv, 0.0).rgb);
    const float3 traces = sharp * smoothstep(solidHighlight.x, solidHighlight.y, peakOf(sharp));
    return finish(min(layers + glow + traces, 1.0), input.position.xy);
}
