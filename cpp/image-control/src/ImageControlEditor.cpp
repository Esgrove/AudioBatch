/// Implements the ImageControl editor: the header with the settings button, the Pre and Post analyzer tap switch,
/// mono, delta, bypass, output gain, and the per-band correlation row,
/// the OpenGL context that draws the spectrogram, the analysis worker,
/// the display refresh that wakes the worker, advances the overlays, and sets the renderer's fade,
/// applying the display settings with bypassing the spectrogram, measuring the frame rate,
/// the header's history and disclosure actions, the A/B/preset toolbar, and the editing and monitoring shortcuts.
/// The context is attached to the whole editor, or on Windows to the spectrogram alone.
/// The layout, saved size, and row visibility are in ImageControlEditorLayout.cpp.

#include "ImageControlEditor.h"

#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/analysis/StereoPositionCurve.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/CorrelationMeter.h"
#include "plugin-shared/ui/DesktopOverlay.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/gl/ParticleRenderer.h"
#include "plugin-shared/ui/HistoryAttachments.h"
#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/ProcessingToolbar.h"
#include "plugin-shared/ui/Theme.h"
#include "ui/BandStrip.h"
#include "ui/FullBandPanel.h"
#include "ui/SpatialSpectrogramView.h"
#include "ui/SpectrogramParticles.h"
#include "ui/SpectrogramWorker.h"
#include "ui/StereoHistoryLane.h"

#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <cstddef>
#include <memory>
#include <optional>
#include <utility>

