/// ImageControlAUBridge defines the private property through
/// which the Cocoa view reaches the Rust editor of its component.

#pragma once

#include "ImageControlAUTable.h"
#include <AudioToolbox/AudioUnitProperties.h>

#include <cstdint>

namespace esgrove::image_control::au
{
/// Private global property, in the range that Apple reserves for component-specific properties.
constexpr AudioUnitPropertyID BRIDGE_PROPERTY {64'000};

/// Value of `BRIDGE_PROPERTY`. The table is static, and the token stays valid until the component is destroyed.
struct Bridge {
    /// Rust callback table of the loaded bundle.
    const Table* table {nullptr};
    /// Editor token of the component instance.
    std::uint64_t token {0};
};
}  // namespace esgrove::image_control::au
