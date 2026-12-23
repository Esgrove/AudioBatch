/// Declares ParticleQueue, which hands particles and frame settings from their threads to the render thread,
/// and the frame and work that pass through it.
/// It uses no graphics API, so a producer can be tested without a window.

#pragma once

#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "plugin-shared/ui/particles/ParticleLook.h"

#include <juce_graphics/juce_graphics.h>

#include <cstddef>
#include <mutex>
#include <span>
#include <vector>

namespace esgrove::plugin_shared
{
namespace test
{
struct ParticleQueueTestAccess;
}  // namespace test

/// Most particles kept waiting for the render thread.
/// Overflow drops the waiting batches, and an oversized batch retains only its newest particles.
constexpr std::size_t MAX_PENDING_PARTICLES {1'000'000};

/// What one display refresh asks the renderer to draw.
struct ParticleFrame {
    /// Plot rectangle in logical coordinates of the component the renderer is attached to.
    juce::Rectangle<float> plotInSurface;
    /// What to draw in the plot.
    ParticleRenderMode mode {ParticleRenderMode::hidden};
    /// Time by which the picture fades, in seconds.
    double fadeSeconds {0.0};
    /// Time constant of the particle fade, in seconds.
    double persistenceSeconds {DEFAULT_PERSISTENCE_SECONDS};
    /// Factor of the particle sizes, the plot corner radius, and the outline width beyond the scale of the surface.
    /// It is the editor scale where the surface is the untransformed editor.
    float sizeScale {1.0F};
};

/// The work submitted since the last frame.
struct ParticleWork {
    /// Newest frame, with the fade times of the skipped ones added up.
    ParticleFrame frame;
    /// Particles to add to the picture.
    std::vector<Particle> particles;
    /// Whether the picture must be cleared before drawing.
    bool clear {false};
};

/// Collects the work between two frames behind a mutex.
/// submitParticles runs on the producer's thread, submitFrame on the message thread, and take on the render thread.
class ParticleQueue final
{
public:
    ParticleQueue() = default;

    ~ParticleQueue() = default;

    ParticleQueue(const ParticleQueue&) = delete;
    ParticleQueue(ParticleQueue&&) = delete;
    ParticleQueue& operator=(const ParticleQueue&) = delete;
    ParticleQueue& operator=(ParticleQueue&&) = delete;

    [[nodiscard]] std::size_t pendingParticleCount();
    [[nodiscard]] bool take(ParticleWork& work, bool ready);

    void submitFrame(const ParticleFrame& frame);
    void submitParticles(std::span<const Particle> particles, bool clear);

private:
    friend struct test::ParticleQueueTestAccess;

    /// Guards pending.
    std::mutex pendingMutex;
    /// Frame settings and particles submitted but not yet drawn.
    ParticleWork pending;
};
}  // namespace esgrove::plugin_shared
