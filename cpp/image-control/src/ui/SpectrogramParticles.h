/// Declares how analyzed bins become the spatial spectrogram's particles:
/// the frequency axis scales and SpectrogramParticleBuilder,
/// which puts frequency across the plot and the stereo position down it.
/// Re-exports the particle and colour types of the shared renderer.
/// None of it touches a component or the GPU, so the analysis worker thread can build particles
/// while the view uses the same axis definitions.

#pragma once

#include "Parameters.h"
#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "plugin-shared/ui/particles/ParticleColours.h"

#include <array>
#include <cstddef>
#include <cstdint>
#include <span>
#include <vector>

namespace esgrove::image_control
{
using plugin_shared::frequencyColour;
using plugin_shared::LinearColour;
using plugin_shared::Particle;
using plugin_shared::phaseColour;
using plugin_shared::toSrgb;

/// Lowest auto-scale reference of the particle brightness, in tilted dB,
/// so silence and noise floors are not scaled up to full brightness.
constexpr float MIN_REFERENCE_DB {-80.0F};

/// Quietest point level that is displayed at all, as calibrated power: -90 dBFS before the tilt.
/// Quieter points draw nothing and do not move the auto-scale reference, so noise never shows.
constexpr float MIN_DISPLAY_LEVEL {1.0e-9F};

/// Lowest frequency of the horizontal axis, in Hz.
/// It lies a little below the lowest analyzed frequency,
/// which leaves room for the position profile at the left of the plot.
constexpr double AXIS_MIN_FREQUENCY {16.0};

/// How the particles are coloured.
/// Frequency colours run from red in the bass through yellow, green, cyan, and blue to violet in the highs,
/// and phase colours from blue for in-phase content to red for anti-phase content.
enum class SpectrogramColours : std::uint8_t {
    frequency,
    phase,
};

/// How frequency maps onto the horizontal axis.
/// The logarithmic scale gives every octave the same width,
/// and the mel scale, as in AudioBatch's spectrogram, gives the bass less room and the high frequencies more.
enum class FrequencyScale : std::uint8_t {
    logarithmic,
    mel,
};

/// Reusable storage for one tier at a common analyzer deadline.
struct PendingSpectralFrame {
    /// Valid display points, retained until all tiers due at the deadline have arrived.
    std::vector<plugin_shared::SpectralPoint> points;
    /// Tilted point levels, in dB, cached for reference selection and particle weighting.
    std::vector<float> tiltedDecibels;
    /// This tier's hop duration, retained independently of the common reference clock.
    double frameSeconds {0.0};
};

/// Turns analyzed frames into particles and collects them until they are taken.
/// Not thread safe. The analysis worker owns it.
class SpectrogramParticleBuilder
{
public:
    SpectrogramParticleBuilder();

    [[nodiscard]] std::span<const Particle> particles() const noexcept;
    [[nodiscard]] float referenceLevel() const noexcept;

    void addFrame(std::span<const plugin_shared::SpectralPoint> points, const plugin_shared::SpectralFrameInfo& frame);
    void addFrame(std::span<const plugin_shared::SpectralPoint> points, double frameSeconds);
    void clear() noexcept;
    void resetLevel() noexcept;

    void setColours(SpectrogramColours newColours) noexcept;
    void setContrast(double newContrast) noexcept;
    void setFrequencyScale(FrequencyScale newScale) noexcept;
    void setPersistence(double seconds) noexcept;

private:
    [[nodiscard]] LinearColour pointColour(const plugin_shared::SpectralPoint& point) const;

    void appendParticles(const PendingSpectralFrame& frame);
    void finishDeadline();

    /// Pending tier frames, with reusable point storage.
    std::array<PendingSpectralFrame, plugin_shared::ANALYSIS_TIER_COUNT> pendingFrames;
    /// Order in which tiers arrived at this deadline, preserved when their particles are emitted.
    std::array<std::size_t, plugin_shared::ANALYSIS_TIER_COUNT> pendingOrder {};
    /// Latest tilted peak of each tier, retained until that tier reports again.
    std::array<float, plugin_shared::ANALYSIS_TIER_COUNT> tierPeaks {};

    /// The particles added since the last clear.
    std::vector<Particle> collected;
    /// Frequency colour of evenly spaced shares of the logarithmic frequency axis.
    std::vector<LinearColour> frequencyColours;
    /// How new particles are coloured.
    SpectrogramColours colours {SpectrogramColours::frequency};
    /// How frequency maps onto the horizontal axis.
    FrequencyScale scale {FrequencyScale::logarithmic};

    /// Contrast of the level curve, from 0 for linear in dB to 1 for the steepest S-curve.
    double contrast {DEFAULT_CONTRAST_PERCENT / MAX_CONTRAST_PERCENT};
    /// End time of the last complete deadline, used once for shared reference release.
    double lastEndSeconds {0.0};
    /// End time shared by the pending frames.
    double pendingEndSeconds {0.0};
    /// Number of pending tiers at this deadline.
    std::size_t pendingCount {0};
    /// Time constant of the particle fade, in seconds, which scales the particle weight.
    double persistenceSeconds {DEFAULT_PERSISTENCE_SECONDS};
    /// Auto-scale reference: the tilted level in dB that draws the brightest particles.
    float referenceDecibels {MIN_REFERENCE_DB};
};

[[nodiscard]] double frequencyToShare(double frequency, FrequencyScale scale);
[[nodiscard]] double frequencyColourShare(double frequency);
[[nodiscard]] double shareToFrequency(double share, FrequencyScale scale);
[[nodiscard]] double frequencyToMel(double frequency);
[[nodiscard]] double melToFrequency(double mel);
[[nodiscard]] float contrastCurve(float share, float contrast);
[[nodiscard]] float frequencyContrast(float frequency, float contrast);

}  // namespace esgrove::image_control
