/// Implements OffscreenParticles with the Direct3D passes on WARP, the software device of Windows,
/// so the pictures do not depend on a graphics card.

#include "plugin-shared/tests/ParticlePictureSupport.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DParticlePasses.h"
#include "plugin-shared/ui/particles/direct3d/Direct3DSupport.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleQueue.h"

#include <cstddef>
#include <cstdint>
#include <memory>
#include <optional>
#include <span>
#include <utility>

namespace esgrove::plugin_shared::test
{
namespace
{
/// Draws each frame into a texture of its own and reads that back.
class OffscreenDirect3DParticles final : public OffscreenParticles
{
public:
    OffscreenDirect3DParticles(ComPtr<ID3D11Device> softwareDevice, const ParticleRendererStyle& style) :
        device(std::move(softwareDevice)),
        passes(device, style)
    {}

    ~OffscreenDirect3DParticles() override = default;

    OffscreenDirect3DParticles(const OffscreenDirect3DParticles&) = delete;
    OffscreenDirect3DParticles(OffscreenDirect3DParticles&&) = delete;
    OffscreenDirect3DParticles& operator=(const OffscreenDirect3DParticles&) = delete;
    OffscreenDirect3DParticles& operator=(OffscreenDirect3DParticles&&) = delete;

    /// Returns whether the shaders and the fixed resources exist.
    [[nodiscard]] bool isReady() const
    {
        return passes.isReady();
    }

    /// Draws one frame and copies its pixels out of the device.
    [[nodiscard]] std::optional<ParticlePicture> draw(
        const ParticleWork& work,
        const int width,
        const int height,
        const float scale
    ) override
    {
        auto description = CD3D11_TEXTURE2D_DESC(
            DXGI_FORMAT_R8G8B8A8_UNORM,
            static_cast<UINT>(width),
            static_cast<UINT>(height),
            1,
            1,
            D3D11_BIND_RENDER_TARGET
        );
        ComPtr<ID3D11Texture2D> output;
        ComPtr<ID3D11RenderTargetView> target;
        if (FAILED(device->CreateTexture2D(&description, nullptr, output.GetAddressOf()))
            || FAILED(device->CreateRenderTargetView(output.Get(), nullptr, target.GetAddressOf()))
            || !passes.draw(work, *target.Get(), {width, height}, scale))
        {
            return std::nullopt;
        }

        description.BindFlags = 0;
        description.Usage = D3D11_USAGE_STAGING;
        description.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        ComPtr<ID3D11Texture2D> readable;
        auto& context = passes.getContext();
        if (FAILED(device->CreateTexture2D(&description, nullptr, readable.GetAddressOf()))) {
            return std::nullopt;
        }
        context.CopyResource(readable.Get(), output.Get());
        D3D11_MAPPED_SUBRESOURCE mapped {};
        if (FAILED(context.Map(readable.Get(), 0, D3D11_MAP_READ, 0, &mapped))) {
            return std::nullopt;
        }
        ParticlePicture picture {.pixels = {}, .width = width, .height = height};
        const auto rows = static_cast<std::size_t>(height);
        const std::span bytes(static_cast<const std::uint8_t*>(mapped.pData), mapped.RowPitch * rows);
        picture.pixels.reserve(rows * static_cast<std::size_t>(width));
        for (std::size_t row = 0; row < rows; ++row) {
            for (std::size_t column = 0; std::cmp_less(column, width); ++column) {
                const auto pixel = bytes.subspan(row * mapped.RowPitch + column * sizeof(ParticlePixel));
                picture.pixels.push_back({pixel[0], pixel[1], pixel[2], pixel[3]});
            }
        }
        context.Unmap(readable.Get(), 0);
        return picture;
    }

private:
    /// Software device of the pictures.
    ComPtr<ID3D11Device> device;
    /// Passes under test.
    Direct3DParticlePasses passes;
};
}  // namespace

/// Returns the pictures of the software device, or null when Windows has none.
std::unique_ptr<OffscreenParticles> createOffscreenParticles(const ParticleRendererStyle& style)
{
    auto device = createParticleDevice(D3D_DRIVER_TYPE_WARP);
    if (device == nullptr) {
        return nullptr;
    }
    auto particles = std::make_unique<OffscreenDirect3DParticles>(std::move(device), style);
    return particles->isReady() ? std::move(particles) : nullptr;
}
}  // namespace esgrove::plugin_shared::test
