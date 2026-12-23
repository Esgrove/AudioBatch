/// Declares ImageControlEditor, the editor of the ImageControl plugin.
/// A header holds the settings button and the analyzer tap on the left,
/// local undo/redo in the middle, and mono, delta, bypass, output gain, and a disclosure chevron on the right.
/// The collapsible second row holds A/B comparisons and user presets.
/// The spatial spectrogram fills the middle, with the correlation row, the optional history lanes,
/// and four band strips below it,
/// and a divider between them resizes the two.
/// The full-band panel, or its collapsed rail, runs down the right side below the header and the toolbar.
/// Context menus offer each element's own settings.

#pragma once

#include "Parameters.h"
#include "plugin-shared/ui/ContextMenu.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/DesktopOverlay.h"
#include "plugin-shared/ui/DisplayDisclosure.h"
#include "plugin-shared/ui/gl/ParticleRenderer.h"
#include "plugin-shared/ui/HistoryAttachments.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/ProcessingToolbar.h"
#include "plugin-shared/ui/ThemePreference.h"
#include "plugin-shared/ui/TooltipOverlay.h"
#include "ui/BandStrip.h"
#include "ui/FullBandPanel.h"
#include "ui/RenderBenchmark.h"
#include "ui/SettingsPanel.h"
#include "ui/SpatialSpectrogramView.h"
#include "ui/SpectrogramWorker.h"
#include "ui/SplitDivider.h"
#include "ui/StereoHistory.h"
#include "ui/StereoHistoryLane.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>
#include <juce_opengl/juce_opengl.h>

#include <array>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <optional>

