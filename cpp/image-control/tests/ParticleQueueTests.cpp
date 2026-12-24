/// Tests ParticleQueue, the bounded hand-off of particles and frame settings to the render thread, entirely on the CPU.

#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>
#include <juce_graphics/juce_graphics.h>

#include <algorithm>
#include <array>
#include <cstddef>
#include <limits>
#include <mutex>
#include <span>
#include <vector>

namespace esgrove::plugin_shared::test
{
/// Asserts the CPU hand-off contract without a renderer.
struct ParticleQueueTestAccess {
    /// Observes a queue that outlives these CPU-only assertions.
    explicit ParticleQueueTestAccess(ParticleQueue& queueToTest) : queue(queueToTest) {}

    /// Leaves the test-owned queue untouched when this non-owning accessor goes out of scope.
    ~ParticleQueueTestAccess() = default;

    ParticleQueueTestAccess(const ParticleQueueTestAccess&) = delete;
    ParticleQueueTestAccess(ParticleQueueTestAccess&&) = delete;
    ParticleQueueTestAccess& operator=(const ParticleQueueTestAccess&) = delete;
    ParticleQueueTestAccess& operator=(ParticleQueueTestAccess&&) = delete;

    /// Checks the entire retained sequence and clear flag while respecting the pending-work mutex.
    void expectPending(const std::span<const Particle> expected, const bool clear) const
    {
        const std::scoped_lock lock(queue.pendingMutex);
        EXPECT_TRUE(
            std::ranges::equal(queue.pending.particles, expected, [](const Particle& actual, const Particle& wanted) {
                return juce::approximatelyEqual(actual.x, wanted.x);
            })
        );
        EXPECT_EQ(queue.pending.clear, clear);
    }

    /// Queue owned by the test, which outlives this accessor.
    ParticleQueue& queue;
};
}  // namespace esgrove::plugin_shared::test

