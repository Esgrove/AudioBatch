/// Declares Particle, one dot of the picture that ParticleRenderer draws.
/// It needs no graphics API, so a producer can build particles without a device.

#pragma once

namespace esgrove::plugin_shared
{
/// One particle, ready for the GPU.
/// The position is in shares of the plot, so it does not depend on the plot size or the display scale,
/// and the renderer turns it into physical pixels.
/// The layout is the instance layout of the renderer's particle shader.
struct Particle {
    /// Centre across the plot, from 0 at the left edge to 1 at the right edge.
    float x {0.0F};
    /// Centre down the plot, from 0 at the top edge to 1 at the bottom edge.
    float y {0.0F};
    /// Horizontal spread that the distance to the neighbouring particles asks for, as a share of the plot width.
    /// The renderer never draws a particle narrower than its sharp core.
    float spread {0.0F};
    /// Red channel of the colour, in linear light, multiplied by the particle's weight.
    float red {0.0F};
    /// Green channel of the colour, in linear light, multiplied by the particle's weight.
    float green {0.0F};
    /// Blue channel of the colour, in linear light, multiplied by the particle's weight.
    float blue {0.0F};
    /// Size of the particle relative to the loudest, which the renderer scales its core and halo by.
    float size {1.0F};
    /// How strongly the producer emphasises the particle, from 0 for the faintest to 1 for the strongest,
    /// which scales the brightness of its halo, so faint particles draw only their sharp cores.
    float emphasis {1.0F};
    /// Share of the particle's weight drawn as a wide, dim haze instead of its core and halo, from 0 to 1.
    /// Content below the display range draws only haze, so faint content stays distinguishable from silence.
    float haze {0.0F};
};
}  // namespace esgrove::plugin_shared
