/// Declares ScopeParticleBuilder, which turns stereo samples into the particles of the Lissajous
/// and Polar sample displays inside a viewport of the plot, as dots or as a connected trace.

#pragma once

#include "plugin-shared/ui/particles/Particle.h"
#include "scope/ScopeColours.h"
#include "scope/ScopeSettings.h"

#include <array>
#include <cstddef>
#include <span>
#include <vector>

namespace esgrove::ms_control
{
/// Largest number of particles that one call of `build` makes.
constexpr std::size_t MAX_SCOPE_PARTICLES {16'384};
/// Sum of the weights of the particles of one second of audio in a sample display, before the colour.
/// A particle's weight multiplies its colour, so it sets how bright a sample draws.
/// Pink noise spreads it over the whole plot, and speech gathers it on one line,
/// so the value is a balance that shows both, chosen by eye with the solid layer levels of the renderer.
constexpr double SCOPE_PARTICLE_WEIGHT_PER_SECOND {450.0};

/// Size of a scope particle relative to the renderer's largest one,
/// small enough to keep the lines of a dense trace apart.
constexpr float SCOPE_PARTICLE_SIZE {0.8F};
/// Height in logical pixels of the square plot that the weights of the particles were chosen in.
constexpr float REFERENCE_PLOT_HEIGHT {340.0F};

/// The part of the plot that one display draws in, as a rectangle in shares of the plot.
struct ScopeViewport final {
    /// Left edge, from 0 at the left edge of the plot.
    float x {0.0F};
    /// Top edge, from 0 at the top edge of the plot.
    float y {0.0F};
    /// Width as a share of the plot width.
    float width {1.0F};
    /// Height as a share of the plot height.
    float height {1.0F};
    /// Width of the whole plot divided by its height, which the display needs to keep its own aspect.
    float plotAspect {1.0F};
    /// Height of the whole plot in logical pixels, which decides how densely the particles lie.
    float plotHeight {REFERENCE_PLOT_HEIGHT};
};

/// Where a display of a fixed shape sits in its viewport.
struct ScopeFit final {
    /// Horizontal place of the display's origin, in shares of the plot width.
    float originX {0.0F};
    /// Vertical place of the display's origin, in shares of the plot height.
    float originY {0.0F};
    /// Distance from the origin to the edge of the display, in shares of the plot height.
    double radius {0.0};
};

[[nodiscard]] ScopeFit fitScopeDisplay(const ScopeViewport& viewport, ScopeDisplay display) noexcept;
[[nodiscard]] double scopeSizeRatio(const ScopeViewport& viewport, ScopeDisplay display) noexcept;

/// How and where `build` draws the samples.
struct ScopeDrawing final {
    /// The rectangle that receives the particles.
    ScopeViewport viewport {};
    /// Either `lissajous` or `polarSample`.
    ScopeDisplay display {ScopeDisplay::lissajous};
    /// Whether successive samples are connected.
    ScopeTrace trace {ScopeTrace::dots};
    /// Linear gain of the points, such as from `ScopeGain`.
    float gain {1.0F};
    /// Factor of the particle weights, 1 for the default persistence.
    double weight {1.0};
};

/// One sample of one band, with the sample before it, where its segment of the trace starts.
struct ScopeSegment final {
    /// The sample to draw.
    ColouredSample sample;
    /// Left channel at the start of the segment.
    float fromLeft {0.0F};
    /// Right channel at the start of the segment.
    float fromRight {0.0F};
    /// Number of particles the segment draws.
    std::size_t particleCount {1};
};

/// Builds the particles of the time-domain displays from successive blocks of one stereo signal.
/// The colours and the trace continue from one block to the next.
/// It belongs to one thread and never touches the audio path.
class ScopeParticleBuilder final
{
public:
    explicit ScopeParticleBuilder(double sampleRate);

    [[nodiscard]] std::span<const plugin_shared::Particle> build(
        std::span<const float> left,
        std::span<const float> right,
        const ScopeDrawing& drawing
    );

    void setColours(ScopeColours newColours) noexcept;

private:
    void appendParticles(const ScopeSegment& segment, const ScopeDrawing& drawing, double weight);
    void collectSegments(std::span<const float> left, std::span<const float> right, const ScopeDrawing& drawing);

    /// Colours of the samples.
    ScopeColouring colouring;
    /// The last sample of each band, where the next segment starts.
    std::array<ColouredSample, SCOPE_BAND_COUNT> previous {};
    /// Segments of the current block, with `bandCount` of them for each finite sample.
    std::vector<ScopeSegment> segments;
    /// The particles of the current block.
    std::vector<plugin_shared::Particle> particles;

    /// The selected scheme.
    ScopeColours colours {ScopeColours::level};
    /// Number of bands of each sample in the selected scheme.
    std::size_t bandCount {1};
    /// Summed particle weight of one sample.
    double sampleWeight;
    /// Whether `previous` holds the sample before the next one.
    bool connected {false};
};
}  // namespace esgrove::ms_control