namespace esgrove::image_control::test
{
using plugin_shared::MAX_PENDING_PARTICLES;
using plugin_shared::Particle;
using plugin_shared::ParticleFrame;
using plugin_shared::ParticleQueue;
using plugin_shared::ParticleRenderMode;
using plugin_shared::ParticleWork;
using plugin_shared::test::ParticleQueueTestAccess;

namespace
{
/// A frame that must draw nothing.
struct Case {
    /// Settings of the frame.
    ParticleFrame frame;
    /// Whether the renderer has its resources.
    bool ready {true};
};

/// A frame that shows particles in a plot with an area.
const ParticleFrame SHOWN_FRAME {
    .plotInSurface = {10.0F, 20.0F, 300.0F, 200.0F},
    .mode = ParticleRenderMode::particles,
    .fadeSeconds = 0.5,
};

/// Builds distinct CPU-only markers so the assertions distinguish oldest from newest retained particles.
std::vector<Particle> numberedParticles(const std::size_t count)
{
    std::vector<Particle> particles(count);
    for (std::size_t index = 0; index < count; ++index) {
        particles.at(index).x = static_cast<float>(index);
    }
    return particles;
}
}  // namespace

TEST(ParticleQueue, EmptySubmissionsPreserveWaitingParticles)
{
    ParticleQueue queue;
    const ParticleQueueTestAccess access(queue);
    queue.submitParticles({}, false);
    EXPECT_EQ(queue.pendingParticleCount(), 0U);
    access.expectPending({}, false);

    const auto particles = numberedParticles(3);
    queue.submitParticles(particles, false);
    queue.submitParticles({}, false);
    EXPECT_EQ(queue.pendingParticleCount(), particles.size());
    access.expectPending(particles, false);
}

TEST(ParticleQueue, ExactCapPreservesEveryWaitingParticle)
{
    ParticleQueue queue;
    const ParticleQueueTestAccess access(queue);
    const auto particles = numberedParticles(MAX_PENDING_PARTICLES);
    const std::span<const Particle> batch(particles);
    queue.submitParticles(batch.first(batch.size() - 1), false);
    queue.submitParticles(batch.last(1), false);
    queue.submitParticles({}, false);
    EXPECT_EQ(queue.pendingParticleCount(), MAX_PENDING_PARTICLES);
    access.expectPending(particles, false);
}

TEST(ParticleQueue, RepeatedOverflowReplacesOlderWaitingBatches)
{
    ParticleQueue queue;
    const ParticleQueueTestAccess access(queue);
    const auto particles = numberedParticles(MAX_PENDING_PARTICLES);
    const auto newest = std::span<const Particle>(particles).last(3);
    for (int cycle = 0; cycle < 3; ++cycle) {
        SCOPED_TRACE(cycle);
        queue.submitParticles(particles, false);
        EXPECT_EQ(queue.pendingParticleCount(), MAX_PENDING_PARTICLES);
        access.expectPending(particles, false);
        queue.submitParticles(newest, false);
        EXPECT_EQ(queue.pendingParticleCount(), newest.size());
        access.expectPending(newest, false);
    }
}

TEST(ParticleQueue, OversizedSubmissionRetainsOnlyItsNewestCappedTail)
{
    ParticleQueue queue;
    const ParticleQueueTestAccess access(queue);
    const auto particles = numberedParticles(MAX_PENDING_PARTICLES + 17);
    const std::span<const Particle> batch(particles);
    queue.submitParticles(batch.first(3), false);
    queue.submitParticles(batch, false);
    EXPECT_EQ(queue.pendingParticleCount(), MAX_PENDING_PARTICLES);
    access.expectPending(batch.last(MAX_PENDING_PARTICLES), false);
}

TEST(ParticleQueue, ClearDropsWaitingParticlesAndRemainsPending)
{
    ParticleQueue queue;
    const ParticleQueueTestAccess access(queue);
    const auto particles = numberedParticles(8);
    const std::span<const Particle> batch(particles);
    queue.submitParticles(batch, false);
    queue.submitParticles(batch.last(2), true);
    EXPECT_EQ(queue.pendingParticleCount(), 2U);
    access.expectPending(batch.last(2), true);

    queue.submitParticles(batch.last(1), false);
    const std::array<Particle, 3> afterClear {particles[6], particles[7], particles[7]};
    access.expectPending(afterClear, true);
    queue.submitParticles({}, true);
    EXPECT_EQ(queue.pendingParticleCount(), 0U);
    access.expectPending({}, true);
    queue.submitParticles({}, false);
    access.expectPending({}, true);
}

TEST(ParticleQueue, TakeHandsOverTheWorkOnce)
{
    ParticleQueue queue;
    const auto particles = numberedParticles(3);
    queue.submitParticles(particles, true);
    queue.submitFrame(SHOWN_FRAME);
    ParticleWork work;
    ASSERT_TRUE(queue.take(work, true));
    EXPECT_EQ(work.particles.size(), particles.size());
    EXPECT_TRUE(work.clear);
    EXPECT_EQ(work.frame.plotInSurface, SHOWN_FRAME.plotInSurface);

    // The settings stay for the next frame, while the particles, the clear, and the fade are used up.
    ASSERT_TRUE(queue.take(work, true));
    EXPECT_TRUE(work.particles.empty());
    EXPECT_FALSE(work.clear);
    EXPECT_DOUBLE_EQ(work.frame.fadeSeconds, 0.0);
    EXPECT_EQ(work.frame.mode, SHOWN_FRAME.mode);
}

TEST(ParticleQueue, FadeTimesOfSkippedFramesAddUpToABound)
{
    ParticleQueue queue;
    ParticleWork work;
    queue.submitFrame(SHOWN_FRAME);
    queue.submitFrame(SHOWN_FRAME);
    ASSERT_TRUE(queue.take(work, true));
    EXPECT_DOUBLE_EQ(work.frame.fadeSeconds, 1.0);
    for (int frame = 0; frame < 100; ++frame) {
        queue.submitFrame(SHOWN_FRAME);
    }
    ASSERT_TRUE(queue.take(work, true));
    EXPECT_DOUBLE_EQ(work.frame.fadeSeconds, 10.0);
}

TEST(ParticleQueue, UndrawableFramesDropParticlesButKeepTheClear)
{
    auto hidden = SHOWN_FRAME;
    hidden.mode = ParticleRenderMode::hidden;
    auto empty = SHOWN_FRAME;
    empty.plotInSurface = {};
    for (const auto& [frame, ready] :
         {Case {.frame = hidden}, Case {.frame = empty}, Case {.frame = SHOWN_FRAME, .ready = false}})
    {
        ParticleQueue queue;
        ParticleWork work;
        queue.submitParticles(numberedParticles(3), true);
        queue.submitFrame(frame);
        EXPECT_FALSE(queue.take(work, ready));
        EXPECT_TRUE(work.particles.empty());
        EXPECT_EQ(queue.pendingParticleCount(), 0U);
        queue.submitFrame(SHOWN_FRAME);
        ASSERT_TRUE(queue.take(work, true));
        EXPECT_TRUE(work.clear);
        EXPECT_TRUE(work.particles.empty());
    }
}

TEST(ParticleQueue, FrameSettingsAreBounded)
{
    ParticleQueue queue;
    ParticleWork work;
    auto frame = SHOWN_FRAME;
    frame.persistenceSeconds = 100.0;
    for (const float scale :
         {0.0F, -1.0F, std::numeric_limits<float>::infinity(), std::numeric_limits<float>::quiet_NaN()})
    {
        frame.sizeScale = scale;
        queue.submitFrame(frame);
        ASSERT_TRUE(queue.take(work, true));
        EXPECT_FLOAT_EQ(work.frame.sizeScale, 1.0F);
        EXPECT_DOUBLE_EQ(work.frame.persistenceSeconds, plugin_shared::MAX_PERSISTENCE_SECONDS);
    }
}
}  // namespace esgrove::image_control::test
