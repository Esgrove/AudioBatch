/// Implements Direct3DParticleTimer: a ring of timestamp queries that are read once the GPU has finished them.

#include "plugin-shared/ui/particles/direct3d/Direct3DParticleTimer.h"

#include "plugin-shared/ui/particles/direct3d/Direct3DSupport.h"

#include <algorithm>
#include <array>
#include <optional>

namespace esgrove::plugin_shared
{
namespace
{
/// Milliseconds in a second.
constexpr double MILLISECONDS_PER_SECOND {1000.0};

/// Creates one query. Returns a null pointer when the device cannot.
ComPtr<ID3D11Query> createQuery(ID3D11Device& device, const D3D11_QUERY type)
{
    const CD3D11_QUERY_DESC description(type);
    ComPtr<ID3D11Query> query;
    if (FAILED(device.CreateQuery(&description, query.GetAddressOf()))) {
        query.Reset();
    }
    return query;
}

/// Creates the queries of every frame.
std::array<ParticleTimerQueries, PARTICLE_TIMER_FRAME_COUNT> createFrames(ID3D11Device& device)
{
    std::array<ParticleTimerQueries, PARTICLE_TIMER_FRAME_COUNT> created;
    for (auto& frame : created) {
        frame = {
            .disjoint = createQuery(device, D3D11_QUERY_TIMESTAMP_DISJOINT),
            .begin = createQuery(device, D3D11_QUERY_TIMESTAMP),
            .end = createQuery(device, D3D11_QUERY_TIMESTAMP),
        };
    }
    return created;
}
}  // namespace

/// Creates the queries. A device without them leaves the timer idle.
Direct3DParticleTimer::Direct3DParticleTimer(ID3D11Device& device, ID3D11DeviceContext& deviceContext) :
    context(deviceContext),
    frames(createFrames(device)),
    usable(std::ranges::all_of(frames, [](const ParticleTimerQueries& frame) {
        return frame.disjoint != nullptr && frame.begin != nullptr && frame.end != nullptr;
    }))
{}

/// Returns the GPU time of the oldest measured frame once the GPU has finished it, without waiting.
/// Each result is returned once, in the order of the frames.
/// A frame whose timestamps cannot be compared, such as after a change of the clock, returns a negative time.
std::optional<double> Direct3DParticleTimer::takeMilliseconds()
{
    if (waiting == 0) {
        return std::nullopt;
    }
    const auto& frame = frames.at(oldest);
    D3D11_QUERY_DATA_TIMESTAMP_DISJOINT clock {};
    UINT64 begun {0};
    UINT64 ended {0};
    if (context.GetData(frame.disjoint.Get(), &clock, sizeof(clock), D3D11_ASYNC_GETDATA_DONOTFLUSH) != S_OK
        || context.GetData(frame.begin.Get(), &begun, sizeof(begun), D3D11_ASYNC_GETDATA_DONOTFLUSH) != S_OK
        || context.GetData(frame.end.Get(), &ended, sizeof(ended), D3D11_ASYNC_GETDATA_DONOTFLUSH) != S_OK)
    {
        return std::nullopt;
    }
    oldest = (oldest + 1) % frames.size();
    --waiting;
    if (clock.Disjoint != FALSE || clock.Frequency == 0 || ended < begun) {
        return -1.0;
    }
    return static_cast<double>(ended - begun) * MILLISECONDS_PER_SECOND / static_cast<double>(clock.Frequency);
}

/// Starts measuring a frame, unless too many results are still waiting.
void Direct3DParticleTimer::begin()
{
    measuring = usable && waiting < frames.size();
    if (measuring) {
        const auto& frame = frames.at((oldest + waiting) % frames.size());
        context.Begin(frame.disjoint.Get());
        context.End(frame.begin.Get());
    }
}

/// Ends the measurement of the frame that begin started.
void Direct3DParticleTimer::end()
{
    if (measuring) {
        const auto& frame = frames.at((oldest + waiting) % frames.size());
        context.End(frame.end.Get());
        context.End(frame.disjoint.Get());
        ++waiting;
        measuring = false;
    }
}
}  // namespace esgrove::plugin_shared