namespace esgrove::image_control
{
namespace
{
/// Longest time one display refresh advances the spectrogram, in seconds,
/// so a pause in refreshes, such as a hidden window, does not fade everything at once.
constexpr double MAX_REFRESH_STEP_SECONDS {0.1};
/// Time over which the refresh rate is averaged, in seconds.
constexpr double FRAME_RATE_WINDOW_SECONDS {0.5};
/// Font height of the title.
constexpr float TITLE_FONT_HEIGHT {18.0F};
/// Width of the output gain value box, in pixels.
constexpr int VALUE_BOX_WIDTH {70};
/// Height of the output gain value box, in pixels.
constexpr int VALUE_BOX_HEIGHT {20};
/// Opacity of the band strips while the plugin is bypassed.
constexpr float BYPASSED_STRIP_ALPHA {0.72F};
}  // namespace

/// Creates the editor, binds its controls to the processor's parameters,
/// and starts the analysis worker, which first discards audio that queued while no editor was open.
ImageControlEditor::ImageControlEditor(ImageControlProcessor& owner) :
    AudioProcessorEditor(owner),
    ComponentMovementWatcher(this),
    imageControlProcessor(owner),
    processingToolbar(owner),
    spectrogram(owner.getParameters(), owner.getEditorState(), owner.getHistory()),
    spectrogramWorker(owner.getAnalyzerFifo(), spectrogramRenderer),
    layoutGeneration(owner.getHistory().generation()),
    tooltips(content, plugin_shared::OVERLAY_PLACEMENT),
    contextMenus(
        *this,
        content,
        owner,
        [this] {
            // The command closes open Settings, while the menu item only ever opens them.
            if (settingsCallout == nullptr) {
                openSettings();
            }
        },
        [this](juce::PopupMenu menu, const juce::PopupMenu::Options& options) {
            menuPresenter(std::move(menu), options);
        },
        [this] { return menuKeyState(); }
    ),
    vblankAttachment(this, [this](const double timestamp) { refreshDisplay(timestamp); })
{
    setLookAndFeel(&lookAndFeel);
    // Clicks on controls that take no keyboard focus focus the editor, so its shortcuts work.
    setWantsKeyboardFocus(true);
    content.setComponentID("content");
    addAndMakeVisible(content);
    auto& editorState = owner.getEditorState();
    auto& parameters = owner.getParameters();
    titleLabel.setText("ImageControl", juce::dontSendNotification);
    titleLabel.setFont(plugin_shared::semiboldTextFont(TITLE_FONT_HEIGHT));
    plugin_shared::setThemedColour(titleLabel, juce::Label::textColourId, plugin_shared::ColourRole::textStrong);
    content.addAndMakeVisible(titleLabel);
    spectrogramDisclosure.setComponentID("spectrogram-disclosure");
    correlationDisclosure.setComponentID("correlation-disclosure");
    historyDisclosure.setComponentID("history-disclosure");
    bandControlsDisclosure.setComponentID("band-controls-disclosure");
    bandControlsDisclosure.onClick = [this] {
        auto& state = imageControlProcessor.getEditorState();
        state.setProperty(COMPACT_BAND_CONTROLS_PROPERTY, !compactBandControls, nullptr);
        applyViewSettings();
    };
    spectrogramDisclosure.onClick = [this] {
        auto& state = imageControlProcessor.getEditorState();
        state.setProperty(HIDE_SPECTROGRAM_PROPERTY, !spectrogramHidden, nullptr);
        applyViewSettings();
    };
    correlationDisclosure.onClick = [this] {
        auto& state = imageControlProcessor.getEditorState();
        state.setProperty(SHOW_BAND_CORRELATION_PROPERTY, !correlationShown, nullptr);
        applyViewSettings();
    };
    historyDisclosure.onClick = [this] {
        auto& state = imageControlProcessor.getEditorState();
        state.setProperty(SHOW_STEREO_HISTORY_PROPERTY, !historyShown, nullptr);
        applyViewSettings();
    };
    content.addAndMakeVisible(spectrogramDisclosure);
    content.addAndMakeVisible(correlationDisclosure);
    content.addAndMakeVisible(historyDisclosure);
    content.addAndMakeVisible(bandControlsDisclosure);
    configureHeaderIcons();
    undoButton.onClick = [this] {
        processingToolbar.undo();
        updateHistoryButtons();
    };
    redoButton.onClick = [this] {
        processingToolbar.redo();
        updateHistoryButtons();
    };
    processingToolbarButton.onClick = [this] {
        auto& state = imageControlProcessor.getEditorState();
        const bool shown = static_cast<bool>(state.getProperty(SHOW_PROCESSING_TOOLBAR_PROPERTY, true));
        state.setProperty(SHOW_PROCESSING_TOOLBAR_PROPERTY, !shown, nullptr);
        applyViewSettings();
    };
    content.addAndMakeVisible(undoButton);
    content.addAndMakeVisible(redoButton);
    content.addAndMakeVisible(processingToolbarButton);

    for (auto* button : {&monoButton, &deltaButton, &bypassButton}) {
        button->setWantsKeyboardFocus(true);
    }
    preButton.setWantsKeyboardFocus(true);
    postButton.setWantsKeyboardFocus(true);
    bypassButton.setClickingTogglesState(true);
    plugin_shared::setThemedColour(bypassButton, juce::TextButton::buttonOnColourId, plugin_shared::ColourRole::alert);
#if JUCE_MAC
    const juce::String shortcutModifier = "Cmd";
#else
    const juce::String shortcutModifier = "Ctrl";
#endif
    bypassButton.setTooltip(
        "Pass the input through unprocessed, keeping the same latency (" + shortcutModifier + "+B)"
    );
    bypassAttachment = std::make_unique<plugin_shared::HistoryButtonAttachment>(
        parameters, BYPASS_ID, bypassButton, owner.getHistory()
    );
    content.addAndMakeVisible(bypassButton);

    deltaButton.setClickingTogglesState(true);
    plugin_shared::setThemedColour(deltaButton, juce::TextButton::buttonOnColourId, plugin_shared::ColourRole::caution);
    plugin_shared::setThemedColour(deltaButton, juce::TextButton::textColourOnId, plugin_shared::ColourRole::window);
    deltaButton.setTooltip(
        "Output only what the processing changes: the output minus the input. Bypass turns it off (" + shortcutModifier
        + "+D)"
    );
    deltaAttachment = std::make_unique<plugin_shared::HistoryButtonAttachment>(
        parameters, DELTA_ID, deltaButton, owner.getHistory()
    );
    content.addAndMakeVisible(deltaButton);

    monoButton.setClickingTogglesState(true);
    plugin_shared::setThemedColour(monoButton, juce::TextButton::buttonOnColourId, plugin_shared::ColourRole::accent);
    monoButton.setTooltip(
        "Fold the final output to mono after Delta or bypass, including Post analysis and offline renders"
    );
    monoAttachment
        = std::make_unique<plugin_shared::HistoryButtonAttachment>(parameters, MONO_ID, monoButton, owner.getHistory());
    content.addAndMakeVisible(monoButton);

    settingsButton.setTooltip("Settings and controls help (" + shortcutModifier + "+comma, F1 for help)");
    settingsButton.onClick = [this] { openSettings(); };
    content.addAndMakeVisible(settingsButton);

    // The two halves of the analyzer tap switch follow the editor setting in applyViewSettings,
    // so a restored state shows the right half.
    preButton.setConnectedEdges(juce::Button::ConnectedOnRight);
    postButton.setConnectedEdges(juce::Button::ConnectedOnLeft);
    preButton.setTooltip("Show the input of the plugin in the spectrogram, before the bands are changed");
    postButton.setTooltip("Show the output of the plugin in the spectrogram, or the difference while Delta is on");
    preButton.onClick = [this] { setAnalyzeOutput(false); };
    postButton.onClick = [this] { setAnalyzeOutput(true); };
    content.addAndMakeVisible(preButton);
    content.addAndMakeVisible(postButton);

    outputLabel.setText("Output", juce::dontSendNotification);
    content.addAndMakeVisible(outputLabel);
    outputSlider.setTextBoxStyle(juce::Slider::TextBoxRight, false, VALUE_BOX_WIDTH, VALUE_BOX_HEIGHT);
    outputSlider.setDoubleClickReturnValue(true, 0.0);
    outputSlider.setTooltip("Level of the output after the bands are joined. Double-click to reset");
    outputSlider.setTitle("Output gain");
    outputAttachment = std::make_unique<plugin_shared::HistorySliderAttachment>(
        parameters, OUTPUT_GAIN_ID, outputSlider, owner.getHistory()
    );
    content.addAndMakeVisible(outputSlider);

    content.addAndMakeVisible(processingToolbar);
    content.addAndMakeVisible(spectrogram);
    divider.setDragCallback([this](const int delta) { setBandSectionHeight(bandSectionHeight - delta); });
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        bandStrips.at(band) = std::make_unique<BandStrip>(parameters, editorState, band, owner.getHistory());
        constexpr int firstBandFocusOrder {16};
        bandStrips.at(band)->setExplicitFocusOrder(firstBandFocusOrder + static_cast<int>(band));
        content.addAndMakeVisible(*bandStrips.at(band));
        correlationMeters.at(band) = std::make_unique<plugin_shared::CorrelationMeter>(bandName(band));
        content.addAndMakeVisible(*correlationMeters.at(band));
        historyLanes.at(band) = std::make_unique<StereoHistoryLane>(stereoHistory, band, bandName(band));
        content.addChildComponent(*historyLanes.at(band));
    }
    fullBandPanel = std::make_unique<FullBandPanel>(parameters, owner.getHistory(), stereoHistory);
    fullBandPanel->setComponentID("full-band-panel");
    fullBandPanel->setToggleCallback([this] {
        auto& state = imageControlProcessor.getEditorState();
        state.setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, !fullBandPanelShown, nullptr);
        applyViewSettings();
    });
    fullBandPanel->setHistoryToggleCallback([this] {
        auto& state = imageControlProcessor.getEditorState();
        const bool shown = static_cast<bool>(state.getProperty(SHOW_FULL_BAND_HISTORY_PROPERTY, true));
        state.setProperty(SHOW_FULL_BAND_HISTORY_PROPERTY, !shown, nullptr);
        applyViewSettings();
    });
    content.addAndMakeVisible(*fullBandPanel);
    content.addAndMakeVisible(divider);
    spectrogramDisclosure.toFront(false);
    correlationDisclosure.toFront(false);
    historyDisclosure.toFront(false);
    bandControlsDisclosure.toFront(false);
    if (tooltips.getPlacement() == plugin_shared::OverlayPlacement::child) {
        content.addChildComponent(tooltips);
    }
    updateBandRanges();
    configureContextMenus();

    processingToolbarShown = static_cast<bool>(editorState.getProperty(SHOW_PROCESSING_TOOLBAR_PROPERTY, true));
    processingToolbar.setVisible(processingToolbarShown);
    compactBandControls = booleanSetting(editorState, COMPACT_BAND_CONTROLS_PROPERTY);
    for (const auto& strip : bandStrips) {
        strip->setCompact(compactBandControls);
    }
    correlationShown = static_cast<bool>(editorState.getProperty(SHOW_BAND_CORRELATION_PROPERTY, true));
    for (const auto& meter : correlationMeters) {
        meter->setVisible(correlationShown);
    }
    historyShown = booleanSetting(editorState, SHOW_STEREO_HISTORY_PROPERTY);
    for (const auto& lane : historyLanes) {
        lane->setVisible(historyShown);
    }
    fullBandPanelShown = booleanSetting(editorState, SHOW_FULL_BAND_PANEL_PROPERTY);
    fullBandPanel->setExpanded(fullBandPanelShown);
    fullBandPanel->setHistoryEnabled(static_cast<bool>(editorState.getProperty(SHOW_FULL_BAND_HISTORY_PROPERTY, true)));

    restoreSavedLayout();
    // After the first size, so hiding the spectrogram can shrink the editor from it.
    // It also hands the worker its first settings before the worker starts.
    observedEditorState = owner.getEditorState();
    observedEditorState.addListener(this);
    applyViewSettings();
    spectrogramWorker.start();

    // OpenGL 4.1 core is the newest macOS offers, and the shaders need 3.3.
    // The frames follow the editor's VBlank callback instead of a free-running render loop.
    // The context paints the components it is attached to, and JUCE's native renderer paints the rest.
    openGLContext.setPreferredVersion({4, 1});
    openGLContext.setPreferredProfile(juce::OpenGLProfile::core);
    openGLContext.setRenderer(&spectrogramRenderer);
    openGLContext.setComponentPaintingEnabled(true);
    openGLContext.setContinuousRepainting(false);
    if constexpr (plugin_shared::OPENGL_SURFACE == plugin_shared::OpenGLSurface::spectrogram) {
        openGLContext.attachTo(spectrogram);
    } else {
        openGLContext.attachTo(*this);
    }
    setKeyboardRouting(true);
    themePreference->addListener(*this);
    themePreference->refresh();
}

