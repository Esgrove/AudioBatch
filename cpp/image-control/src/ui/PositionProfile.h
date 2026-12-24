/// Declares the position profile of the spectrogram: how much of the signal sits at each stereo position.
/// PositionProfileAccumulator sums the analyzed points into position bins on the analysis worker,
/// and PositionProfileExchange hands its sums to the message thread without either thread waiting.

#pragma once

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/ParameterSupport.h"

#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>
#include <span>
#include <vector>

namespace esgrove::image_control
{
/// Number of position bins of the profile, from full left in the first to full right in the last.
constexpr std::size_t POSITION_PROFILE_BINS {128};

/// Mean power at each position bin, on the scale of the analyzed points' levels. All zeros draw nothing.
using PositionProfile = std::array<float, POSITION_PROFILE_BINS>;

/// Level below the profile's peak that a line marks.
struct PositionProfileTick {
    /// Level relative to the peak, in dB, below 0.
    double decibels {0.0};
    /// How far the level reaches across the profile, from 0 to 1.
    float share {0.0F};
    /// Whether the line has room for its label.
    bool labelled {false};
};

/// Averages the level of the analyzed points at each stereo position over the Persistence time.
/// Not thread safe. The analysis worker owns it.
///
/// Every tier averages its own frames, each weighted by the share of the Persistence time its hop stands for,
/// and the profile is their sum.
/// Steady content therefore reads the same whichever tier analyzes it, although the tiers run at different rates.
class PositionProfileAccumulator
{
public:
    [[nodiscard]] PositionProfile profile() const noexcept;

    void addFrame(
        std::span<const plugin_shared::SpectralPoint> points,
        const plugin_shared::SpectralFrameInfo& frame
    ) noexcept;
    void clear() noexcept;
    void decay(double seconds) noexcept;
    void setPersistence(double seconds) noexcept;

private:
    /// The average of each tier.
    std::array<PositionProfile, plugin_shared::ANALYSIS_TIER_COUNT> tierProfiles {};
    /// Time constant of the average, in seconds.
    double persistenceSeconds {plugin_shared::DEFAULT_PERSISTENCE_SECONDS};
};

/// Passes the newest profile from one writer thread to one reader thread through three buffers,
/// so neither waits for the other and the reader never sees a half written profile.
class PositionProfileExchange
{
public:
    [[nodiscard]] const PositionProfile& latest() noexcept;

    void publish(const PositionProfile& profile) noexcept;

private:
    /// One buffer each for the writer, the reader, and the hand off between them.
    std::array<PositionProfile, 3> buffers {};
    /// Index of the hand off buffer, with a flag set while it holds a profile the reader has not taken.
    std::atomic<std::uint8_t> handOff {1};
    /// Index of the buffer the reader owns. Used only on the reader thread.
    std::uint8_t reading {2};
    /// Index of the buffer the writer owns. Used only on the writer thread.
    std::uint8_t writing {0};
};

[[nodiscard]] double positionProfileBinPosition(std::size_t bin);
[[nodiscard]] PositionProfile positionProfileShares(const PositionProfile& profile, double rangeDecibels);
[[nodiscard]] std::vector<PositionProfileTick> positionProfileTicks(double rangeDecibels, float width);
[[nodiscard]] PositionProfile positionProfileSlopes(const PositionProfile& shares);
}  // namespace esgrove::image_control
