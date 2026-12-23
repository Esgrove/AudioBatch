/// The passes of the glow chain, which halve the picture level by level and add the levels back together.

cbuffer GlowConstants : register(b0)
{
    /// Size of a source texel in texture coordinates.
    float2 sourceTexel;
    /// Spread of the upsampling filter, in source texels.
    float radius;
    float unused;
};

Texture2D<float4> source : register(t0);
SamplerState linearClamp : register(s0);

struct ScreenVertex {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

/// Samples the source at an offset in texels.
float3 tap(float2 uv, float x, float y)
{
    return source.SampleLevel(linearClamp, uv + float2(x, y) * sourceTexel, 0.0).rgb;
}

/// Halves a picture with the 13-tap filter of the Call of Duty bloom, which does not flicker as particles move.
float4 downsamplePixel(ScreenVertex input) : SV_Target
{
    const float2 uv = input.uv;
    const float3 outer = (tap(uv, -2.0, 2.0) + tap(uv, 2.0, 2.0) + tap(uv, -2.0, -2.0) + tap(uv, 2.0, -2.0)) * 0.03125;
    const float3 edges = (tap(uv, 0.0, 2.0) + tap(uv, -2.0, 0.0) + tap(uv, 2.0, 0.0) + tap(uv, 0.0, -2.0)) * 0.0625;
    const float3 inner = (tap(uv, -1.0, 1.0) + tap(uv, 1.0, 1.0) + tap(uv, -1.0, -1.0) + tap(uv, 1.0, -1.0)) * 0.125;
    return float4(tap(uv, 0.0, 0.0) * 0.125 + outer + edges + inner, 1.0);
}

/// Doubles a picture with a 3×3 tent filter. The blend state adds it to the next larger level.
float4 upsamplePixel(ScreenVertex input) : SV_Target
{
    const float2 uv = input.uv;
    const float r = radius;
    float3 sum = tap(uv, 0.0, 0.0) * 4.0;
    sum += (tap(uv, 0.0, r) + tap(uv, -r, 0.0) + tap(uv, r, 0.0) + tap(uv, 0.0, -r)) * 2.0;
    sum += tap(uv, -r, r) + tap(uv, r, r) + tap(uv, -r, -r) + tap(uv, r, -r);
    return float4(sum / 16.0, 1.0);
}
