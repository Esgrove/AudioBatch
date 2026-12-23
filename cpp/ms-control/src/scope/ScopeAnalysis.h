/// Declares ScopeAnalysis, which turns the queued output of the processor into the particles,
/// the position histogram, and the Mid/Side history of the displays the stereo scope shows.

#pragma once

#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "scope/ScopeGain.h"
#include "scope/ScopeHistogram.h"
#include "scope/ScopeHistory.h"
#include "scope/ScopeParticles.h"
#include "scope/ScopeSettings.h"

#include <optional>
#include <span>
#include <vector>

namespace esgrove::ms_control
{
/// One display and the part of the plot it draws in.
struct ScopePane final {
    /// What the pane shows.
    ScopeDisplay display {ScopeDisplay::lissajous};
    /// The rectangle of the pane.
    ScopeViewport viewport {};
};

/// Everything that decides what ScopeAnalysis computes.
struct ScopeAnalysisSettings final {
    /// The shown panes.
    std::vector<ScopePane> panes;
    /// The property that colours the particles.
    ScopeColours colours {ScopeColours::level};
    /// Whether the sample displays connect their samples.
    ScopeTrace trace {ScopeTrace::connected};
    /// Gain of the sample displays.
    ScopeGainChoice gain {ScopeGainChoice::automatic};
    /// The levels at the ends of the level displays.
    plugin_shared::MeterRange meterRange {};
    /// Time constant of the fade of the picture, in seconds.
    double persistenceSeconds {plugin_shared::DEFAULT_PERSISTENCE_SECONDS};
};

/// Reads the scope queue and runs only the analysis that the shown panes need:
/// the gain and the particles of each sample display, one spectral analysis for all displays that use it,
/// one position histogram, and one Mid/Side history.
/// It is the only consumer of the queue and belongs to the message thread.
class ScopeAnalysis final
{
public:
    explicit ScopeAnalysis(plugin_shared::StereoSampleFifo& source);

    ~ScopeAnalysis() = default;

    ScopeAnalysis(const ScopeAnalysis&) = delete;
    ScopeAnalysis(ScopeAnalysis&&) = delete;
    ScopeAnalysis& operator=(const ScopeAnalysis&) = delete;
    ScopeAnalysis& operator=(ScopeAnalysis&&) = delete;

    [[nodiscard]] const ScopeHistogram& getHistogram() const noexcept;
    [[nodiscard]] plugin_shared::OptionalRef<const ScopeHistory> getHistory() const noexcept;
    [[nodiscard]] std::span<const plugin_shared::Particle> update(double elapsedSeconds);

    void setSettings(ScopeAnalysisSettings newSettings);

private:
    [[nodiscard]] bool readQueue();
    [[nodiscard]] bool shows(ScopeDisplay display) const noexcept;
    [[nodiscard]] bool needsSpectrum() const noexcept;
    void appendSampleParticles(std::span<const float> left, std::span<const float> right);
    void appendSpectrum(std::span<const plugin_shared::SpectralPoint> points, double frameSeconds);
    void createBuilders();
    void process(std::span<const float> left, std::span<const float> right);
    void restart(double newSampleRate);

    /// The queue of the processor, which outlives the editor and this object.
    plugin_shared::StereoSampleFifo& fifo;
    /// Spectral analysis with one window length, enough for displays without a frequency axis.
    plugin_shared::SpatialAnalyzer analyzer;
    /// Averaged level over the stereo position.
    ScopeHistogram histogram;
    /// What to compute.
    ScopeAnalysisSettings settings;

    /// Automatic gain of the sample displays, empty before the first stream.
    std::optional<ScopeGain> gain;
    /// Mid/Side history, empty before the first stream.
    std::optional<ScopeHistory> history;
    /// Source generation of the current stream, empty before the first one.
    std::optional<plugin_shared::AnalyzerEpoch> streamEpoch;
    /// One particle builder per pane, in the order of the panes. Only those of sample displays are used.
    std::vector<ScopeParticleBuilder> builders;
    /// Particles since the start of the current update.
    std::vector<plugin_shared::Particle> particles;
    /// Left channel of the block being read.
    std::vector<float> leftBlock;
    /// Right channel of the block being read.
    std::vector<float> rightBlock;
    /// Source generations of the block being read.
    std::vector<plugin_shared::AnalyzerEpoch> epochBlock;

    /// Sample rate of the current stream in Hz, zero before the first one.
    double sampleRate {0.0};
    /// Seconds of display time since the queue last held audio.
    double secondsWithoutAudio {0.0};
};

[[nodiscard]] bool isSampleDisplay(ScopeDisplay display) noexcept;
[[nodiscard]] bool sameScopeDisplays(std::span<const ScopePane> first, std::span<const ScopePane> second) noexcept;
}  // namespace esgrove::ms_control
