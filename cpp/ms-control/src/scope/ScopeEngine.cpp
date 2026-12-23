/// Implements ScopeEngine: the setup and teardown of the scope's OpenGL context, and the work of one refresh.

#include "scope/ScopeEngine.h"

#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/ui/gl/ParticleRenderer.h"
#include "scope/ScopeAnalysis.h"

#include <optional>
#include <utility>

namespace esgrove::ms_control
{
namespace
{
/// Look of the scope, which draws far more particles into each place than the spectrogram that the defaults suit.
/// It has little glow and keeps the colours of its densest content.
constexpr plugin_shared::ParticleRendererStyle SCOPE_RENDERER_STYLE {
    .exposure = 5.0F,
    .glowStrength = 0.12F,
    .haloWeight = 0.0F,
    .highlightMix = 0.1F,
};
/// Time over which the frame rate is measured, in seconds.
constexpr double FRAME_RATE_WINDOW_SECONDS {0.5};
}  // namespace

/// Attaches the context to a component, which must outlive the engine.
/// OpenGL 4.1 core is the newest macOS offers, and the shaders need 3.3.
/// The frames follow the editor's display refresh instead of a free-running render loop.
ScopeEngine::ScopeEngine(plugin_shared::StereoSampleFifo& source, juce::Component& surface) :
    analysis(source),
    renderer(context, SCOPE_RENDERER_STYLE)
{
    context.setPreferredVersion({4, 1});
    context.setPreferredProfile(juce::OpenGLProfile::core);
    context.setRenderer(&renderer);
    context.setComponentPaintingEnabled(true);
    context.setContinuousRepainting(false);
    context.attachTo(surface);
}

/// Detaches the context first, which stops the render thread and releases the GL resources.
ScopeEngine::~ScopeEngine()
{
    context.detach();
}

/// Returns the analysis, whose Mid/Side history the plot paints.
const ScopeAnalysis& ScopeEngine::getAnalysis() const noexcept
{
    return analysis;
}

/// Returns the renderer, which reports its frame rate and whether OpenGL is usable.
plugin_shared::ParticleRenderer& ScopeEngine::getRenderer() noexcept
{
    return renderer;
}

/// Returns the measured frame rate, or nothing until the first measurement is complete.
std::optional<double> ScopeEngine::getFramesPerSecond() const noexcept
{
    return framesPerSecond;
}

/// Returns whether the context is attached to its component.
bool ScopeEngine::isAttached() const
{
    return context.isAttached();
}

/// Analyzes the queued audio, hands its particles and the fade to the renderer, and requests one OpenGL frame.
/// A scope that is not running keeps its picture without fading it,
/// and requests a frame only when the mode, the plot, or the panes changed.
void ScopeEngine::draw(const ScopeFrame& frame)
{
    const bool drawsParticles = frame.mode == plugin_shared::ParticleRenderMode::particles
        || frame.mode == plugin_shared::ParticleRenderMode::solid;
    if (frame.running) {
        const auto particles = analysis.update(frame.elapsedSeconds);
        if (drawsParticles && !renderer.isUnavailable()) {
            renderer.submitParticles(particles, clearPicture);
        } else if (clearPicture) {
            renderer.submitParticles({}, true);
        }
    } else if (clearPicture) {
        renderer.submitParticles({}, true);
    }
    renderer.submitFrame(
        frame.running ? frame.elapsedSeconds : 0.0,
        frame.persistenceSeconds,
        frame.plotInSurface,
        frame.mode,
        frame.sizeScale
    );
    const bool changed = clearPicture || drawnMode != frame.mode || drawnPlot != frame.plotInSurface;
    clearPicture = false;
    drawnMode = frame.mode;
    drawnPlot = frame.plotInSurface;
    const bool rendererMoves = drawsParticles && !renderer.isUnavailable();
    if (changed || (frame.running && rendererMoves)) {
        context.triggerRepaint();
    }
    measureFrameRate(frame.elapsedSeconds, frame.running && !rendererMoves);
}

/// Changes what to analyze. Other displays start from an empty picture.
void ScopeEngine::setSettings(ScopeAnalysisSettings settings)
{
    if (!sameScopeDisplays(drawnPanes, settings.panes)) {
        clearPicture = true;
    }
    drawnPanes = settings.panes;
    analysis.setSettings(std::move(settings));
}

/// Updates the frame rate twice a second from the frames the renderer drew.
/// Each refresh counts as one frame when only the CPU moved the picture, as it does for the Mid/Side history
/// and the position histogram.
void ScopeEngine::measureFrameRate(const double elapsedSeconds, const bool cpuMovedPicture)
{
    const int rendered = renderer.renderedFrameCount();
    measuredFrames += cpuMovedPicture ? 1 : rendered - renderedFrames;
    renderedFrames = rendered;
    measuredSeconds += elapsedSeconds;
    if (measuredSeconds >= FRAME_RATE_WINDOW_SECONDS) {
        framesPerSecond = measuredFrames / measuredSeconds;
        measuredSeconds = 0.0;
        measuredFrames = 0;
    }
}
}  // namespace esgrove::ms_control
