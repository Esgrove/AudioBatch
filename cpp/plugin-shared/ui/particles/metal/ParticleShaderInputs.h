/// Declares the inputs that MetalParticlePasses hands to the shaders in particles.metal.
/// Both the C++ and the shader compiler read this file, so the two sides always agree on the layout.

#pragma once

#include <simd/simd.h>

namespace esgrove::plugin_shared
{
/// Inputs of the particle sprites. Every spread is in physical pixels.
struct ParticleSpriteInputs {
    /// Size of the accumulated picture in physical pixels.
    simd_float2 targetSize;
    /// Spread of the core of the largest particles.
    float coreSigma;
    /// Widest horizontal spread of a core.
    float maxSigma;
    /// Spread of the halo of the largest particles.
    float haloSigma;
    /// Spread of the haze.
    float hazeSigma;
    /// How many spreads a sprite reaches.
    float reach;
    /// Brightness of the halo relative to the core.
    float haloWeight;
};

/// Inputs of one step of the glow chain.
struct ParticleFilterInputs {
    /// Inverse size of the picture that is read.
    simd_float2 sourceTexel;
    /// Spread of the upsampling filter in source texels.
    float radius;
};

/// Inputs of the tone-mapped composite.
struct ParticleCompositeInputs {
    /// Opacity of each solid layer.
    simd_float4 layerAlphas;
    /// Density at which each solid layer starts.
    simd_float4 layerLevels;
    /// Brightness of the outline of each solid layer.
    simd_float4 outlineStrengths;

    /// Plot background, encoded as sRGB.
    simd_float3 background;
    /// Energies where the lightening towards white starts and ends, and its strength.
    simd_float3 highlight;

    /// Size of the density field of the solid layers in texels.
    simd_float2 fieldSize;
    /// Size of the plot in physical pixels.
    simd_float2 plotSize;
    /// Brightnesses where the sharp particles start and finish showing over the solid layers.
    simd_float2 solidHighlight;

    /// Corner radius of the plot in physical pixels.
    float cornerRadius;
    /// Scale from the accumulated energy to the tone curve.
    float exposure;
    /// Scale from the density field to the density of the solid layers.
    float fieldGain;
    /// Strength of the glow.
    float glowStrength;
    /// Width of the outlines in physical pixels.
    float outlineWidth;
    /// Limit of the density field relative to the energy right around a pixel, or 0 for none.
    float reachGain;
};
}  // namespace esgrove::plugin_shared
