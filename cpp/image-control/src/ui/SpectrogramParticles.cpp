/// Implements the frequency axis scales and SpectrogramParticleBuilder:
/// the auto-scaled brightness, size, spread, and colour of the particle of each analyzed bin.

#include "ui/SpectrogramParticles.h"

#include "Parameters.h"
#include "plugin-shared/analysis/SpatialAnalyzer.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <span>
#include <vector>

namespace esgrove::image_control
{
namespace
{
/// Level range below the auto-scale reference from the faintest to the brightest particle, in dB.
constexpr float DISPLAY_RANGE_DB {36.0F};
/// How much steeper the contrast curve gets from no contrast to full contrast, as an addition to its exponent.
constexpr float CONTRAST_EXPONENT_RANGE {3.0F};
/// How far the pivot of the contrast curve moves up from the middle of the display range at full contrast,
/// so more of the quieter range darkens and only the strongest content stays bright.
constexpr float CONTRAST_PIVOT_SHIFT {0.2F};
/// Extra contrast four octaves above HIGH_CONTRAST_START_FREQUENCY (16 kHz), where dense highs would blur together.
constexpr float HIGH_CONTRAST_BOOST {0.25F};
/// Frequency from which the extra contrast of the highs rises, in Hz.
constexpr float HIGH_CONTRAST_START_FREQUENCY {1000.0F};
/// Inverse octave span of the high-frequency contrast ramp (four octaves from 1 kHz to 16 kHz).
constexpr float HIGH_CONTRAST_INV_OCTAVES {0.25F};
/// Tilt added to the displayed level per octave above the pivot, in dB.
/// Music falls by about this much per octave, so the tilt shows the bass, the mids,
/// and the highs about equally bright instead of leaving the highs faint.
/// It changes only the brightness and size of the particles, not their positions or colours.
constexpr float TILT_DB_PER_OCTAVE {3.0F};
/// Frequency where the tilt is 0 dB, in Hz.
constexpr float TILT_PIVOT_FREQUENCY {1000.0F};
/// Rate at which the auto-scale reference falls after the loudest bin gets quieter, in dB per second.
/// It rises at once, so a loud onset never saturates the picture.
constexpr double AUTO_SCALE_RELEASE_DB_PER_SECOND {12.0};
/// Size of the faintest particle relative to the loudest, so louder content draws larger dots.
constexpr float MIN_PARTICLE_SIZE {0.5F};
/// Weakest particle weight that is still drawn. Fainter particles would not show.
constexpr float MIN_PARTICLE_WEIGHT {1.0e-4F};
/// Level range below the display range over which faint content fades out as haze, in dB.
/// Content this far below the bottom of the display range draws nothing.
constexpr float HAZE_RANGE_DB {24.0F};
/// Share of the display range above its bottom over which the haze crossfades into the particle cores,
/// so the faintest drawn cores, which the contrast curve keeps dark, do not leave a gap above the haze.
constexpr float HAZE_FADE_SHARE {0.25F};
/// Weight of the haze at the bottom of the display range, relative to the full weight of the loudest particle.
/// The haze spreads over a much larger area than a core, so it stays dim even where many bins overlap.
constexpr float HAZE_BRIGHTNESS {0.006F};
/// Time constant of the hop-weighting flash, in seconds, independent of particle persistence.
constexpr double FLASH_SECONDS {0.04};
/// Horizontal spread of a particle relative to the distance to its neighbours,
/// so neighbouring bins blend into a continuous trace at the low frequencies.
constexpr float PARTICLE_SIGMA_PER_SPACING {0.35F};
/// Number of steps in the frequency colour table.
constexpr std::size_t FREQUENCY_COLOUR_STEPS {1024};
/// Quietest level the brightness is computed for, which keeps the logarithm finite.
constexpr float SILENT_LEVEL {1.0e-12F};
/// Decibels per decade of a power level.
constexpr float DECIBELS_PER_POWER_DECADE {10.0F};

/// Rec. 709 relative luminance weight of the linear red primary.
constexpr float LUMINANCE_RED {0.2126F};
/// Rec. 709 relative luminance weight of the linear green primary.
constexpr float LUMINANCE_GREEN {0.7152F};
/// Rec. 709 relative luminance weight of the linear blue primary.
constexpr float LUMINANCE_BLUE {0.0722F};
/// Luminance the particle frequency colours are brightened towards.
/// The red bass and the blue highs are much darker than the yellow and green mids,
/// so their particles get a gain of up to MAX_LUMINANCE_GAIN, which keeps their hues.
constexpr float TARGET_LUMINANCE {0.45F};
/// Largest brightness gain of a particle frequency colour, which keeps the compensation partial.
constexpr float MAX_LUMINANCE_GAIN {1.6F};

/// HTK mel scale factor, as in AudioBatch's spectrogram.
constexpr double MEL_SCALE {2595.0};
/// HTK mel corner frequency, in Hz.
constexpr double MEL_CORNER_FREQUENCY {700.0};
/// Base of the logarithm in the HTK mel definition.
constexpr double MEL_LOGARITHM_BASE {10.0};

/// Ratio of the highest to the lowest frequency of the axis.
constexpr double AXIS_FREQUENCY_RATIO {static_cast<double>(MAX_FREQUENCY) / AXIS_MIN_FREQUENCY};

/// Cached natural logarithm of AXIS_FREQUENCY_RATIO, initialized once at first axis query.
double logFrequencySpan()
{
    static const double span = std::log(AXIS_FREQUENCY_RATIO);
    return span;
}

/// Cached HTK mel value of AXIS_MIN_FREQUENCY.
double minimumMel()
{
    static const double lowest = frequencyToMel(AXIS_MIN_FREQUENCY);
    return lowest;
}

/// Cached HTK mel span between AXIS_MIN_FREQUENCY and MAX_FREQUENCY.
double melSpan()
{
    static const double span = frequencyToMel(static_cast<double>(MAX_FREQUENCY)) - minimumMel();
    return span;
}

/// Builds the particle colour of evenly spaced shares of the frequency axis:
/// the frequency colour, partially brightened towards an even luminance with its hue kept,
/// so the dark red bass and blue highs are not much fainter than the mids at the same weight.
std::vector<LinearColour> buildFrequencyColours()
{
    std::vector<LinearColour> table(FREQUENCY_COLOUR_STEPS);
    for (std::size_t step = 0; step < FREQUENCY_COLOUR_STEPS; ++step) {
        const LinearColour colour
            = frequencyColour(static_cast<float>(step) / static_cast<float>(FREQUENCY_COLOUR_STEPS - 1));
        const float luminance
            = LUMINANCE_RED * colour.red + LUMINANCE_GREEN * colour.green + LUMINANCE_BLUE * colour.blue;
        const float gain = std::clamp(std::sqrt(TARGET_LUMINANCE / luminance), 1.0F, MAX_LUMINANCE_GAIN);
        table[step] = {.red = colour.red * gain, .green = colour.green * gain, .blue = colour.blue * gain};
    }
    return table;
}

/// Returns how much of the haze a point draws from its unclamped share of the display range:
/// none HAZE_RANGE_DB below the range, rising linearly in dB to all of it at the bottom of the range,
/// and fading out again over the bottom HAZE_FADE_SHARE of the range as the particle cores take over.
float hazeLevel(const float share)
{
    if (share < 0.0F) {
        return std::clamp(1.0F + share * (DISPLAY_RANGE_DB / HAZE_RANGE_DB), 0.0F, 1.0F);
    }
    return std::clamp(1.0F - share / HAZE_FADE_SHARE, 0.0F, 1.0F);
}

/// Rejects malformed display results before logarithms, axis transforms, or palette indexing can consume them.
/// Finite positions and coherence are clamped later, but invalid geometry and power are discarded.
bool validPoint(const plugin_shared::SpectralPoint& point)
{
    return std::isfinite(point.frequency) && std::isfinite(point.reassignedFrequency) && std::isfinite(point.spacing)
        && std::isfinite(point.position) && std::isfinite(point.level) && std::isfinite(point.coherence)
        && point.frequency >= MIN_FREQUENCY && point.frequency <= MAX_FREQUENCY
        && point.reassignedFrequency >= MIN_FREQUENCY && point.reassignedFrequency <= MAX_FREQUENCY
        && point.spacing >= 0.0F && point.level > 0.0F;
}
}  // namespace

/// Returns where a frequency lies on the frequency axis, from 0 at AXIS_MIN_FREQUENCY to 1 at MAX_FREQUENCY.
double frequencyToShare(const double frequency, const FrequencyScale scale)
{
    switch (scale) {
        case FrequencyScale::logarithmic: {
            return std::log(frequency / AXIS_MIN_FREQUENCY) / logFrequencySpan();
        }
        case FrequencyScale::mel: {
            return (frequencyToMel(frequency) - minimumMel()) / melSpan();
        }
    }
    return 0.0;
}

/// Returns the frequency at a share of the frequency axis, the inverse of frequencyToShare.
double shareToFrequency(const double share, const FrequencyScale scale)
{
    switch (scale) {
        case FrequencyScale::logarithmic: {
            return AXIS_MIN_FREQUENCY * std::pow(AXIS_FREQUENCY_RATIO, share);
        }
        case FrequencyScale::mel: {
            return melToFrequency(minimumMel() + share * melSpan());
        }
    }
    return 0.0;
}

/// Returns the place of a frequency in the frequency colours,
/// from 0 at MIN_FREQUENCY and below to 1 at MAX_FREQUENCY on a logarithmic scale of its own,
/// so the colours do not depend on the axis.
double frequencyColourShare(const double frequency)
{
    static const double span = std::log(LOG_FREQUENCY_RATIO);
    return std::clamp(std::log(frequency / static_cast<double>(MIN_FREQUENCY)) / span, 0.0, 1.0);
}

/// Returns the HTK mel value of a frequency, the same definition as AudioBatch's spectrogram.
double frequencyToMel(const double frequency)
{
    return MEL_SCALE * std::log10(1.0 + frequency / MEL_CORNER_FREQUENCY);
}

/// Returns the frequency of an HTK mel value, the inverse of frequencyToMel.
double melToFrequency(const double mel)
{
    return MEL_CORNER_FREQUENCY * (std::pow(MEL_LOGARITHM_BASE, mel / MEL_SCALE) - 1.0);
}

/// Returns the brightness of a level from its share of the display range, both from 0 to 1,
/// through an S-curve set by the contrast.
/// The curve is s^g / (s^g + (p · (1 − s) / (1 − p))^g), which passes through 0, ½ at the pivot p, and 1.
/// The contrast raises the exponent g from 1 and moves the pivot up from the middle of the range,
/// so quiet content darkens, loud content brightens, and the steep part between them separates the two.
/// No contrast leaves the share unchanged, linear in dB.
float contrastCurve(const float share, const float contrast)
{
    const float clampedShare = std::clamp(share, 0.0F, 1.0F);
    const float clampedContrast = std::clamp(contrast, 0.0F, 1.0F + HIGH_CONTRAST_BOOST);
    const float exponent = 1.0F + CONTRAST_EXPONENT_RANGE * clampedContrast;
    const float pivot = 0.5F + CONTRAST_PIVOT_SHIFT * clampedContrast;
    const float rising = std::pow(clampedShare, exponent);
    const float falling = std::pow(pivot * (1.0F - clampedShare) / (1.0F - pivot), exponent);
    return rising / (rising + falling);
}

/// Returns the setting plus a high-frequency contrast boost, rising along the logarithmic frequency axis.
/// The ramp starts at HIGH_CONTRAST_START_FREQUENCY and reaches HIGH_CONTRAST_BOOST at HIGH_CONTRAST_FULL_FREQUENCY.
/// This makes the strongest content clearer in dense, noisy highs.
float frequencyContrast(const float frequency, const float contrast)
{
    const float ramp
        = std::log2(std::max(frequency, MIN_FREQUENCY) / HIGH_CONTRAST_START_FREQUENCY) * HIGH_CONTRAST_INV_OCTAVES;
    return contrast + HIGH_CONTRAST_BOOST * std::clamp(ramp, 0.0F, 1.0F);
}

/// Creates a builder with no particles and the frequency colour table.
SpectrogramParticleBuilder::SpectrogramParticleBuilder() : frequencyColours(buildFrequencyColours())
{
    resetLevel();
}

/// Returns the particles added since the last clear.
std::span<const Particle> SpectrogramParticleBuilder::particles() const noexcept
{
    return collected;
}

/// Turns the points of one analyzed frame into particles.
/// Points quieter than MIN_DISPLAY_LEVEL are dropped before they can move the reference.
/// A particle's level in dB gets the spectral tilt,
/// and its share of the display range below the auto-scale reference goes through the contrast curve,
/// which keeps the noise floor dark and sets the particle's brightness, size, and halo.
/// Content up to HAZE_RANGE_DB below the display range draws a dim haze instead,
/// which crossfades into the cores at the bottom of the range.
/// A particle sits at its bin's reassigned frequency, so a sine's main lobe shares one horizontal position.
/// All tiers at one deadline use a common reference based on the latest peak retained for every tier.
/// The reference rises at once and releases by 12 dB per second of shared audio time.
/// A particle's weight is the share of a short flash its own tier's hop stands for.
/// This reduces brightness differences from tier cadence, but the nonlinear flash is not exactly cadence invariant.
/// Long persistence lets steady content build up for longer,
/// so the weight shrinks with the square root of the persistence to keep the picture from saturating.
void SpectrogramParticleBuilder::addFrame(
    const std::span<const plugin_shared::SpectralPoint> points,
    const plugin_shared::SpectralFrameInfo& frame
)
{
    if (frame.tierIndex >= plugin_shared::ANALYSIS_TIER_COUNT || !std::isfinite(frame.frameSeconds)
        || frame.frameSeconds <= 0.0 || !std::isfinite(frame.endSeconds) || frame.endSeconds < lastEndSeconds)
    {
        return;
    }
    if (pendingCount > 0 && !juce::approximatelyEqual(frame.endSeconds, pendingEndSeconds)) {
        if (frame.endSeconds < pendingEndSeconds) {
            return;
        }
        finishDeadline();
    }
    auto& pending = pendingFrames[frame.tierIndex];
    // A tier contributes only once per deadline. Repeated or malformed metadata cannot overrun the group.
    for (std::size_t index = 0; index < pendingCount; ++index) {
        if (pendingOrder[index] == frame.tierIndex) {
            return;
        }
    }
    pending.points.clear();
    pending.tiltedDecibels.clear();
    pending.frameSeconds = frame.frameSeconds;
    float loudest = MIN_REFERENCE_DB;
    for (const auto& point : points) {
        if (!validPoint(point) || point.level < MIN_DISPLAY_LEVEL) {
            continue;
        }
        const float tilt = TILT_DB_PER_OCTAVE * std::log2(point.frequency / TILT_PIVOT_FREQUENCY);
        const float decibels = DECIBELS_PER_POWER_DECADE * std::log10(std::max(point.level, SILENT_LEVEL)) + tilt;
        pending.points.push_back(point);
        pending.tiltedDecibels.push_back(decibels);
        loudest = std::max(loudest, decibels);
    }
    tierPeaks[frame.tierIndex] = loudest;
    pendingOrder[pendingCount++] = frame.tierIndex;
    pendingEndSeconds = frame.endSeconds;
    if (frame.lastAtTime) {
        finishDeadline();
    }
}

/// Accepts a sequential, single-tier stream whose hop also advances its audio clock.
/// Multi-tier analyzer clients must use the metadata overload so simultaneous hops are not counted twice.
void SpectrogramParticleBuilder::addFrame(
    const std::span<const plugin_shared::SpectralPoint> points,
    const double frameSeconds
)
{
    addFrame(
        points,
        plugin_shared::SpectralFrameInfo {.frameSeconds = frameSeconds, .endSeconds = lastEndSeconds + frameSeconds}
    );
}

/// Advances the shared reference once, after all retained tier peaks at this deadline have been updated.
void SpectrogramParticleBuilder::finishDeadline()
{
    const double elapsed = pendingEndSeconds - lastEndSeconds;
    const double released = static_cast<double>(referenceDecibels) - AUTO_SCALE_RELEASE_DB_PER_SECOND * elapsed;
    const float loudest = *std::ranges::max_element(tierPeaks);
    referenceDecibels = std::max(static_cast<float>(released), loudest);
    lastEndSeconds = pendingEndSeconds;
    for (std::size_t index = 0; index < pendingCount; ++index) {
        appendParticles(pendingFrames[pendingOrder[index]]);
    }
    pendingCount = 0;
}

/// Colours a pending tier with the common reference, retaining its own hop's flash weight.
void SpectrogramParticleBuilder::appendParticles(const PendingSpectralFrame& frame)
{
    const auto flash = static_cast<float>(
        (1.0 - std::exp(-frame.frameSeconds / FLASH_SECONDS))
        * std::sqrt(DEFAULT_PERSISTENCE_SECONDS / persistenceSeconds)
    );
    const float floorDecibels = referenceDecibels - DISPLAY_RANGE_DB;
    for (std::size_t index = 0; index < frame.points.size(); ++index) {
        const auto& point = frame.points[index];
        const float rangeShare = (frame.tiltedDecibels[index] - floorDecibels) / DISPLAY_RANGE_DB;
        const float share = std::clamp(rangeShare, 0.0F, 1.0F);
        const float emphasis = contrastCurve(share, frequencyContrast(point.frequency, static_cast<float>(contrast)));
        const float coreWeight = emphasis * flash;
        const float hazeWeight = hazeLevel(rangeShare) * HAZE_BRIGHTNESS * flash;
        const float weight = coreWeight + hazeWeight;
        if (weight < MIN_PARTICLE_WEIGHT) {
            continue;
        }

        const auto frequency = static_cast<double>(point.reassignedFrequency);
        // The distance to the neighbouring bins on the axis depends on the frequency and the scale.
        const double halfSpacing = static_cast<double>(point.spacing) * 0.5;
        const double spacingShare = frequencyToShare(frequency + halfSpacing, scale)
            - frequencyToShare(std::max(static_cast<double>(MIN_FREQUENCY), frequency - halfSpacing), scale);
        const LinearColour colour = pointColour(point);
        collected.push_back({
            .x = static_cast<float>(frequencyToShare(frequency, scale)),
            .y = (1.0F - std::clamp(point.position, -1.0F, 1.0F)) * 0.5F,
            .spread = static_cast<float>(spacingShare) * PARTICLE_SIGMA_PER_SPACING,
            .red = colour.red * weight,
            .green = colour.green * weight,
            .blue = colour.blue * weight,
            .size = MIN_PARTICLE_SIZE + (1.0F - MIN_PARTICLE_SIZE) * emphasis,
            .emphasis = emphasis,
            .haze = hazeWeight / weight,
        });
    }
}

/// Drops the collected particles, keeping their memory for the next ones.
void SpectrogramParticleBuilder::clear() noexcept
{
    collected.clear();
}

/// Returns the auto-scale reference, the tilted level in dB that draws the brightest particles.
float SpectrogramParticleBuilder::referenceLevel() const noexcept
{
    return referenceDecibels;
}

/// Drops the auto-scale reference to its lowest level, so it starts over from the next frame,
/// such as after the analysis is cleared.
void SpectrogramParticleBuilder::resetLevel() noexcept
{
    referenceDecibels = MIN_REFERENCE_DB;
    tierPeaks.fill(MIN_REFERENCE_DB);
    lastEndSeconds = 0.0;
    pendingEndSeconds = 0.0;
    pendingCount = 0;
    for (auto& frame : pendingFrames) {
        frame.points.clear();
        frame.tiltedDecibels.clear();
    }
}

/// Sets the contrast of the level curve for new particles, from 0 for linear in dB to 1 for the steepest S-curve.
void SpectrogramParticleBuilder::setContrast(const double newContrast) noexcept
{
    if (std::isfinite(newContrast)) {
        contrast = std::clamp(newContrast, 0.0, 1.0);
    }
}

/// Selects frequency or phase colours for new particles.
void SpectrogramParticleBuilder::setColours(const SpectrogramColours newColours) noexcept
{
    colours = newColours;
}

/// Sets the frequency scale new particles are placed on.
void SpectrogramParticleBuilder::setFrequencyScale(const FrequencyScale newScale) noexcept
{
    scale = newScale;
}

/// Sets the time constant of the particle fade, clamped to the persistence range.
void SpectrogramParticleBuilder::setPersistence(const double seconds) noexcept
{
    if (std::isfinite(seconds)) {
        persistenceSeconds = std::clamp(seconds, MIN_PERSISTENCE_SECONDS, MAX_PERSISTENCE_SECONDS);
    }
}

/// Returns the colour of a particle: its frequency colour, or its phase colour from its coherence.
LinearColour SpectrogramParticleBuilder::pointColour(const plugin_shared::SpectralPoint& point) const
{
    if (colours == SpectrogramColours::frequency) {
        const double share = frequencyColourShare(static_cast<double>(point.frequency));
        return frequencyColours[static_cast<std::size_t>(share * static_cast<double>(FREQUENCY_COLOUR_STEPS - 1))];
    }
    return phaseColour(point.coherence);
}
}  // namespace esgrove::image_control
