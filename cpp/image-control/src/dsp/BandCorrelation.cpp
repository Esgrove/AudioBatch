/// Implements time-weighted, centered stereo correlation and measured width
/// without allocating or locking during audio processing.
/// Readings are published once per convolution partition.
/// Correlation is invalid when either measured channel lacks power, and width when neither Mid nor Side has it.
/// The imager measures mono input in both channels, while one-sided stereo has width 1 and no correlation.

#include "dsp/BandCorrelation.h"

#include "Parameters.h"
#include "plugin-shared/dsp/StereoMoments.h"

#include <atomic>
#include <cstddef>
#include <limits>

namespace esgrove::image_control
{
/// Starts every meter as unavailable.
BandCorrelation::BandCorrelation()
{
    static_assert(std::atomic<float>::is_always_lock_free);
    reset();
}

/// Returns the latest independent meter readings without touching audio-thread-owned state.
BandCorrelations BandCorrelation::readings() const noexcept
{
    BandCorrelations result {};
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        result[band] = published[band].load(std::memory_order_relaxed);
    }
    return result;
}

/// Precomputes the sample weight so the integration time does not depend on sample rate or block size.
void BandCorrelation::prepare(const double sampleRate) noexcept
{
    sampleWeight = plugin_shared::correlationSampleWeight(sampleRate);
    reset();
}

/// Publishes normalized centered covariance, bounded to the mathematical correlation range,
/// and the Side to Mid RMS ratio derived from the same centered moments.
/// Correlation needs power in both channels, while width needs power in Mid or Side,
/// so a one-sided band has width 1 and no correlation.
void BandCorrelation::publish() noexcept
{
    for (std::size_t band = 0; band < METER_COUNT; ++band) {
        const auto reading = plugin_shared::readMoments(moments[band]);
        published[band].store(reading.correlation, std::memory_order_relaxed);
        publishedWidths[band].store(reading.width, std::memory_order_relaxed);
    }
}

/// Accumulates a processed band sample, or a full-band sample at FULL_BAND_METER,
/// before output gain, Delta, and Mono.
void BandCorrelation::push(const std::size_t meter, const float left, const float right) noexcept
{
    plugin_shared::accumulateMoments(moments[meter], sampleWeight, left, right);
}

/// Clears signal history while preserving the prepared integration rate.
void BandCorrelation::reset() noexcept
{
    moments = {};
    for (auto& reading : published) {
        reading.store(std::numeric_limits<float>::quiet_NaN(), std::memory_order_relaxed);
    }
    for (auto& reading : publishedWidths) {
        reading.store(std::numeric_limits<float>::quiet_NaN(), std::memory_order_relaxed);
    }
}

/// Returns the latest full-band correlation and width without touching audio-thread-owned state.
plugin_shared::StereoReading BandCorrelation::fullBandReading() const noexcept
{
    return {
        .correlation = published[FULL_BAND_METER].load(std::memory_order_relaxed),
        .width = publishedWidths[FULL_BAND_METER].load(std::memory_order_relaxed),
    };
}

/// Returns the latest independent width readings without touching audio-thread-owned state.
MeasuredWidths BandCorrelation::widthReadings() const noexcept
{
    MeasuredWidths result {};
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        result[band] = publishedWidths[band].load(std::memory_order_relaxed);
    }
    return result;
}
}  // namespace esgrove::image_control