namespace esgrove::image_control
{
class ImageControlProcessor;
namespace benchmark
{
struct ImageControlEditorBenchmarkAccess;
}
namespace test
{
struct EditorContextMenuTestAccess;
struct ImageControlEditorTestAccess;
struct MeterDisplayTestAccess;
}  // namespace test

/// The ImageControl editor.
/// A VBlankAttachment wakes the analysis worker on every display refresh,
/// which drains the processor's analyzer ring and builds the particles on its own thread,
/// advances the spectrogram's overlays and the fade by the time that passed, and asks the OpenGL context for a frame,
/// so the particles fade smoothly at the native refresh rate of the display, such as 120 or 144 Hz.
/// The renderer draws the particles, and JUCE paints the components the context covers over them,
/// repainting only the regions that changed.
/// OPENGL_SURFACE attaches the context to the whole editor on macOS and to the spectrogram alone on Windows,
/// where the other components paint through JUCE's native renderer for grid-fitted text.
/// Overlays that can cover the spectrogram then open in their own windows, as OVERLAY_PLACEMENT says.
/// Every control lives in one content component that fills the editor at the editor scale,
/// and the editor settings hold the content size in logical pixels.
/// The display settings live in a panel that the Settings button opens,
/// and the editor applies them from the editor settings on every refresh.
class ImageControlEditor final :
    public juce::AudioProcessorEditor,
    private juce::ComponentMovementWatcher,
    private juce::KeyListener,
    private juce::ValueTree::Listener,
    private plugin_shared::ThemeListener
{
public:
    explicit ImageControlEditor(ImageControlProcessor& owner);

    ~ImageControlEditor() override;

    ImageControlEditor(const ImageControlEditor&) = delete;
    ImageControlEditor(ImageControlEditor&&) = delete;
    ImageControlEditor& operator=(const ImageControlEditor&) = delete;
    ImageControlEditor& operator=(ImageControlEditor&&) = delete;

    [[nodiscard]] const juce::Component& getContent() const noexcept;
    [[nodiscard]] juce::Component& getContent() noexcept;
    [[nodiscard]] int editorScale() const noexcept;

    void applyTheme();
    void setEditorScale(int percent);

    bool keyPressed(const juce::KeyPress& key) override;
    bool keyStateChanged(bool isKeyDown) override;
    void lookAndFeelChanged() override;
    void paint(juce::Graphics& graphics) override;
    void resized() override;

private:
    friend struct benchmark::ImageControlEditorBenchmarkAccess;
    friend struct test::EditorContextMenuTestAccess;
    friend struct test::ImageControlEditorTestAccess;
    friend struct test::MeterDisplayTestAccess;

    [[nodiscard]] plugin_shared::ParticleRenderMode renderMode() const;
    [[nodiscard]] std::optional<std::size_t> bandUnderPointer() const;
    [[nodiscard]] int compactHeight() const;
    [[nodiscard]] int contentHeight() const;
    [[nodiscard]] int contentWidth() const;
    [[nodiscard]] int meterRowsHeight() const;
    [[nodiscard]] int minimumEditorHeight() const;
    [[nodiscard]] int minimumEditorWidth() const;
    [[nodiscard]] int settingsPanelHeight() const;
    [[nodiscard]] bool applyEditorScale(const juce::ValueTree& editorState);
    [[nodiscard]] bool applyMeterRowSettings(const juce::ValueTree& editorState);
    [[nodiscard]] bool synchronizeRestoredLayout();
    [[nodiscard]] double persistenceSeconds() const;

    void applyChangedViewSettings(const juce::ValueTree& editorState);
    void applyLayoutSettings();
    void applySpectrogramHidden(bool hidden);
    void applyViewSettings();
    void configureContextMenus();
    void configureHeaderIcons();
    void layoutBandControlsDisclosure();
    void layoutContent();
    void layoutHeader(juce::Rectangle<int> header);
    void layoutMeterDisclosures(juce::Rectangle<int> correlationArea, juce::Rectangle<int> actionArea);
    void measureFramesPerSecond(double elapsed);
    void openKeyboardShortcuts();
    void openSettings();
    void placeSpectrogramDisclosure(juce::Rectangle<int> boundsInContent);
    void refreshDisplay(double timestamp);
    void resetBandSectionHeight();
    void restoreSavedLayout();
    void setAnalyzeOutput(bool output);
    void setBandSectionHeight(int height);
    void setContentLimits(int minimumWidth, int minimumHeight, int maximumWidth, int maximumHeight);
    void setContentSize(int width, int height);
    void setKeyboardRouting(bool enabled);
    void updateBandHeadingLayout();
    void updateBandRanges();
    void updateCorrelationMonitoring();
    void updateDisplayDisclosures();
    void updateHistoryButtons();
    void updateMeterDisplays(double elapsed);
    void updateSettingsBounds();
    void updateSpectrogramMonitoring();

    bool keyPressed(const juce::KeyPress& key, juce::Component* originatingComponent) override;
    /// The key listener's overload stays visible beside the editor's own key state handler.
    using juce::KeyListener::keyStateChanged;

    void componentMovedOrResized(bool wasMoved, bool wasResized) override;
    void componentPeerChanged() override;
    void componentVisibilityChanged() override;

    void valueTreePropertyChanged(juce::ValueTree& tree, const juce::Identifier& property) override;

    void themeChanged() override;

    /// The processor that owns this editor and outlives it.
    ImageControlProcessor& imageControlProcessor;

    /// The theme preference of this loaded plugin, which every editor of it shares.
    /// Declared before the look and feel, so the first editor creates its look and feel with the saved theme.
    juce::SharedResourcePointer<plugin_shared::ThemePreference> themePreference;
    /// The look and feel of every control, set on the editor and cleared before it is destroyed.
    plugin_shared::PluginLookAndFeel lookAndFeel;
    /// Holds every control in logical pixels. Declared before the controls, so it outlives them.
    juce::Component content;
    /// Local editing commands and the plugin-owned preset library.
    plugin_shared::ProcessingToolbar processingToolbar;
    /// The spatial spectrogram's box, axes, and overlays.
    SpatialSpectrogramView spectrogram;
    /// The OpenGL context attached to the editor or the spectrogram, detached when the editor goes away.
    juce::OpenGLContext openGLContext;
    /// Draws the spectrogram's particles in the OpenGL context.
    plugin_shared::ParticleRenderer spectrogramRenderer {openGLContext};
    /// Analyzes the audio the processor queues and builds the particles on its own thread.
    /// Stopped first when the editor goes away.
    SpectrogramWorker spectrogramWorker;
    /// The draggable divider between the spectrogram and the band strips.
    SplitDivider divider;
    /// Saved height of the full band strip section, unchanged while compact values are shown.
    int bandSectionHeight {0};
    /// Applied editor scale in percent, one of EDITOR_SCALES.
    /// The editor's size and resize limits are the content's times this scale.
    int scalePercent {DEFAULT_EDITOR_SCALE};

    /// The plugin name in the header.
    juce::Label titleLabel;
    /// Local spectrogram hide action, or its labelled restore handle.
    plugin_shared::DisplayDisclosure spectrogramDisclosure {"Spectrogram"};
    /// Local correlation hide action, or its labelled restore handle.
    plugin_shared::DisplayDisclosure correlationDisclosure {
        "Correlation",
        true,
        plugin_shared::DisclosureDirection::down
    };
    /// Local history hide action, or its small labelled restore handle beside the band controls action.
    plugin_shared::DisplayDisclosure historyDisclosure {"History"};
    /// Collapses full band strips to values without adding a toolbar row.
    plugin_shared::DisplayDisclosure bandControlsDisclosure {
        "Band controls",
        false,
        plugin_shared::DisclosureDirection::down
    };
    /// Toggles the bypass parameter.
    juce::TextButton bypassButton {"Bypass"};
    /// Toggles the delta parameter, which outputs only what the processing changes.
    juce::TextButton deltaButton {"Delta"};
    /// Toggles the mono parameter, which folds the final processed output equally into both channels.
    juce::TextButton monoButton {"Mono"};
    /// Opens the display settings.
    juce::DrawableButton settingsButton {"Settings", juce::DrawableButton::ImageFitted};
    /// Shows the input of the plugin in the spectrogram, the left half of the analyzer tap switch.
    juce::TextButton preButton {"Pre"};
    /// Shows the output of the plugin in the spectrogram, the right half of the analyzer tap switch.
    juce::TextButton postButton {"Post"};
    /// Immediately shows or hides the A/B and presets row without animation.
    juce::DrawableButton processingToolbarButton {"A/B and presets", juce::DrawableButton::ImageFitted};
    /// Always-visible compact redo action, routed through the toolbar's pending-preset-load guard.
    juce::DrawableButton redoButton {"Redo", juce::DrawableButton::ImageOnButtonBackgroundOriginalSize};
    /// Always-visible compact undo action, routed through the toolbar's pending-preset-load guard.
    juce::DrawableButton undoButton {"Undo", juce::DrawableButton::ImageOnButtonBackgroundOriginalSize};
    /// Label of the output gain.
    juce::Label outputLabel;
    /// The output gain.
    plugin_shared::ControlSlider outputSlider;

    /// Binds the bypass button to its parameter.
    std::unique_ptr<plugin_shared::HistoryButtonAttachment> bypassAttachment;
    /// Binds the delta button to its parameter.
    std::unique_ptr<plugin_shared::HistoryButtonAttachment> deltaAttachment;
    /// Binds the mono button to its parameter.
    std::unique_ptr<plugin_shared::HistoryButtonAttachment> monoAttachment;
    /// Binds the output gain slider to its parameter.
    std::unique_ptr<plugin_shared::HistorySliderAttachment> outputAttachment;
    /// The controls of each band.
    std::array<std::unique_ptr<BandStrip>, BAND_COUNT> bandStrips;
    /// Independent read-only meter row aligned with the four band strips.
    std::array<std::unique_ptr<plugin_shared::CorrelationMeter>, BAND_COUNT> correlationMeters;
    /// Recent per-band and full-band readings, declared before the lanes that reference it.
    StereoHistory stereoHistory;
    /// Read-only per-band history lanes aligned with the four band strips.
    std::array<std::unique_ptr<StereoHistoryLane>, BAND_COUNT> historyLanes;
    /// Full-band Mid, Side, and Width inspector, declared after the history its lane references.
    std::unique_ptr<FullBandPanel> fullBandPanel;

    /// Retains the processor-owned live settings identity and its message-thread invalidation listener.
    juce::ValueTree observedEditorState;
    /// Latest worker settings, reused when visibility changes without a display refresh.
    SpectrogramAnalysisSettings analysisSettings;
    /// Raw pan settings the cached worker position curve was derived from.
    std::optional<std::array<double, 2>> shownPositionSettings;
    /// Processor lifecycle last accepted by the correlation display history.
    std::optional<std::uint32_t> shownCorrelationGeneration;
    /// Effective metering request last synchronized, empty until the initial settings application.
    std::optional<bool> correlationMonitoringEnabled;
    /// Peak metering request last synchronized, empty until the initial settings application.
    std::optional<bool> peakMonitoringEnabled;
    /// Property-derived controls and worker settings need applying initially and after live-tree changes.
    bool viewSettingsDirty {true};
    /// Worker settings need publication initially and after property or sample-rate changes.
    bool analysisSettingsDirty {true};

    /// Crossovers the band ranges were last shown with.
    Crossovers displayedCrossovers {};

    /// Bypass state the band strips were last dimmed for, empty before the first update.
    std::optional<bool> shownBypassed;
    /// Colour mode the spectrogram was last set to, empty before the first update.
    std::optional<bool> shownPhaseColours;
    /// Analyzer tap the spectrogram last showed, empty before the first update.
    std::optional<bool> shownTapOutput;
    /// Frequency scale the spectrogram was last set to, empty before the first update.
    std::optional<FrequencyScale> shownScale;
    /// Rendering bypass the spectrogram was last set to, empty before the first update.
    std::optional<bool> shownRenderingBypassed;
    /// Whether the spectrogram was last hidden, empty before the first update.
    std::optional<bool> shownHidden;
    /// Whether the plot geometry was last maximized, empty until the initial layout settings are applied.
    std::optional<bool> shownMaximized;
    /// Render mode last submitted to the OpenGL thread, so transitions repaint once before idling.
    std::optional<plugin_shared::ParticleRenderMode> lastSubmittedRenderMode;
    /// Plot bounds last submitted to the OpenGL thread, so a resize repaints even while rendering is unavailable.
    std::optional<juce::Rectangle<float>> lastSubmittedPlot;
    /// Last Undo tooltip set on the header button, avoiding per-VBlank accessibility mutations.
    juce::String shownUndoTooltip;
    /// Last Redo tooltip set on the header button, avoiding per-VBlank accessibility mutations.
    juce::String shownRedoTooltip;

    /// Whether the saved layout has been restored, so layout changes are saved from now on.
    /// Until then, sizes JUCE applies while the editor is built, such as the minimum size, are not saved.
    bool layoutRestored {false};
    /// Host restore epoch last applied to layout and unfinished control editing.
    std::uint64_t layoutGeneration {0};
    /// Suppresses intermediate layout writes while changing resize limits between compact and expanded layouts.
    bool layoutTransition {false};
    /// Whether the correlation row is shown, independently of the spectrogram settings.
    bool correlationShown {true};
    /// Whether the per-band history lanes are shown, independently of the correlation row.
    bool historyShown {false};
    /// Whether the full-band panel is open rather than its collapsed rail.
    bool fullBandPanelShown {false};
    /// Whether the A/B and user-preset toolbar row is shown, independently of analysis visibility.
    bool processingToolbarShown {true};
    /// Automatic inline placement never overwrites the user's second-row visibility preference.
    bool processingToolbarInline {false};
    /// Compact values release the full strip area to the spectrogram without replacing the saved strip height.
    bool compactBandControls {false};
    /// Whether the spectrogram is hidden, which shrinks the editor to the header and the band strips.
    bool spectrogramHidden {false};
    /// Whether the particles are not analyzed or drawn, while the audio is still processed.
    bool renderingBypassed {false};

    /// Explicit benchmark-only GUI observations, absent in ordinary hosts.
    std::unique_ptr<RenderBenchmark> renderBenchmark {RenderBenchmark::fromEnvironment()};

    /// Time of the previous display refresh, in seconds, or 0 before the first.
    double lastRefreshTimestamp {0.0};
    /// Span the history lanes show, one of HISTORY_SPAN_CHOICES, in seconds.
    double historySeconds {DEFAULT_HISTORY_SECONDS};
    /// Time since the frame rate was last measured, in seconds.
    double frameRateClock {0.0};
    /// The most recently measured rate of drawn frames.
    double measuredFramesPerSecond {0.0};
    /// The renderer's frame count when the frame rate was last measured.
    int measuredFrameCount {0};

    /// Owned settings content is destroyed synchronously before its processor and bound state.
    std::unique_ptr<SettingsPanel> settingsPanel;
    /// Editor-owned callout is destroyed before its referenced content.
    std::unique_ptr<juce::CallOutBox> settingsCallout;

    /// The tooltip bubble, kept above the other components, or in its own window above them.
    plugin_shared::TooltipOverlay tooltips;

    /// Shows each context menu. Tests replace it to read the menu instead.
    plugin_shared::ContextMenuPresenter menuPresenter {plugin_shared::showContextMenu};
    /// Returns whether the Windows menu key is held. Tests replace it, since they have no keyboard.
    std::function<bool()> menuKeyState {plugin_shared::isMenuKeyDown};
    /// Opens the context menus. Declared after every element with a section, so it is destroyed before them.
    plugin_shared::ContextMenuRouter contextMenus;

    /// Calls refreshDisplay on every display refresh while the editor is on screen.
    /// Declared last, so it is created after and destroyed before everything its callback uses.
    juce::VBlankAttachment vblankAttachment;
};
}  // namespace esgrove::image_control