/// Stops the analysis worker, detaches the OpenGL context,
/// which stops the render thread and releases the GL resources,
/// then detaches the controls and the look and feel before the components go away.
ImageControlEditor::~ImageControlEditor()
{
    themePreference->removeListener(*this);
    observedEditorState.removeListener(this);
    setKeyboardRouting(false);
    settingsCallout.reset();
    settingsPanel.reset();
    imageControlProcessor.setCorrelationEnabled(false);
    imageControlProcessor.setPeakMeteringEnabled(false);
    outputSlider.endDrag();
    spectrogramWorker.stop();
    openGLContext.detach();
    if (renderBenchmark != nullptr) {
        const bool reportWritten = renderBenchmark->flush();
        juce::ignoreUnused(reportWritten);
    }
    bypassAttachment.reset();
    deltaAttachment.reset();
    monoAttachment.reset();
    outputAttachment.reset();
    setLookAndFeel(nullptr);
}

/// Returns the content component that holds every control, in logical pixels.
const juce::Component& ImageControlEditor::getContent() const noexcept
{
    return content;
}

/// Returns the content component that holds every control, for changing it.
juce::Component& ImageControlEditor::getContent() noexcept
{
    return content;
}

/// Returns the applied editor scale in percent.
int ImageControlEditor::editorScale() const noexcept
{
    return scalePercent;
}

