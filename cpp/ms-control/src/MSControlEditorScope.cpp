/// Implements the stereo scope of MSControlEditor: opening and closing its card and its engine,
/// the audio tap that runs only while the picture moves, and the work of one display refresh.

#include "dsp/StripControls.h"
#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/particles/ParticleLook.h"
#include "plugin-shared/ui/particles/ParticleRenderer.h"
#include "scope/ScopeEngine.h"
#include "scope/ScopePlot.h"
#include "scope/ScopeSettings.h"
#include "scope/ScopeView.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <functional>
#include <memory>
#include <optional>

namespace esgrove::ms_control
{
namespace
{
/// Returns whether the output is the Side alone, on both channels. Bypass plays the input instead.
bool playsSideAlone(const juce::AudioProcessorValueTreeState& parameters)
{
    const auto& listen = *parameters.getParameter(LISTEN_ID);
    return parameters.getRawParameterValue(BYPASS_ID)->load() < 0.5F
        && juce::approximatelyEqual(listen.convertFrom0to1(listen.getValue()), static_cast<float>(Listen::side));
}
}  // namespace

/// Returns the scope card, which is hidden while the scope is closed.
ScopeView& MSControlEditor::getScopeView() noexcept
{
    return scopeView;
}

/// Returns the analysis and drawing of the open scope, or nothing while it is closed.
/// The editor owns the engine, which stays valid until the scope closes.
plugin_shared::OptionalRef<ScopeEngine> MSControlEditor::getScopeEngine() const noexcept
{
    if (scopeEngine == nullptr) {
        return std::nullopt;
    }
    return std::ref(*scopeEngine);
}

/// Analyzes and draws the scope for one display refresh, and hands its readings and its state to the plot.
/// A mono output has no stereo image, so the plot shows only its background.
/// Runs on the message thread with the seconds since the previous refresh. A closed scope does nothing.
void MSControlEditor::updateScope(const double elapsedSeconds)
{
    updateScopeTap();
    if (scopeEngine == nullptr) {
        return;
    }
    auto& plot = scopeView.getPlot();
    scopeEngine->setSettings({
        .panes = plot.getPanes(),
        .colours = scopeSettings.colours,
        .trace = scopeSettings.trace,
        .gain = scopeSettings.gain,
        .meterRange = plugin_shared::meterRangeSetting(editorState),
        .persistenceSeconds = scopeSettings.persistenceSeconds,
    });
    auto mode = plugin_shared::ParticleRenderMode::hidden;
    if (plot.usesRenderer()) {
        if (msControlProcessor.getMainBusNumOutputChannels() == 1) {
            mode = plugin_shared::ParticleRenderMode::background;
        } else if (scopeSettings.rendering == ScopeRendering::solid) {
            mode = plugin_shared::ParticleRenderMode::solid;
        } else {
            mode = plugin_shared::ParticleRenderMode::particles;
        }
    }
    const bool running = isScopeRunning();
    scopeEngine->draw({
        .plotInSurface = getLocalArea(&plot, plot.getLocalBounds().toFloat()),
        .mode = mode,
        .elapsedSeconds = elapsedSeconds,
        .persistenceSeconds = scopeSettings.persistenceSeconds,
        // The renderer knows the scale of the editor, but not the transform of its content.
        .sizeScale = static_cast<float>(plugin_shared::editorScaleFactor(scalePercent)),
        .running = running,
    });
    plot.setFramesPerSecond(scopeSettings.framesPerSecondShown ? scopeEngine->getFramesPerSecond() : std::nullopt);
    plot.setPictureShown(scopeEngine->getRenderer().isPictureShown());
    plot.setRendererUnavailable(scopeEngine->getRenderer().isUnavailable());
    ScopeReadings readings;
    const bool stereo = msControlProcessor.getMainBusNumOutputChannels() != 1;
    plot.setSideSoloed(stereo && playsSideAlone(msControlProcessor.getParameters()));
    if (stereo) {
        const auto& analysis = scopeEngine->getAnalysis();
        readings = {.histogram = std::cref(analysis.getHistogram()), .history = analysis.getHistory()};
    }
    plot.setReadings(readings, running);
}

/// Adds the hidden card and the disclosure in the right margin that opens and closes it.
void MSControlEditor::configureScope()
{
    content.addChildComponent(scopeView);
    scopeDisclosure.setComponentID("scope-disclosure");
    scopeDisclosure.setExpanded(false);
    scopeDisclosure.onClick
        = [this] { editorState.setProperty(SHOW_STEREO_SCOPE_PROPERTY, !scopeSettings.shown, nullptr); };
    content.addAndMakeVisible(scopeDisclosure);
}

/// Returns whether the picture moves: the scope is open, not paused, on screen, and has a stereo output to show.
bool MSControlEditor::isScopeRunning() const
{
    return scopeEngine != nullptr && !scopeSettings.paused && isShowing()
        && msControlProcessor.getMainBusNumOutputChannels() != 1;
}

/// Applies the scope settings of the editor state.
/// Opening the scope makes room for its card inside the editor and attaches its particle renderer,
/// and closing it detaches the renderer before the card goes away.
void MSControlEditor::applyScopeSettings()
{
    const bool wasShown = scopeSettings.shown;
    const auto previousPlacement = scopeSettings.placement;
    scopeSettings = scopeViewSettings(editorState);
    scopeView.setSettings(scopeSettings);
    if (wasShown != scopeSettings.shown) {
        if (!scopeSettings.shown) {
            // The plot borrows the readings of the engine.
            scopeView.getPlot().setReadings({}, false);
            scopeView.getPlot().setPictureShown(false);
            scopeEngine.reset();
        }
        scopeView.setVisible(scopeSettings.shown);
        scopeDisclosure.setExpanded(scopeSettings.shown);
        layoutContent();
        if (scopeSettings.shown) {
            scopeEngine = std::make_unique<ScopeEngine>(msControlProcessor.getScopeFifo(), *this);
        }
        repaint();
    } else if (scopeSettings.shown && previousPlacement != scopeSettings.placement) {
        layoutContent();
        repaint();
    }
    updateScopeTap();
}

/// Fades the disclosure in while the pointer is near it.
void MSControlEditor::updateScopeDisclosure(const double elapsedSeconds)
{
    const auto pointer = getMouseXYRelative();
    if (isShowing() && getLocalBounds().contains(pointer) && juce::Component::getNumCurrentlyModalComponents() == 0) {
        scopeDisclosure.setPointerPosition(scopeDisclosure.getLocalPoint(this, pointer).toFloat());
    } else {
        scopeDisclosure.setHighlighted(false);
    }
    scopeDisclosure.advance(elapsedSeconds);
}

/// Turns the audio copy on only while the picture moves. Turning it on starts a new stream of the queue.
void MSControlEditor::updateScopeTap()
{
    const bool running = isScopeRunning();
    if (running != msControlProcessor.isScopeTapEnabled()) {
        msControlProcessor.setScopeTapEnabled(running);
    }
}

/// Leaves geometry to resized. The watcher is needed only for peer and ancestor visibility changes.
void MSControlEditor::componentMovedOrResized(bool /*wasMoved*/, bool /*wasResized*/) {}

/// Follows a host that attaches or removes the editor, which starts or stops the scope.
void MSControlEditor::componentPeerChanged()
{
    updateScopeTap();
}

/// Stops the scope when the host hides the editor or any ancestor, even without another display refresh.
void MSControlEditor::componentVisibilityChanged()
{
    updateScopeTap();
}
}  // namespace esgrove::ms_control
