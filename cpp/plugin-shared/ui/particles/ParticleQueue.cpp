/// Implements ParticleQueue: the bounded collection of particles and the hand-over of the pending work.

#include "plugin-shared/ui/particles/ParticleQueue.h"

#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "plugin-shared/ui/particles/ParticleLook.h"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <mutex>
#include <span>
#include <utility>

namespace esgrove::plugin_shared
{
namespace
{
/// Longest pending fade, in seconds. A longer fade leaves nothing visible anyway.
constexpr double MAX_PENDING_FADE_SECONDS {10.0};
}  // namespace

/// Returns how many particles wait for the next frame.
std::size_t ParticleQueue::pendingParticleCount()
{
    const std::scoped_lock lock(pendingMutex);
    return pending.particles.size();
}

/// Moves the pending work into the given one, whose particle memory the queue reuses for the next frame.
/// Returns whether there is something to draw, which needs a ready renderer, a shown plot, and an area.
/// Work that cannot be drawn is dropped, except for a clear, which stays pending until a frame carries it out.
bool ParticleQueue::take(ParticleWork& work, const bool ready)
{
    work.particles.clear();
    const std::scoped_lock lock(pendingMutex);
    work.frame = pending.frame;
    pending.frame.fadeSeconds = 0.0;
    if (!ready || work.frame.mode == ParticleRenderMode::hidden || work.frame.plotInSurface.isEmpty()) {
        pending.particles.clear();
        work.clear = false;
        return false;
    }
    std::swap(work.particles, pending.particles);
    work.clear = std::exchange(pending.clear, false);
    return true;
}

/// Hands the settings of the next frame to the render thread.
/// Called on the message thread once per display refresh. Fade times add up until a frame takes them.
void ParticleQueue::submitFrame(const ParticleFrame& frame)
{
    const std::scoped_lock lock(pendingMutex);
    const double fadeSeconds = std::min(pending.frame.fadeSeconds + frame.fadeSeconds, MAX_PENDING_FADE_SECONDS);
    pending.frame = frame;
    pending.frame.fadeSeconds = fadeSeconds;
    pending.frame.persistenceSeconds
        = std::clamp(frame.persistenceSeconds, MIN_PERSISTENCE_SECONDS, MAX_PERSISTENCE_SECONDS);
    if (!std::isfinite(frame.sizeScale) || frame.sizeScale <= 0.0F) {
        pending.frame.sizeScale = 1.0F;
    }
}

/// Hands new particles to the render thread. Called on the producer's thread, such as an analysis worker.
/// Particles add up until the next frame takes them, and clearing first drops the picture
/// and the particles that were still waiting, which belong to what came before the clear.
/// Overflow drops the older waiting batches. A single oversized submission retains only its newest capped tail.
/// The capacity check uses subtraction so even an oversized span cannot overflow the count calculation.
void ParticleQueue::submitParticles(const std::span<const Particle> particles, const bool clear)
{
    const std::scoped_lock lock(pendingMutex);
    if (clear) {
        pending.particles.clear();
        pending.clear = true;
    }
    const auto newest = particles.last(std::min(particles.size(), MAX_PENDING_PARTICLES));
    if (newest.size() > MAX_PENDING_PARTICLES - pending.particles.size()) {
        pending.particles.clear();
    }
    pending.particles.insert(pending.particles.end(), newest.begin(), newest.end());
}
}  // namespace esgrove::plugin_shared