/// Draws the editor and its open Settings callout in the active theme.
/// A desktop callout is not a child of the editor, so it is refreshed on its own.
void ImageControlEditor::applyTheme()
{
    lookAndFeel.applyTheme();
    plugin_shared::refreshTheme(*this);
    if (settingsCallout != nullptr && !isParentOf(settingsCallout.get())) {
        plugin_shared::refreshTheme(*settingsCallout);
    }
}

/// Stores an editor scale in percent in the editor settings and applies it, keeping the content size.
/// Values other than the scale choices select the default scale.
void ImageControlEditor::setEditorScale(const int percent)
{
    imageControlProcessor.getEditorState().setProperty(
        EDITOR_SCALE_PROPERTY, plugin_shared::validEditorScale(percent), nullptr
    );
    applyViewSettings();
}

/// Draws the header icons again in the colours of the active theme.
void ImageControlEditor::lookAndFeelChanged()
{
    configureHeaderIcons();
}

/// Fills the background, leaving the plot of the spectrogram unpainted so an editor-wide OpenGL picture shows through.
void ImageControlEditor::paint(juce::Graphics& graphics)
{
    if (spectrogram.isVisible()) {
        const auto plot = getLocalArea(&spectrogram, spectrogram.getPlotBounds());
        graphics.excludeClipRegion(plot.getSmallestIntegerContainer());
    }
    graphics.fillAll(juce::Colour(plugin_shared::activePalette().window));
}

/// Returns the band under the mouse pointer, from the visible spectrogram first and then the band strips,
/// or nothing when the pointer is over neither.
std::optional<std::size_t> ImageControlEditor::bandUnderPointer() const
{
    if (spectrogram.isVisible()) {
        if (const auto band = spectrogram.getHoveredBand()) {
            return band;
        }
    }
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        if (bandStrips.at(band)->isMouseOver(true)) {
            return band;
        }
    }
    return std::nullopt;
}

/// Returns the shared persistence of the particle fade and correlation trend/range, in seconds.
/// A corrupt editor state can hold any value, so a non-finite one gives the default
/// and a finite one is clamped to the range the Settings slider offers.
double ImageControlEditor::persistenceSeconds() const
{
    const auto saved = static_cast<double>(
        imageControlProcessor.getEditorState().getProperty(PERSISTENCE_PROPERTY, DEFAULT_PERSISTENCE_SECONDS)
    );
    return std::isfinite(saved) ? std::clamp(saved, MIN_PERSISTENCE_SECONDS, MAX_PERSISTENCE_SECONDS)
                                : DEFAULT_PERSISTENCE_SECONDS;
}

/// Returns what the renderer draws: nothing while the spectrogram is hidden,
/// the background while rendering is bypassed, and otherwise the particles or their solid layers.
plugin_shared::ParticleRenderMode ImageControlEditor::renderMode() const
{
    if (spectrogramHidden) {
        return plugin_shared::ParticleRenderMode::hidden;
    }
    if (renderingBypassed) {
        return plugin_shared::ParticleRenderMode::background;
    }
    return booleanSetting(imageControlProcessor.getEditorState(), SOLID_RENDERING_PROPERTY)
        ? plugin_shared::ParticleRenderMode::solid
        : plugin_shared::ParticleRenderMode::particles;
}

