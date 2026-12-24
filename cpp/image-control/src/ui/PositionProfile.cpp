/// Implements the position bins of the spectrogram's position profile, their averaging,
/// the hand off to the message thread, and the decibel scale the view draws them on.

#include "ui/PositionProfile.h"

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/ParameterSupport.h"
#include "ui/SpectrogramParticles.h"

#include <juce_core/juce_core.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <span>
#include <vector>

namespace esgrove::image_control
{
namespace
{
/// Distance between two level ticks, in dB.
constexpr double TICK_STEP_DB {12.0};
/// Distance between two level ticks where the smaller step would crowd them, in dB.
constexpr double WIDE_TICK_STEP_DB {24.0};
/// Largest range that uses the smaller tick step, in dB.
constexpr double MAX_FINE_TICK_RANGE_DB {48.0};
/// Smallest distance between two ticks, in pixels.
constexpr float MIN_TICK_DISTANCE {8.0F};
/// Smallest distance between two labelled ticks, in pixels.
constexpr float MIN_LABEL_DISTANCE {22.0F};
/// Decibels per decade of a power level.
constexpr float DECIBELS_PER_POWER_DECADE {10.0F};
/// Reach of the smoothing to each side, in bins.
constexpr std::size_t SMOOTHING_REACH {8};
/// Standard deviation of the smoothing, in bins.
/// It rounds the curve and closes the gaps between neighbouring points, and keeps positions 5 bins apart distinct.
constexpr double SMOOTHING_DEVIATION {1.5};
/// Index of the last position bin.
constexpr auto LAST_BIN {static_cast<float>(POSITION_PROFILE_BINS - 1)};
/// Marks the hand off buffer as holding a profile the reader has not taken.
constexpr std::uint8_t FRESH_PROFILE {4};
/// Selects the buffer index from the hand off value.
constexpr std::uint8_t BUFFER_INDEX {3};

/// Returns the smoothing weights by distance.
/// The weight at the bin itself is one, so content at a single position keeps its level.
std::array<float, SMOOTHING_REACH + 1> smoothingWeights()
{
    std::array<float, SMOOTHING_REACH + 1> weights {};
    for (std::size_t distance = 0; distance < weights.size(); ++distance) {
        const double deviations = static_cast<double>(distance) / SMOOTHING_DEVIATION;
        weights.at(distance) = static_cast<float>(std::exp(-0.5 * deviations * deviations));
    }
    return weights;
}

/// Returns the profile with the power of each bin spread over its neighbours.
PositionProfile smoothed(const PositionProfile& profile)
{
    static const auto weights = smoothingWeights();
    PositionProfile result {};
    for (std::size_t bin = 0; bin < POSITION_PROFILE_BINS; ++bin) {
        const std::size_t first = bin - std::min(bin, SMOOTHING_REACH);
        const std::size_t last = std::min(bin + SMOOTHING_REACH, POSITION_PROFILE_BINS - 1);
        for (std::size_t other = first; other <= last; ++other) {
            result.at(bin) += profile.at(other) * weights.at(other > bin ? other - bin : bin - other);
        }
    }
    return result;
}

/// Shares a level between the two bins around a finite stereo position, so a slow pan moves without steps.
/// Positions past an edge take its bin.
void addLevel(PositionProfile& profile, const float position, const float level) noexcept
{
    const float place = (1.0F - std::clamp(position, -1.0F, 1.0F)) * 0.5F * LAST_BIN;
    const auto lower = std::min(static_cast<std::size_t>(place), POSITION_PROFILE_BINS - 2);
    const float upperShare = place - static_cast<float>(lower);
    profile[lower] += level * (1.0F - upperShare);
    profile[lower + 1] += level * upperShare;
}
}  // namespace

/// Returns the stereo position a bin stands for: +1, full left, for the first and -1, full right, for the last.
double positionProfileBinPosition(const std::size_t bin)
{
    return 1.0 - 2.0 * static_cast<double>(bin) / static_cast<double>(POSITION_PROFILE_BINS - 1);
}

/// Returns how far each bin of the smoothed profile reaches, from 0 to 1,
/// in dB relative to its peak over the given range.
/// A profile whose peak is below the quietest level the spectrogram displays draws nothing,
/// so what is left of a signal that ended does not stay on screen.
PositionProfile positionProfileShares(const PositionProfile& profile, const double rangeDecibels)
{
    PositionProfile shares {};
    const auto levels = smoothed(profile);
    const float peak = std::ranges::max(levels);
    if (peak < MIN_DISPLAY_LEVEL) {
        return shares;
    }
    std::ranges::transform(
        levels, shares.begin(), [peak, range = static_cast<float>(rangeDecibels)](const float level) {
            if (level <= 0.0F) {
                return 0.0F;
            }
            const float decibels = DECIBELS_PER_POWER_DECADE * std::log10(level / peak);
            return std::clamp(1.0F + decibels / range, 0.0F, 1.0F);
        }
    );
    return shares;
}

/// Returns the levels to mark across a profile of a width in pixels, from the peak down.
/// The peak and the end of the range are the edges of the profile, so they have no tick.
std::vector<PositionProfileTick> positionProfileTicks(const double rangeDecibels, const float width)
{
    const auto distance = [rangeDecibels, width](const double decibels) {
        return static_cast<float>(decibels / rangeDecibels) * width;
    };
    const bool fine = rangeDecibels <= MAX_FINE_TICK_RANGE_DB && distance(TICK_STEP_DB) >= MIN_TICK_DISTANCE;
    const double step = fine ? TICK_STEP_DB : WIDE_TICK_STEP_DB;
    std::vector<PositionProfileTick> ticks;
    if (distance(step) < MIN_TICK_DISTANCE) {
        return ticks;
    }
    // Crowded labels keep to the round steps, unless the range has none.
    const bool everyLabel = distance(step) >= MIN_LABEL_DISTANCE || rangeDecibels <= WIDE_TICK_STEP_DB;
    for (int index = 1; index * step < rangeDecibels; ++index) {
        const double level = index * step;
        ticks.push_back({
            .decibels = -level,
            .share = static_cast<float>(1.0 - level / rangeDecibels),
            .labelled = everyLabel || juce::exactlyEqual(std::fmod(level, WIDE_TICK_STEP_DB), 0.0),
        });
    }
    return ticks;
}

/// Returns the slope of a smooth curve through the shares at each bin, per bin.
/// The harmonic mean of the neighbouring differences keeps the curve monotone between two bins,
/// so it never overshoots a peak, dips below zero, or rounds off an extreme.
PositionProfile positionProfileSlopes(const PositionProfile& shares)
{
    PositionProfile slopes {};
    for (std::size_t bin = 1; bin + 1 < POSITION_PROFILE_BINS; ++bin) {
        const float before = shares.at(bin) - shares.at(bin - 1);
        const float after = shares.at(bin + 1) - shares.at(bin);
        if (before * after > 0.0F) {
            slopes.at(bin) = 2.0F * before * after / (before + after);
        }
    }
    return slopes;
}

/// Returns the sum of the tiers' averages.
PositionProfile PositionProfileAccumulator::profile() const noexcept
{
    PositionProfile sum {};
    for (const auto& tier : tierProfiles) {
        std::ranges::transform(sum, tier, sum.begin(), std::plus {});
    }
    return sum;
}

/// Moves a tier's average towards the levels of its frame, by the share of the Persistence time its hop stands for.
/// Points too quiet to be displayed are left out, so noise never shows.
void PositionProfileAccumulator::addFrame(
    const std::span<const plugin_shared::SpectralPoint> points,
    const plugin_shared::SpectralFrameInfo& frame
) noexcept
{
    if (frame.tierIndex >= plugin_shared::ANALYSIS_TIER_COUNT || !std::isfinite(frame.frameSeconds)
        || frame.frameSeconds <= 0.0)
    {
        return;
    }
    const auto retained = static_cast<float>(std::exp(-frame.frameSeconds / persistenceSeconds));
    auto& tier = tierProfiles[frame.tierIndex];
    for (float& level : tier) {
        level *= retained;
    }
    for (const auto& point : points) {
        if (!std::isfinite(point.position) || !std::isfinite(point.level) || point.level < MIN_DISPLAY_LEVEL) {
            continue;
        }
        addLevel(tier, point.position, (1.0F - retained) * point.level);
    }
}

/// Forgets every frame.
void PositionProfileAccumulator::clear() noexcept
{
    tierProfiles = {};
}

/// Fades the averages as that much silence would, for time in which no audio arrives to analyze.
void PositionProfileAccumulator::decay(const double seconds) noexcept
{
    const auto retained = static_cast<float>(std::exp(-std::max(0.0, seconds) / persistenceSeconds));
    for (auto& tier : tierProfiles) {
        for (float& level : tier) {
            level *= retained;
        }
    }
}

/// Sets the time constant of the average, clamped to the persistence range.
void PositionProfileAccumulator::setPersistence(const double seconds) noexcept
{
    if (std::isfinite(seconds)) {
        persistenceSeconds
            = std::clamp(seconds, plugin_shared::MIN_PERSISTENCE_SECONDS, plugin_shared::MAX_PERSISTENCE_SECONDS);
    }
}

/// Takes a newly published profile, if any, and returns the newest one.
/// Only the reader thread calls this, and the reference holds its value until the next call.
const PositionProfile& PositionProfileExchange::latest() noexcept
{
    if ((handOff.load(std::memory_order_relaxed) & FRESH_PROFILE) != 0) {
        reading = handOff.exchange(reading, std::memory_order_acq_rel) & BUFFER_INDEX;
    }
    return buffers[reading];
}

/// Copies a profile into the writer's buffer and swaps it with the hand off buffer. Only the writer thread calls this.
void PositionProfileExchange::publish(const PositionProfile& profile) noexcept
{
    buffers[writing] = profile;
    const auto published = static_cast<std::uint8_t>(writing | FRESH_PROFILE);
    writing = handOff.exchange(published, std::memory_order_acq_rel) & BUFFER_INDEX;
}
}  // namespace esgrove::image_control
