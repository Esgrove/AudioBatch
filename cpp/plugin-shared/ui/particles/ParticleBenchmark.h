/// Declares what a graphics backend reports to ImageControlRenderBenchmark.

#pragma once

#ifdef IMAGE_CONTROL_RENDER_BENCHMARK
#include <juce_core/juce_core.h>

#include <cstddef>

namespace esgrove::plugin_shared
{
/// Native identity of the device that draws.
struct ParticleBenchmarkDevice {
    juce::String gpu;
    juce::String vendor;
    juce::String driver;
};

/// One asynchronously resolved elapsed-time query, indexed within the benchmark phase.
struct ParticleBenchmarkGpuSample {
    std::size_t frameIndex {0};
    double milliseconds {0.0};
};
}  // namespace esgrove::plugin_shared
#endif