/// Updates property-derived controls and analysis values only after a live settings edit or host layout restore.
/// Runs on the message thread, preserving immediate setting actions and the worker's source-clear boundaries.
void ImageControlEditor::applyChangedViewSettings(const juce::ValueTree& editorState)
{
    applyLayoutSettings();
    const bool smoothCorrelationReadout
        = static_cast<bool>(editorState.getProperty(SMOOTH_CORRELATION_READOUT_PROPERTY, true));
    for (const auto& meter : correlationMeters) {
        meter->setSmoothedReadout(smoothCorrelationReadout);
    }
    fullBandPanel->setSmoothedReadout(smoothCorrelationReadout);
    historySeconds = historySpanSetting(editorState);
    const auto historyTraces = historyTracesSetting(editorState);
    for (const auto& lane : historyLanes) {
        lane->setTraces(historyTraces);
    }
    fullBandPanel->setHistoryTraces(historyTraces);
    fullBandPanel->setMeterRange(plugin_shared::meterRangeSetting(editorState));
    const bool bypassRendering = booleanSetting(editorState, BYPASS_RENDERING_PROPERTY);
    if (shownRenderingBypassed != bypassRendering) {
        shownRenderingBypassed = bypassRendering;
        renderingBypassed = bypassRendering;
        spectrogram.setRenderingBypassed(bypassRendering);
        // Resuming starts from a clean picture and analysis instead of a frozen one.
        spectrogramWorker.requestClear();
    }
    preButton.setEnabled(!spectrogramHidden && !bypassRendering);
    postButton.setEnabled(!spectrogramHidden && !bypassRendering);
    const bool tapOutput = booleanSetting(editorState, ANALYZE_OUTPUT_PROPERTY);
    const bool phaseColours = booleanSetting(editorState, PHASE_COLOURS_PROPERTY);
    const auto scale
        = booleanSetting(editorState, MEL_SCALE_PROPERTY) ? FrequencyScale::mel : FrequencyScale::logarithmic;
    if (shownTapOutput != tapOutput || shownPhaseColours != phaseColours || shownScale != scale) {
        preButton.setToggleState(!tapOutput, juce::dontSendNotification);
        postButton.setToggleState(tapOutput, juce::dontSendNotification);
        spectrogram.setFrequencyScale(scale);
        spectrogramWorker.requestClear();
        shownTapOutput = tapOutput;
        shownPhaseColours = phaseColours;
        shownScale = scale;
    }

    const std::array positionSettings {
        static_cast<double>(editorState.getProperty(PAN_MIDPOINT_PROPERTY)),
        static_cast<double>(editorState.getProperty(PAN_EDGE_PROPERTY)),
    };
    if (!shownPositionSettings.has_value()
        || !std::ranges::equal(
            positionSettings,
            *shownPositionSettings,
            [](const double first, const double second) { return juce::approximatelyEqual(first, second); }
        ))
    {
        analysisSettings.positionCurve
            = plugin_shared::StereoPositionCurve(positionSettings.front(), positionSettings.back());
        shownPositionSettings = positionSettings;
        spectrogram.setPositionCurve(analysisSettings.positionCurve);
    }
    analysisSettings.persistenceSeconds = persistenceSeconds();
    analysisSettings.contrast
        = static_cast<double>(editorState.getProperty(CONTRAST_PROPERTY, DEFAULT_CONTRAST_PERCENT))
        / MAX_CONTRAST_PERCENT;
    analysisSettings.scale = scale;
    analysisSettings.colours = phaseColours ? SpectrogramColours::phase : SpectrogramColours::frequency;
    analysisSettings.positionProfile = booleanSetting(editorState, SHOW_POSITION_PROFILE_PROPERTY);
    spectrogram.setPositionProfileShown(analysisSettings.positionProfile);
    analysisSettingsDirty = true;
}

