/// Size limits of the analysis cache that both applications share.
/// Declares CacheLimits with its defaults, the choices that the settings offer, and their labels.

#pragma once

#include <JuceHeader.h>

#include <array>
#include <cstdint>

namespace audiobatch
{
/// Largest sizes of the cached spectrograms and of the whole cache database, in bytes.
struct CacheLimits {
    [[nodiscard]] static juce::String label(std::int64_t bytes);

    /// Bytes of one mebibyte.
    static constexpr std::int64_t MEBIBYTE {std::int64_t {1024} * 1024};
    /// Bytes of one gibibyte.
    static constexpr std::int64_t GIBIBYTE {1024 * MEBIBYTE};
    /// Spectrogram limits that both applications offer, in ascending order.
    static constexpr std::array<std::int64_t, 7> SPECTROGRAM_CHOICES {
        0,
        256 * MEBIBYTE,
        512 * MEBIBYTE,
        GIBIBYTE,
        2 * GIBIBYTE,
        5 * GIBIBYTE,
        10 * GIBIBYTE,
    };
    /// Limits of the whole database that both applications offer, in ascending order.
    static constexpr std::array<std::int64_t, 6> TOTAL_CHOICES {
        GIBIBYTE,
        2 * GIBIBYTE,
        5 * GIBIBYTE,
        10 * GIBIBYTE,
        20 * GIBIBYTE,
        50 * GIBIBYTE,
    };

    /// Limit of all stored spectrograms, where zero stores none.
    std::int64_t spectrogramBytes {GIBIBYTE};
    /// Limit of everything in the database, including the spectrograms.
    std::int64_t totalBytes {5 * GIBIBYTE};

    friend bool operator==(const CacheLimits&, const CacheLimits&) = default;
};
}  // namespace audiobatch
