/// Declares LinearColour and the particle colours:
/// the frequency colour of a place on the logarithmic frequency axis, the phase colour of a coherence,
/// and the sRGB encoding for drawing either outside ParticleRenderer.
/// They need no OpenGL, and any thread can use them.

#pragma once

namespace esgrove::plugin_shared
{
/// A colour with float channels from 0 to 1 in linear light, for the additive particle buffer.
struct LinearColour {
    float red {0.0F};
    float green {0.0F};
    float blue {0.0F};
};

[[nodiscard]] LinearColour frequencyColour(float share);
[[nodiscard]] LinearColour phaseColour(float coherence);
[[nodiscard]] LinearColour toSrgb(const LinearColour& colour);
}  // namespace esgrove::plugin_shared