/// Applies changed property-derived settings while keeping live host state and presentation polling at VBlank cadence.
/// Changing the tap, colours, or scale clears particles.
/// Host restore generation is checked even for unchanged properties.
void ImageControlEditor::applyViewSettings()
{
    // Keep consuming preset completions and observing edits even while the second row is collapsed.
    processingToolbar.refresh();
    updateHistoryButtons();
    // Flush any queued host restore before observing the dirty flag its live-tree callbacks update.
    const auto& editorState = imageControlProcessor.getEditorState();
    if (viewSettingsDirty || layoutGeneration != imageControlProcessor.getHistory().generation()) {
        viewSettingsDirty = false;
        applyChangedViewSettings(editorState);
    }
    updateDisplayDisclosures();
    updateCorrelationMonitoring();
    const double sampleRate = imageControlProcessor.getSampleRate();
    const double effectiveSampleRate = sampleRate > 0.0 ? sampleRate : plugin_shared::ANALYZER_DEFAULT_SAMPLE_RATE;
    const auto& parameters = imageControlProcessor.getParameters();
    const auto phase = plugin_shared::phaseModeFromValue(parameters.getRawParameterValue(PHASE_ID)->load());
    spectrogram.setBandResponseSettings({
        .sampleRate = effectiveSampleRate,
        .phase = phase,
        .slope = plugin_shared::crossoverSlopeFromValue(parameters.getRawParameterValue(SLOPE_ID)->load()),
    });
    if (settingsPanel != nullptr) {
        settingsPanel->setSlopeActive(phase == plugin_shared::PhaseMode::minimum);
    }
    if (!juce::exactlyEqual(analysisSettings.sampleRate, effectiveSampleRate)) {
        analysisSettings.sampleRate = effectiveSampleRate;
        analysisSettingsDirty = true;
    }
    updateSpectrogramMonitoring();

    if (booleanSetting(editorState, SHOW_FPS_PROPERTY)) {
        spectrogram.setFrameStatistics(measuredFramesPerSecond, spectrogramRenderer.gpuFrameMilliseconds());
    } else {
        spectrogram.setFrameStatistics(std::nullopt, std::nullopt);
    }
    spectrogram.setRenderingUnavailable(spectrogramRenderer.isUnavailable());

    const bool bypassed = bypassButton.getToggleState();
    if (shownBypassed != bypassed) {
        for (const auto& strip : bandStrips) {
            strip->setAlpha(bypassed ? BYPASSED_STRIP_ALPHA : 1.0F);
        }
        shownBypassed = bypassed;
    }
}

/// Keeps actions keyboard-accessible while highlighting handles only within their small local proximity regions.
void ImageControlEditor::updateDisplayDisclosures()
{
    spectrogramDisclosure.setExpanded(!spectrogramHidden);
    correlationDisclosure.setExpanded(correlationShown);
    historyDisclosure.setExpanded(historyShown);
    const juce::String bandAction
        = compactBandControls ? "Expand band controls" : "Collapse band controls to Mid, Side, Width, and Pan";
    if (bandControlsDisclosure.getToggleState() == compactBandControls
        || bandControlsDisclosure.getTitle() != bandAction)
    {
        bandControlsDisclosure.setExpanded(!compactBandControls);
        bandControlsDisclosure.setTitle(bandAction);
        bandControlsDisclosure.setDescription(bandAction);
        bandControlsDisclosure.setTooltip(bandAction);
    }
    const auto pointer = getMouseXYRelative();
    const bool available
        = isShowing() && getLocalBounds().contains(pointer) && juce::Component::getNumCurrentlyModalComponents() == 0;
    // The collapsed history handle is a text label without a chevron to highlight.
    historyDisclosure.setHighlighted(
        available && historyShown
        && historyDisclosure.getActivationBounds().contains(historyDisclosure.getLocalPoint(this, pointer).toFloat())
    );
    for (auto* disclosure :
         {
             &spectrogramDisclosure,
             &correlationDisclosure,
             &bandControlsDisclosure,
             &fullBandPanel->getHistoryDisclosure(),
         })
    {
        if (available) {
            disclosure->setPointerPosition(disclosure->getLocalPoint(this, pointer).toFloat());
        } else {
            disclosure->setHighlighted(false);
        }
    }
}

/// Invalidates property-derived work on the message thread while the processor keeps the live tree identity stable.
/// The callback only marks pending work, so state restore never applies a partially replaced property set.
void ImageControlEditor::valueTreePropertyChanged(juce::ValueTree& tree, const juce::Identifier& /*property*/)
{
    if (tree == observedEditorState) {
        viewSettingsDirty = true;
    }
}

/// Applies the theme another editor of this plugin chose, or the one read from the shared preference file.
void ImageControlEditor::themeChanged()
{
    applyTheme();
}

/// Leaves geometry to resized. The watcher is needed only for peer and ancestor visibility changes.
void ImageControlEditor::componentMovedOrResized(bool /*wasMoved*/, bool /*wasResized*/) {}

/// Tracks host attachment and removal even when the editor's own visible flag does not change.
void ImageControlEditor::componentPeerChanged()
{
    updateCorrelationMonitoring();
    updateSpectrogramMonitoring();
}

