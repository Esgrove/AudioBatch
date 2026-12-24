/// Declares the look of the particle picture, which every graphics backend of ParticleRenderer draws alike:
/// ParticleRendererStyle, what a plugin chooses about it, ParticleRenderMode, what is drawn,
/// and the fixed sizes, levels, and strengths of the passes.

#pragma once

#include "plugin-shared/ui/PluginLookAndFeel.h"

#include <array>
#include <cstddef>
#include <cstdint>

namespace esgrove::plugin_shared
{
/// Number of translucent layers the solid mode stacks.
constexpr std::size_t PARTICLE_SOLID_LAYER_COUNT {4};
/// Number of downsampled textures in the glow chain.
constexpr std::size_t PARTICLE_BLOOM_LEVEL_COUNT {5};
/// Glow chain level the solid mode draws its layers from: a quarter of the plot size,
/// smooth enough for calm outlines while still following the shapes of the particles.
/// The field copies the level before the upsampling adds the smaller levels into it,
/// since their wide blurs would spread a narrow mono line into wide layers.
constexpr std::size_t PARTICLE_SOLID_FIELD_LEVEL {1};

/// Sharp core of the loudest particles, in logical pixels, so dots look the same size on every display scale.
/// Quieter particles are smaller, down to the smallest size their producer gives them.
constexpr float PARTICLE_CORE_SIGMA_PIXELS {1.3F};
/// Widest horizontal spread of a particle, in logical pixels, which bounds the widest low-frequency bins,
/// so a large window does not smear the bass into wide blurs.
constexpr float PARTICLE_MAX_SIGMA_PIXELS {6.0F};
/// Spread of the faint halo around the loudest particles, in logical pixels,
/// so neighbouring dots join softly without losing their sharp cores.
constexpr float PARTICLE_HALO_SIGMA_PIXELS {4.0F};
/// Spread of the haze of content below the display range, in logical pixels,
/// wide and coreless so faint content shows as a dim cloud rather than as dots.
constexpr float PARTICLE_HAZE_SIGMA_PIXELS {3.5F};
/// How many spreads a sprite reaches before it is cut off.
constexpr float PARTICLE_SPRITE_REACH_SIGMAS {3.0F};
/// Exposed energy where the brightest colours start to lighten towards white.
constexpr float PARTICLE_HIGHLIGHT_START {2.0F};
/// Exposed energy where the lightening towards white is complete.
constexpr float PARTICLE_HIGHLIGHT_END {8.0F};
/// Spread of the tent filter of the glow upsampling, in source texels.
constexpr float PARTICLE_UPSAMPLE_RADIUS {1.0F};

/// Scale from the glow chain level to the exposed density of the solid layers.
/// The blur spreads the particles' energy, so the field needs more gain than the sharp picture.
constexpr float PARTICLE_SOLID_FIELD_GAIN {1.5F};
/// Opacity of each solid layer, from the outermost to the innermost,
/// so weak content draws faint shapes and strong content dense stacked solids.
constexpr std::array<float, PARTICLE_SOLID_LAYER_COUNT> PARTICLE_SOLID_LAYER_ALPHAS {0.16F, 0.26F, 0.38F, 0.52F};
/// Brightness of the outline of each solid layer, from the outermost to the innermost.
constexpr std::array<float, PARTICLE_SOLID_LAYER_COUNT> PARTICLE_SOLID_OUTLINE_STRENGTHS {0.25F, 0.4F, 0.6F, 0.85F};
/// Width of the solid layer outlines, in logical pixels.
constexpr float PARTICLE_SOLID_OUTLINE_PIXELS {1.25F};
/// Tone-mapped brightness of the sharp particles where they start showing over the solid layers,
/// so only the strongest content draws as bright traces on top.
constexpr float PARTICLE_SOLID_HIGHLIGHT_START {0.35F};
/// Tone-mapped brightness of the sharp particles where they show fully over the solid layers.
constexpr float PARTICLE_SOLID_HIGHLIGHT_END {0.75F};
/// Strength of the glow in the solid mode relative to the particle mode.
constexpr float PARTICLE_SOLID_GLOW_SHARE {0.5F};

/// What a plugin chooses about the renderer's look, fixed for the renderer's lifetime.
struct ParticleRendererStyle {
    /// Tone-mapped density from 0 to 1 at which each solid layer starts, from the outermost to the innermost.
    std::array<float, PARTICLE_SOLID_LAYER_COUNT> solidLayerLevels {0.06F, 0.18F, 0.38F, 0.62F};
    /// Bounds the density of the solid layers at each place to this many times the energy right around it,
    /// or 0 for no bound.
    /// The blur of the density field spreads a line more widely the more energy it holds.
    /// The bound keeps it as thin as its particles, and leaves content that covers an area as it is.
    float solidReachGain {0.0F};
    /// Scale from the accumulated particle energy to the tone curve.
    float exposure {1.2F};
    /// Strength of the glow around dense content relative to the sharp particles.
    float glowStrength {0.8F};
    /// Brightness of the halo of the most emphasised particles relative to the core.
    /// The halo scales with the particle's emphasis, so faint particles draw only their cores.
    float haloWeight {0.2F};
    /// Share of white mixed into the brightest colours, so dense clusters get white-hot cores.
    /// Single dots stay coloured.
    float highlightMix {0.6F};
    /// Corner radius of the plot in logical pixels.
    float plotCornerRadius {corner_radius::PLOT};
};

/// What the renderer draws in the plot.
enum class ParticleRenderMode : std::uint8_t {
    /// The particles over the plot background.
    particles,
    /// The particles as stacked translucent layers with outlines, with the strongest content as bright traces on top.
    solid,
    /// Only the plot background, while rendering is bypassed.
    background,
    /// Nothing, while the plot is hidden.
    hidden,
};
}  // namespace esgrove::plugin_shared
