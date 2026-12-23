/// Declares Direct3DParticleTimer, which measures the GPU time of frames without waiting for them.

#pragma once

#include "plugin-shared/ui/particles/direct3d/Direct3DSupport.h"

#include <array>
#include <cstddef>
#include <optional>

namespace esgrove::plugin_shared
{
/// How many frames can wait for their result. More frames in flight are drawn without a measurement.
constexpr std::size_t PARTICLE_TIMER_FRAME_COUNT {64};

/// Queries of one measured frame.
struct ParticleTimerQueries {
    /// Tells the timestamp frequency, and whether the timestamps can be compared.
    ComPtr<ID3D11Query> disjoint;
    /// Timestamp at the start of the frame.
    ComPtr<ID3D11Query> begin;
    /// Timestamp at the end of the frame.
    ComPtr<ID3D11Query> end;
};

/// Measures frames with timestamp queries. Used on the thread of the immediate context only.
class Direct3DParticleTimer final
{
public:
    Direct3DParticleTimer(ID3D11Device& device, ID3D11DeviceContext& deviceContext);

    ~Direct3DParticleTimer() = default;

    Direct3DParticleTimer(const Direct3DParticleTimer&) = delete;
    Direct3DParticleTimer(Direct3DParticleTimer&&) = delete;
    Direct3DParticleTimer& operator=(const Direct3DParticleTimer&) = delete;
    Direct3DParticleTimer& operator=(Direct3DParticleTimer&&) = delete;

    [[nodiscard]] std::optional<double> takeMilliseconds();

    void begin();
    void end();

private:
    /// Context that the queries run in. Owned by the device, which outlives the timer.
    ID3D11DeviceContext& context;
    /// Queries of the frames in flight, used in turn.
    std::array<ParticleTimerQueries, PARTICLE_TIMER_FRAME_COUNT> frames;
    /// Index of the oldest frame without a taken result.
    std::size_t oldest {0};
    /// Number of measured frames without a taken result.
    std::size_t waiting {0};
    /// Whether a measured frame has begun.
    bool measuring {false};
    /// Whether every query exists.
    bool usable {false};
};
}  // namespace esgrove::plugin_shared