/// Stops optional analysis when the host hides the editor or any ancestor, even without another VBlank callback.
/// Hiding also closes Settings, because on Windows its callout is a desktop window that would otherwise stay up.
void ImageControlEditor::componentVisibilityChanged()
{
    if (settingsCallout != nullptr && !isShowing()) {
        settingsCallout->dismiss();
    }
    updateCorrelationMonitoring();
    updateSpectrogramMonitoring();
}

/// Keeps the worker draining without FFT work unless a visible, usable spectrogram can display the result.
/// Sending visibility transitions synchronously also advances the worker's source epoch before audio can resume.
/// The view takes the worker's position profile only while the audio is analyzed, so stopping leaves none behind.
void ImageControlEditor::updateSpectrogramMonitoring()
{
    const auto& editorState = imageControlProcessor.getEditorState();
    const bool analyze = isShowing() && !booleanSetting(editorState, HIDE_SPECTROGRAM_PROPERTY)
        && !booleanSetting(editorState, BYPASS_RENDERING_PROPERTY) && !spectrogramRenderer.isUnavailable();
    const bool changed = analysisSettings.analyze != analyze;
    analysisSettings.analyze = analyze;
    if (analysisSettingsDirty || changed) {
        spectrogramWorker.setSettings(analysisSettings);
        analysisSettingsDirty = false;
    }
    if (changed) {
        spectrogramWorker.wake();
    }
    spectrogram.setPositionProfile(
        analyze && analysisSettings.positionProfile ? spectrogramWorker.positionProfile() : PositionProfile {}
    );
}

/// Disables optional metering and clears presentation history synchronously when every view of it is hidden.
void ImageControlEditor::updateCorrelationMonitoring()
{
    const bool peaks = isShowing();
    if (peakMonitoringEnabled != peaks) {
        peakMonitoringEnabled = peaks;
        imageControlProcessor.setPeakMeteringEnabled(peaks);
        if (!peaks && fullBandPanel != nullptr) {
            fullBandPanel->clearPeaks();
        }
    }
    const bool enabled = (correlationShown || historyShown || fullBandPanelShown) && isShowing();
    if (correlationMonitoringEnabled == enabled) {
        return;
    }
    correlationMonitoringEnabled = enabled;
    imageControlProcessor.setCorrelationEnabled(enabled);
    if (!enabled) {
        shownCorrelationGeneration.reset();
        for (const auto& meter : correlationMeters) {
            if (meter != nullptr) {
                meter->clearHistory();
            }
        }
        stereoHistory.clear();
        if (fullBandPanel != nullptr) {
            fullBandPanel->clearCorrelation();
            fullBandPanel->refreshHistory(historySeconds);
        }
        for (const auto& lane : historyLanes) {
            if (lane != nullptr) {
                lane->refresh(historySeconds);
            }
        }
    }
}

/// Feeds the final-output peaks to the full-band meters,
/// then the latest correlation and width readings to the shown meters and history lanes,
/// clearing their presentation history first when the processor's monitoring generation changed.
/// Runs on the message thread once per display refresh with the seconds since the previous refresh.
void ImageControlEditor::updateMeterDisplays(const double elapsed)
{
    if (!isShowing()) {
        return;
    }
    const auto peaks = imageControlProcessor.takeMidSidePeaks();
    fullBandPanel->pushPeaks(peaks.mid, peaks.side, elapsed);
    if (!correlationShown && !historyShown && !fullBandPanelShown) {
        return;
    }
    const auto snapshot = imageControlProcessor.getBandCorrelationSnapshot();
    if (shownCorrelationGeneration != snapshot.generation) {
        for (const auto& meter : correlationMeters) {
            meter->clearHistory();
        }
        fullBandPanel->clearCorrelation();
        stereoHistory.clear();
        shownCorrelationGeneration = snapshot.generation;
    }
    if (correlationShown) {
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            correlationMeters.at(band)->setCorrelation(
                snapshot.readings.at(band), elapsed, analysisSettings.persistenceSeconds
            );
        }
    }
    if (historyShown || fullBandPanelShown) {
        stereoHistory.push(snapshot.readings, snapshot.widths, snapshot.fullBand, elapsed);
    }
    if (historyShown) {
        for (const auto& lane : historyLanes) {
            lane->refresh(historySeconds);
        }
    }
    if (fullBandPanelShown) {
        fullBandPanel->setCorrelation(snapshot.fullBand.correlation, elapsed, analysisSettings.persistenceSeconds);
        fullBandPanel->refreshHistory(historySeconds);
    }
}

/// Updates the measured rate of frames the renderer drew twice a second.
void ImageControlEditor::measureFramesPerSecond(const double elapsed)
{
    frameRateClock += elapsed;
    if (frameRateClock >= FRAME_RATE_WINDOW_SECONDS) {
        const int frames = spectrogramRenderer.renderedFrameCount();
        measuredFramesPerSecond = static_cast<double>(frames - measuredFrameCount) / frameRateClock;
        measuredFrameCount = frames;
        frameRateClock = 0.0;
    }
}

