/// The passes that cover a whole render target: the triangle that all of them draw,
/// the fade, which multiplies the picture, and the copy, which scales it into another size.

Texture2D<float4> source : register(t0);
SamplerState linearClamp : register(s0);

struct ScreenVertex {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

/// Makes a triangle that covers the viewport from the vertex index, with texture coordinates from 0 to 1.
ScreenVertex screenVertex(uint index : SV_VertexID)
{
    ScreenVertex output;
    output.uv = float2((index << 1) & 2, index & 2);
    output.position = float4(output.uv.x * 2.0 - 1.0, 1.0 - output.uv.y * 2.0, 0.0, 1.0);
    return output;
}

/// Outputs white, which the blend state turns into a multiplication of the target by the blend factor.
float4 fadePixel() : SV_Target
{
    return float4(1.0, 1.0, 1.0, 1.0);
}

/// Copies a picture, scaled to the size of the target.
float4 copyPixel(ScreenVertex input) : SV_Target
{
    return source.SampleLevel(linearClamp, input.uv, 0.0);
}
