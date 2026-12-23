/// Declares OffscreenParticles, which draws the particle picture of a graphics backend without a window,
/// and ParticlePicture, the pixels it reads back.
/// Every backend with testable passes defines createOffscreenParticles, so one test file describes them all.

#pragma once

#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"

#include <array>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <optional>
#include <vector>

namespace esgrove::plugin_shared::test
{
/// Encoded sRGB values of one pixel, in the order red, green, blue, and alpha.
using ParticlePixel = std::array<std::uint8_t, 4>;

/// The pixels of one drawn frame, row by row from the top left.
struct ParticlePicture {
    /// Returns the pixel in a column and a row.
    [[nodiscard]] const ParticlePixel& at(const int x, const int y) const
    {
        return pixels.at((static_cast<std::size_t>(y) * static_cast<std::size_t>(width)) + static_cast<std::size_t>(x));
    }

    std::vector<ParticlePixel> pixels;
    int width {0};
    int height {0};
};

/// Draws frames one after another into a picture that continues from the previous frame.
class OffscreenParticles
{
public:
    OffscreenParticles() = default;

    virtual ~OffscreenParticles() = default;

    OffscreenParticles(const OffscreenParticles&) = delete;
    OffscreenParticles(OffscreenParticles&&) = delete;
    OffscreenParticles& operator=(const OffscreenParticles&) = delete;
    OffscreenParticles& operator=(OffscreenParticles&&) = delete;

    /// Draws one frame of a plot with a physical size and waits for it.
    /// Returns nothing when the backend cannot draw that size.
    [[nodiscard]] virtual std::optional<ParticlePicture> draw(
        const ParticleWork& work,
        int width,
        int height,
        float scale
    ) = 0;
};

/// Creates the passes on the default device, or returns null when the machine has no device that can draw them.
[[nodiscard]] std::unique_ptr<OffscreenParticles> createOffscreenParticles(const ParticleRendererStyle& style);
}  // namespace esgrove::plugin_shared::test
