/// Implements the position bins of the spectrogram's position profile, their averaging,
/// the hand off to the message thread, and the decibel scale the view draws them on.

#include "ui/PositionProfile.h"

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/ParameterSupport.h"
#include "ui/SpectrogramParticles.h"

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <span>

namespace esgrove::image_control
{
namespace
{
/// Level range below the profile's peak that is drawn, in dB.
constexpr float PROFILE_RANGE_DB {36.0F};
/// Decibels per decade of a power level.
constexpr float DECIBELS_PER_POWER_DECADE {10.0F};
/// Index of the last position bin.
constexpr auto LAST_BIN {static_cast<float>(POSITION_PROFILE_BINS - 1)};
/// Marks the hand off buffer as holding a profile the reader has not taken.
constexpr std::uint8_t FRESH_PROFILE {4};
/// Selects the buffer index from the hand off value.
constexpr std::uint8_t BUFFER_INDEX {3};
}  // namespace

/// Returns the stereo position a bin stands for: +1, full left, for the first and -1, full right, for the last.
double positionProfileBinPosition(const std::size_t bin)
{
    return 1.0 - 2.0 * static_cast<double>(bin) / static_cast<double>(POSITION_PROFILE_BINS - 1);
}

/// Returns the bin whose position is nearest to a finite stereo position. Positions past an edge take its bin.
std::size_t positionProfileBin(const float position)
{
    const float share = (1.0F - std::clamp(position, -1.0F, 1.0F)) * 0.5F;
    return static_cast<std::size_t>(std::lround(share * LAST_BIN));
}

/// Returns how far each bin reaches, from 0 to 1, in dB relative to the profile's peak over PROFILE_RANGE_DB.
/// A profile whose peak is below the quietest level the spectrogram displays draws nothing,
/// so what is left of a signal that ended does not stay on screen.
PositionProfile positionProfileShares(const PositionProfile& profile)
{
    PositionProfile shares {};
    const float peak = std::ranges::max(profile);
    if (peak < MIN_DISPLAY_LEVEL) {
        return shares;
    }
    std::ranges::transform(profile, shares.begin(), [peak](const float level) {
        if (level <= 0.0F) {
            return 0.0F;
        }
        const float decibels = DECIBELS_PER_POWER_DECADE * std::log10(level / peak);
        return std::clamp(1.0F + decibels / PROFILE_RANGE_DB, 0.0F, 1.0F);
    });
    return shares;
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
        tier[positionProfileBin(point.position)] += (1.0F - retained) * point.level;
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
