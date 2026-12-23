/// Declares ScopeHistory, the recent Mid and Side peaks, correlation, and spectral centre frequency
/// that the stereo scope's Mid/Side history draws, and the centre frequency of an analyzed frame.

#pragma once

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/dsp/StereoMoments.h"
#include "plugin-shared/ui/HistorySeries.h"

#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>

namespace esgrove::ms_control
{
/// Index of the Mid peak, in dBFS, among the readings of the history.
constexpr std::size_t MID_PEAK_READING {0};
/// Index of the Side peak, in dBFS, among the readings of the history.
constexpr std::size_t SIDE_PEAK_READING {1};
/// Index of the correlation among the readings of the history.
constexpr std::size_t CORRELATION_READING {2};
/// Index of the spectral centre frequency, in Hz, among the readings of the history.
constexpr std::size_t CENTRE_FREQUENCY_READING {3};
/// Number of readings of the history.
constexpr std::size_t SCOPE_READING_COUNT {4};

/// The bucket ring of the Mid/Side history.
using ScopeHistorySeries = plugin_shared::HistorySeries<SCOPE_READING_COUNT>;

[[nodiscard]] std::optional<float> spectralCentreFrequency(
    std::span<const plugin_shared::SpectralPoint> points
) noexcept;

/// Measurements of the samples of one unfinished history bucket.
struct ScopeBucket final {
    /// Equally weighted moments of the finite samples.
    plugin_shared::CorrelationMoments moments;
    /// Largest absolute Mid sample.
    double midPeak {0.0};
    /// Largest absolute Side sample.
    double sidePeak {0.0};
    /// Number of finite samples.
    std::int64_t sampleCount {0};
};

/// Measures the samples in history buckets on a clock of its own, which counts audio time.
/// A bucket enters the series once, when its last sample arrives,
/// so the history does not depend on how the input is split into blocks.
/// It belongs to one thread.
class ScopeHistory final
{
public:
    explicit ScopeHistory(double sampleRate) noexcept;

    [[nodiscard]] const ScopeHistorySeries& getSeries() const noexcept;
    [[nodiscard]] double nowSeconds() const noexcept;

    void clear() noexcept;
    void follow(float left, float right) noexcept;
    void setCentreFrequency(std::optional<float> frequency) noexcept;

private:
    void finishBucket() noexcept;

    /// Measurements since the last finished bucket.
    ScopeBucket bucket;
    /// Finished buckets.
    ScopeHistorySeries series;
    /// Latest centre frequency, in Hz.
    std::optional<float> centreFrequency;
    /// Index of the unfinished bucket on the history clock.
    std::int64_t bucketIndex {0};
    /// Samples since the start of the history clock.
    std::int64_t elapsedSamples {0};
    /// Sample rate, in Hz.
    double rate;
    /// Length of one bucket, which is not a whole number of samples at every sample rate.
    double samplesPerBucket;
};
}  // namespace esgrove::ms_control