/// Selects the analyzer tap from the Pre and Post switch: the output of the plugin, or its input.
/// The switch shows the setting on the next refresh.
void ImageControlEditor::setAnalyzeOutput(const bool output)
{
    imageControlProcessor.getEditorState().setProperty(ANALYZE_OUTPUT_PROPERTY, output, nullptr);
    applyViewSettings();
}

/// Runs on every display refresh:
/// applies the settings, wakes the analysis worker to turn the audio queued since the last refresh into particles,
/// advances the overlays by the time that passed, hands the fade and the plot to the renderer,
/// and asks the OpenGL context for a frame.
/// When the editor is not showing or the spectrogram is hidden, bypassed, or unavailable,
/// the worker keeps discarding queued audio without FFT work.
/// Also follows the crossovers.
void ImageControlEditor::refreshDisplay(const double timestamp)
{
    const auto benchmarkStarted
        = renderBenchmark != nullptr ? std::chrono::steady_clock::now() : std::chrono::steady_clock::time_point {};
    const double elapsed = lastRefreshTimestamp > 0.0 ? timestamp - lastRefreshTimestamp : 0.0;
    lastRefreshTimestamp = timestamp;
    measureFramesPerSecond(elapsed);
    if (renderBenchmark != nullptr) {
        renderBenchmark->applySweep(
            imageControlProcessor.getEditorState(), imageControlProcessor.getAnalyzerFifo().getEpoch()
        );
    }

    applyViewSettings();
    updateMeterDisplays(elapsed);
    spectrogramWorker.wake();
    const double step = std::clamp(elapsed, 0.0, MAX_REFRESH_STEP_SECONDS);
    spectrogram.advance(step);
    tooltips.advance(step);
    if (settingsCallout != nullptr && settingsCallout->isOnDesktop()) {
        updateSettingsBounds();
    }
    for (auto* disclosure :
         {
             &spectrogramDisclosure,
             &correlationDisclosure,
             &historyDisclosure,
             &bandControlsDisclosure,
             &fullBandPanel->getHistoryDisclosure(),
         })
    {
        disclosure->advance(step);
    }
    const auto mode = renderMode();
    const auto plotInSurface = plugin_shared::OPENGL_SURFACE == plugin_shared::OpenGLSurface::spectrogram
        ? spectrogram.getPlotBounds()
        : getLocalArea(&spectrogram, spectrogram.getPlotBounds());
    // The rendering scale of the whole editor leaves out the content's transform, which the spectrogram's includes.
    const float sizeScale = plugin_shared::OPENGL_SURFACE == plugin_shared::OpenGLSurface::spectrogram
        ? 1.0F
        : static_cast<float>(plugin_shared::editorScaleFactor(scalePercent));
    spectrogramRenderer.submitFrame(step, analysisSettings.persistenceSeconds, plotInSurface, mode, sizeScale);
    const bool modeChanged = lastSubmittedRenderMode != mode;
    lastSubmittedRenderMode = mode;
    // A renderer whose targets failed at one plot size retries at another, so a changed plot repaints once.
    const bool plotChanged = lastSubmittedPlot != plotInSurface;
    lastSubmittedPlot = plotInSurface;
    const bool animatingSpectrogram = isShowing() && !spectrogramRenderer.isUnavailable()
        && (mode == plugin_shared::ParticleRenderMode::particles || mode == plugin_shared::ParticleRenderMode::solid);
    if (animatingSpectrogram || modeChanged || plotChanged || renderBenchmark != nullptr) {
        openGLContext.triggerRepaint();
    }

    const Crossovers crossovers = imageControlProcessor.getCrossovers();
    if (!sameCrossovers(crossovers, displayedCrossovers)) {
        displayedCrossovers = crossovers;
        updateBandRanges();
    }
    if (renderBenchmark != nullptr) {
        renderBenchmark->observe(
            benchmarkStarted, spectrogramRenderer.renderedFrameCount(), getWidth(), getHeight(), isShowing()
        );
    }
}

/// Shows the frequency range of each band, which follows the crossovers, then synchronizes their heading rows.
void ImageControlEditor::updateBandRanges()
{
    const Crossovers crossovers = imageControlProcessor.getCrossovers();
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        juce::String text;
        if (band == 0) {
            text = "Below " + formatFrequency(crossovers.front());
        } else if (band == BAND_COUNT - 1) {
            text = "Above " + formatFrequency(crossovers.back());
        } else {
            text = formatFrequency(crossovers.at(band - 1)) + " to " + formatFrequency(crossovers.at(band));
        }
        bandStrips.at(band)->setRangeText(text);
    }
    updateBandHeadingLayout();
}
}  // namespace esgrove::image_control
