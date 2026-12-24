/// Declares ScopeEngine, which exists while the stereo scope is open
/// and owns its analysis and its particle renderer.

#pragma once

#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleRenderer.h"
#include "scope/ScopeAnalysis.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <optional>
#include <vector>

namespace esgrove::ms_control
{
/// Look of the scope, which draws far more particles into each place than the spectrogram that the defaults suit.
/// The width of a trace shows how much Side a signal has, so nothing may spread it:
/// there is no glow or halo, and the solid layers end where the particles do.
/// It also keeps the colours of its densest content.
constexpr plugin_shared::ParticleRendererStyle SCOPE_RENDERER_STYLE {
    .solidReachGain = 4.0F,
    .exposure = 5.0F,
    .glowStrength = 0.0F,
    .haloWeight = 0.0F,
    .highlightMix = 0.1F,
};

/// What one display refresh asks the engine to draw.
struct ScopeFrame final {
    /// The plot in the coordinates of the component the renderer is attached to.
    juce::Rectangle<float> plotInSurface;
    /// What the renderer draws in the plot.
    plugin_shared::ParticleRenderMode mode {plugin_shared::ParticleRenderMode::hidden};
    /// Seconds since the previous refresh.
    double elapsedSeconds {0.0};
    /// Time constant of the fade, in seconds.
    double persistenceSeconds {0.0};
    /// Scale of the particle size that the renderer does not know of.
    float sizeScale {1.0F};
    /// Whether the audio is analyzed and the picture moves.
    bool running {false};
};

/// Analyzes and draws the scope once per display refresh.
/// The editor creates it when the scope opens and destroys it when the scope closes,
/// so a closed scope has no graphics resources and no render thread.
/// Runs on the message thread, while the renderer draws on its own thread.
class ScopeEngine final
{
public:
    ScopeEngine(plugin_shared::StereoSampleFifo& source, juce::Component& surface);

    ~ScopeEngine();

    ScopeEngine(const ScopeEngine&) = delete;
    ScopeEngine(ScopeEngine&&) = delete;
    ScopeEngine& operator=(const ScopeEngine&) = delete;
    ScopeEngine& operator=(ScopeEngine&&) = delete;

    [[nodiscard]] const ScopeAnalysis& getAnalysis() const noexcept;
    [[nodiscard]] plugin_shared::ParticleRenderer& getRenderer() noexcept;
    [[nodiscard]] std::optional<double> getFramesPerSecond() const noexcept;
    [[nodiscard]] bool isAttached() const;

    void draw(const ScopeFrame& frame);
    void setSettings(ScopeAnalysisSettings settings);

private:
    void measureFrameRate(double elapsedSeconds, bool cpuMovedPicture);

    /// Reads the scope queue.
    ScopeAnalysis analysis;
    /// Draws the particles on its own thread.
    plugin_shared::ParticleRenderer renderer;
    /// Panes of the picture, whose change clears it.
    std::vector<ScopePane> drawnPanes;
    /// Mode of the previous frame, empty before the first one.
    std::optional<plugin_shared::ParticleRenderMode> drawnMode;
    /// Plot of the previous frame.
    juce::Rectangle<float> drawnPlot;
    /// Frame rate of the last complete measurement, empty before the first one.
    std::optional<double> framesPerSecond;
    /// Seconds of the current measurement.
    double measuredSeconds {0.0};
    /// Frames of the current measurement.
    int measuredFrames {0};
    /// Frames the renderer had drawn at the previous refresh.
    int renderedFrames {0};
    /// Whether the next frame starts from an empty picture.
    bool clearPicture {true};
};
}  // namespace esgrove::ms_control
