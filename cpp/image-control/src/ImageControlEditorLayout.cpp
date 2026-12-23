/// Implements the ImageControl editor layout: the saved size and its restoration,
/// the header's whole-pixel allocation, the vertical stack of the spectrogram, divider, correlation row,
/// and band strips, the section disclosures' placement, and the row visibility and compact sizing that resize it.
/// Composition, display refresh, and analysis remain in ImageControlEditor.cpp.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/ui/DesktopOverlay.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/ProcessingToolbar.h"
#include "ui/BandStrip.h"
#include "ui/FullBandPanel.h"
#include "ui/StereoHistoryLane.h"

#include <algorithm>
#include <array>
#include <cstddef>
#include <span>

namespace esgrove::image_control
{
namespace
{
/// Default content width, in logical pixels.
constexpr int DEFAULT_WIDTH {1000};
/// Default content height, in logical pixels.
constexpr int DEFAULT_HEIGHT {764};
/// Smallest content width, in logical pixels.
constexpr int MIN_EDITOR_WIDTH {760};
/// Smallest content height, in logical pixels.
constexpr int MIN_EDITOR_HEIGHT {600};
/// Largest content width, in logical pixels.
constexpr int MAX_EDITOR_WIDTH {4096};
/// Largest content height, in logical pixels.
constexpr int MAX_EDITOR_HEIGHT {4096};
/// Height of the header row, in pixels.
constexpr int HEADER_HEIGHT {36};
/// Gap between sections, in pixels.
constexpr int GAP {8};
/// Height of the band strip section until the divider is dragged, in pixels.
constexpr int DEFAULT_BAND_SECTION_HEIGHT {304};
/// Smallest height of the spectrogram, in pixels.
constexpr int MIN_SPECTROGRAM_HEIGHT {160};
/// How far the divider reaches beyond the gap on each side, so it is easy to hover and grab, in pixels.
constexpr int DIVIDER_GRAB_PADDING {4};
/// Width of the title, in pixels.
constexpr int TITLE_WIDTH {124};
/// Vertical inset of the buttons in the header, in pixels.
constexpr int BUTTON_INSET {2};
/// Width of the compact undo, redo, and disclosure buttons.
constexpr int ICON_BUTTON_WIDTH {24};
/// Gap between compact icon buttons.
constexpr int ICON_BUTTON_GAP {4};
/// Width of the output label, in pixels.
constexpr int OUTPUT_LABEL_WIDTH {52};
/// Width of the output gain slider, in pixels.
constexpr int OUTPUT_SLIDER_WIDTH {190};
/// Wide editors retain a usable track without stretching the output control across the window.
constexpr int MAX_OUTPUT_SLIDER_WIDTH {240};
/// Height retained by a hidden display's labelled restore handle.
constexpr int RESTORE_HANDLE_HEIGHT {18};
/// Height of the handle of a shown display, which reaches over the gap above its section, in pixels.
constexpr int SECTION_ACTION_HEIGHT {16};
/// Height of the row above the band strips that holds their handle, clear of the strips and the rows above.
constexpr int CONTROLS_ACTION_HEIGHT {12};
/// Width of a section handle's pointer target, in pixels.
constexpr int SECTION_ACTION_WIDTH {48};
/// The history handle fits its collapsed label at the right end of the band controls action row.
constexpr int HISTORY_HANDLE_WIDTH {56};

/// Distributes narrow-header pressure in whole pixels without rounding any slot backwards during resizing.
void compressHeaderWidths(const std::span<int> widths, const int minimum, int& pressure)
{
    while (pressure > 0) {
        bool changed = false;
        for (auto& width : widths) {
            if (width > minimum && pressure > 0) {
                --width;
                --pressure;
                changed = true;
            }
        }
        if (!changed) {
            break;
        }
    }
}
}  // namespace

/// Reads the saved scale, content size, and band section height, sets the resize limits,
/// and lays the editor out at that size.
/// The saved layout is read before the resize limits are set,
/// because setting them constrains the still empty editor to the minimum size and lays it out.
/// The layout is saved only once it is restored, so that minimum size never replaces the saved one.
/// The saved size is clamped to the content limits,
/// because setSize bypasses the constrainer and a corrupt or older state may hold any size.
void ImageControlEditor::restoreSavedLayout()
{
    const auto& editorState = imageControlProcessor.getEditorState();
    bandSectionHeight
        = static_cast<int>(editorState.getProperty(BAND_SECTION_HEIGHT_PROPERTY, DEFAULT_BAND_SECTION_HEIGHT));
    const auto savedWidth = static_cast<int>(editorState.getProperty(EDITOR_WIDTH_PROPERTY, DEFAULT_WIDTH));
    const auto savedHeight = static_cast<int>(editorState.getProperty(EDITOR_HEIGHT_PROPERTY, DEFAULT_HEIGHT));
    const int savedBandSectionHeight = bandSectionHeight;
    scalePercent = plugin_shared::validEditorScale(
        static_cast<int>(editorState.getProperty(EDITOR_SCALE_PROPERTY, DEFAULT_EDITOR_SCALE))
    );

    setResizable(true, true);
    setContentLimits(minimumEditorWidth(), minimumEditorHeight(), MAX_EDITOR_WIDTH, MAX_EDITOR_HEIGHT);
    bandSectionHeight = savedBandSectionHeight;
    setContentSize(
        std::clamp(savedWidth, minimumEditorWidth(), MAX_EDITOR_WIDTH),
        std::clamp(savedHeight, minimumEditorHeight(), MAX_EDITOR_HEIGHT)
    );
    layoutRestored = true;
    resized();
}

/// Resizes the band strip section, which the layout clamps to the window and stores in the editor settings.
/// A divider drag and Reset strip height both go through it.
/// Compact controls and a hidden spectrogram have no divider, so their section keeps its height,
/// and a pending host restore wins over the request.
void ImageControlEditor::setBandSectionHeight(const int height)
{
    if (layoutGeneration != imageControlProcessor.getHistory().generation()) {
        divider.cancelDrag();
        applyViewSettings();
        return;
    }
    const auto& state = imageControlProcessor.getEditorState();
    if (booleanSetting(state, COMPACT_BAND_CONTROLS_PROPERTY) || booleanSetting(state, HIDE_SPECTROGRAM_PROPERTY)) {
        divider.cancelDrag();
        return;
    }
    bandSectionHeight = height;
    resized();
}

/// Returns the band strip section to its default height, or the nearest one that fits the window.
/// Pending settings and a host restore are applied first, so they do not swallow the request.
void ImageControlEditor::resetBandSectionHeight()
{
    applyViewSettings();
    setBandSectionHeight(DEFAULT_BAND_SECTION_HEIGHT);
}

/// Allocates whole pixels monotonically, keeping the monitoring and output group anchored to the right.
void ImageControlEditor::layoutHeader(const juce::Rectangle<int> header)
{
    // Spend narrow-width pressure on spacing first, then flexible labels and buttons, and lastly the output track.
    constexpr int groupGapCount {6};
    constexpr int iconGapCount {2};
    constexpr int minimumGap {2};
    constexpr int presetGap {plugin_shared::PROCESSING_TOOLBAR_CONTROL_GAP};
    constexpr int preferredButtonWidth {60};
    constexpr int preferredTapWidth {42};
    constexpr int preferredIdentityWidth {TITLE_WIDTH + 8};
    constexpr int minimumIdentityWidth {112};
    constexpr int minimumButtonWidth {48};
    constexpr int minimumTapWidth {34};
    constexpr int minimumOutputLabelWidth {42};
    constexpr int fixedIconWidth {ICON_BUTTON_WIDTH * 4};
    constexpr int preferredWidth {
        preferredIdentityWidth + fixedIconWidth + preferredTapWidth * 2 + preferredButtonWidth * 3 + OUTPUT_LABEL_WIDTH
            + OUTPUT_SLIDER_WIDTH + groupGapCount * GAP + iconGapCount * ICON_BUTTON_GAP,
    };
    // Inline packing spends the disclosure's entire allocation on the preset group and keeps the output usable.
    constexpr int inlineMinimumWidth {
        preferredWidth - ICON_BUTTON_WIDTH - ICON_BUTTON_GAP - GAP + presetGap * 2
            + plugin_shared::PROCESSING_TOOLBAR_INLINE_MIN_WIDTH,
    };
    processingToolbarInline = header.getWidth() >= inlineMinimumWidth;
    // Revealing and resizing the toolbar can move focus before the disclosure's empty bounds are applied.
    const bool focusInlineToolbar
        = processingToolbarInline && processingToolbarButton.hasKeyboardFocus(false) && isShowing();
    int pressure = processingToolbarInline ? 0 : std::max(0, preferredWidth - header.getWidth());
    std::array<int, groupGapCount> groupGaps {};
    groupGaps.fill(GAP);
    std::array<int, iconGapCount> iconGaps {};
    iconGaps.fill(ICON_BUTTON_GAP);
    std::array identityWidths {preferredIdentityWidth};
    std::array buttonWidths {preferredButtonWidth, preferredButtonWidth, preferredButtonWidth};
    std::array tapWidths {preferredTapWidth, preferredTapWidth};
    std::array outputLabelWidths {OUTPUT_LABEL_WIDTH};
    compressHeaderWidths(groupGaps, minimumGap, pressure);
    compressHeaderWidths(iconGaps, minimumGap, pressure);
    compressHeaderWidths(identityWidths, minimumIdentityWidth, pressure);
    compressHeaderWidths(buttonWidths, minimumButtonWidth, pressure);
    compressHeaderWidths(tapWidths, minimumTapWidth, pressure);
    compressHeaderWidths(outputLabelWidths, minimumOutputLabelWidth, pressure);
    const auto sum = [](const auto& widths) {
        int total = 0;
        for (const int width : widths) {
            total += width;
        }
        return total;
    };
    const int inlineExtraWidth = std::max(0, header.getWidth() - inlineMinimumWidth);
    const int outputWidth = processingToolbarInline
        ? std::min(OUTPUT_SLIDER_WIDTH + inlineExtraWidth, MAX_OUTPUT_SLIDER_WIDTH)
        : header.getWidth() - sum(identityWidths) - fixedIconWidth - sum(tapWidths) - sum(buttonWidths)
            - sum(outputLabelWidths) - sum(groupGaps) - sum(iconGaps);
    const int inlinePresetSpace
        = plugin_shared::PROCESSING_TOOLBAR_INLINE_MIN_WIDTH + inlineExtraWidth - (outputWidth - OUTPUT_SLIDER_WIDTH);
    int headerX = header.getX();
    const auto takeHeader = [&headerX, &header](const int width) {
        const int left = headerX;
        headerX += width;
        return juce::Rectangle<int>(left, header.getY(), width, header.getHeight());
    };
    titleLabel.setBounds(takeHeader(identityWidths.front()));
    settingsButton.setBounds(takeHeader(ICON_BUTTON_WIDTH).reduced(0, BUTTON_INSET));
    headerX += groupGaps.at(0);
    preButton.setBounds(takeHeader(tapWidths.at(0)).reduced(0, BUTTON_INSET));
    postButton.setBounds(takeHeader(tapWidths.at(1)).reduced(0, BUTTON_INSET));
    // Split space beyond the preset selector's cap around the history/preset group.
    const int inlineSpareSpace
        = processingToolbarInline ? std::max(0, inlinePresetSpace - plugin_shared::PROCESSING_TOOLBAR_MAX_WIDTH) : 0;
    const int leadingSpareSpace = inlineSpareSpace / 2;
    headerX += groupGaps.at(1) + leadingSpareSpace;
    undoButton.setBounds(takeHeader(ICON_BUTTON_WIDTH).reduced(0, BUTTON_INSET));
    headerX += iconGaps.at(0);
    redoButton.setBounds(takeHeader(ICON_BUTTON_WIDTH).reduced(0, BUTTON_INSET));
    if (!processingToolbarInline && !processingToolbarShown && processingToolbar.hasKeyboardFocus(true) && isShowing())
    {
        processingToolbarButton.setVisible(true);
        processingToolbarButton.grabKeyboardFocus();
    }
    processingToolbar.setVisible(processingToolbarInline || processingToolbarShown);
    if (processingToolbarInline) {
        headerX += presetGap;
        processingToolbar.setBounds(
            headerX,
            header.getY(),
            std::min(inlinePresetSpace, plugin_shared::PROCESSING_TOOLBAR_MAX_WIDTH),
            header.getHeight()
        );
        headerX += processingToolbar.getWidth() + presetGap + inlineSpareSpace - leadingSpareSpace;
    } else {
        headerX += groupGaps.at(2) + std::max(0, outputWidth - MAX_OUTPUT_SLIDER_WIDTH);
    }
    monoButton.setBounds(takeHeader(buttonWidths.at(0)).reduced(0, BUTTON_INSET));
    headerX += groupGaps.at(3);
    deltaButton.setBounds(takeHeader(buttonWidths.at(1)).reduced(0, BUTTON_INSET));
    headerX += groupGaps.at(4);
    bypassButton.setBounds(takeHeader(buttonWidths.at(2)).reduced(0, BUTTON_INSET));
    headerX += groupGaps.back();
    outputLabel.setBounds(takeHeader(outputLabelWidths.front()));
    outputSlider.setBounds(takeHeader(std::min(outputWidth, MAX_OUTPUT_SLIDER_WIDTH)));
    if (processingToolbarInline) {
        processingToolbarButton.setBounds({});
    } else {
        headerX += iconGaps.at(1);
        processingToolbarButton.setBounds(takeHeader(ICON_BUTTON_WIDTH).reduced(0, BUTTON_INSET));
    }
    if (focusInlineToolbar) {
        processingToolbar.focusControls();
    }
    processingToolbarButton.setVisible(!processingToolbarInline);
}

/// Gives the content the whole editor at the editor scale and lays the controls out in it.
void ImageControlEditor::resized()
{
    content.setTransform(
        juce::AffineTransform::scale(static_cast<float>(plugin_shared::editorScaleFactor(scalePercent)))
    );
    content.setBounds(0, 0, contentWidth(), contentHeight());
    layoutContent();
}

/// Lays out the header, the spectrogram, the divider, and the band strips in the content,
/// and remembers the size and the band section height in the editor settings once the saved layout is restored.
/// While the spectrogram is hidden, the band strips fill the editor below the header,
/// and the saved height stays the one to restore when the spectrogram is shown again.
void ImageControlEditor::layoutContent()
{
    auto area = content.getLocalBounds().reduced(GAP);
    layoutHeader(area.removeFromTop(HEADER_HEIGHT - GAP));
    area.removeFromTop(GAP);
    if (!processingToolbarInline) {
        if (processingToolbarShown) {
            processingToolbar.setBounds(area.removeFromTop(plugin_shared::PROCESSING_TOOLBAR_HEIGHT));
            area.removeFromTop(GAP);
        } else {
            processingToolbar.setBounds({});
        }
    }
    // The panel or its rail takes the right side of everything below the header and the toolbar.
    fullBandPanel->setBounds(area.removeFromRight(fullBandPanelShown ? FULL_BAND_PANEL_WIDTH : FULL_BAND_RAIL_WIDTH));
    area.removeFromRight(GAP);
    if (spectrogramHidden && !layoutTransition) {
        const int height = compactHeight();
        if (contentHeight() != height) {
            const juce::ScopedValueSetter<bool> transition(layoutTransition, true);
            setContentLimits(minimumEditorWidth(), height, MAX_EDITOR_WIDTH, height);
            setContentSize(contentWidth(), height);
            if (layoutRestored) {
                imageControlProcessor.getEditorState().setProperty(EDITOR_WIDTH_PROPERTY, contentWidth(), nullptr);
            }
            return;
        }
    }

    if (spectrogramHidden) {
        placeSpectrogramDisclosure(area.removeFromTop(RESTORE_HANDLE_HEIGHT));
        area.removeFromTop(GAP);
    }
    const int correlationHeight = meterRowsHeight();
    int controlsHeight = compactBandControls ? BAND_STRIP_COMPACT_HEIGHT : bandSectionHeight;
    if (!spectrogramHidden) {
        const int maxBandSectionHeight
            = std::max(BAND_STRIP_MIN_HEIGHT, area.getHeight() - GAP - MIN_SPECTROGRAM_HEIGHT - correlationHeight);
        if (!compactBandControls) {
            bandSectionHeight = std::clamp(bandSectionHeight, BAND_STRIP_MIN_HEIGHT, maxBandSectionHeight);
            controlsHeight = bandSectionHeight;
        }
        const auto bandArea = area.removeFromBottom(controlsHeight + correlationHeight);
        const auto dividerArea = area.removeFromBottom(GAP);
        divider.setBounds(dividerArea.expanded(0, DIVIDER_GRAB_PADDING));
        spectrogram.setBounds(area);
        // The chevron sits in the padding above the plot, and just inside a maximized plot that leaves no padding.
        spectrogramDisclosure.setSize(SECTION_ACTION_WIDTH, SECTION_ACTION_HEIGHT);
        const auto chevron = spectrogramDisclosure.getIndicatorBounds();
        const float chevronCentre = static_cast<float>(spectrogram.getY())
            + std::max(spectrogram.getPlotBounds().getY() * 0.5F, chevron.getHeight() * 0.5F + 1.0F);
        placeSpectrogramDisclosure(area.withSizeKeepingCentre(SECTION_ACTION_WIDTH, SECTION_ACTION_HEIGHT)
                                       .withY(juce::roundToInt(chevronCentre - chevron.getCentreY())));
        area = bandArea;
    }

    auto correlationArea = area.removeFromTop(correlationShown ? BAND_CORRELATION_HEIGHT : RESTORE_HANDLE_HEIGHT);
    auto historyArea = historyShown ? area.removeFromTop(STEREO_HISTORY_HEIGHT) : juce::Rectangle<int> {};
    layoutMeterDisclosures(correlationArea, area.removeFromTop(CONTROLS_ACTION_HEIGHT));
    const int stripWidth = (area.getWidth() - GAP * static_cast<int>(BAND_COUNT - 1)) / static_cast<int>(BAND_COUNT);
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        bandStrips.at(band)->setBounds(area.removeFromLeft(stripWidth));
        correlationMeters.at(band)->setBounds(correlationArea.removeFromLeft(stripWidth));
        historyLanes.at(band)->setBounds(historyArea.removeFromLeft(stripWidth));
        area.removeFromLeft(GAP);
        correlationArea.removeFromLeft(GAP);
        historyArea.removeFromLeft(GAP);
    }
    updateBandHeadingLayout();
    layoutBandControlsDisclosure();
    updateSettingsBounds();

    if (!layoutRestored || layoutTransition) {
        return;
    }
    auto& editorState = imageControlProcessor.getEditorState();
    editorState.setProperty(EDITOR_WIDTH_PROPERTY, contentWidth(), nullptr);
    if (!spectrogramHidden) {
        editorState.setProperty(EDITOR_HEIGHT_PROPERTY, contentHeight(), nullptr);
    }
    editorState.setProperty(BAND_SECTION_HEIGHT_PROPERTY, bandSectionHeight, nullptr);
}

/// Centers the shown correlation handle in the gap above its row, where the divider's grip parts around it.
/// Fills a hidden correlation row with its restore handle,
/// and puts the history handle, a chevron while shown and a label while hidden,
/// at the right end of the band controls action row.
void ImageControlEditor::layoutMeterDisclosures(
    const juce::Rectangle<int> correlationArea,
    juce::Rectangle<int> actionArea
)
{
    if (correlationShown) {
        correlationDisclosure.setBounds(correlationArea
                                            .withSizeKeepingCentre(SECTION_ACTION_WIDTH, SECTION_ACTION_HEIGHT)
                                            .withY(correlationArea.getY() - (GAP + SECTION_ACTION_HEIGHT) / 2));
    } else {
        correlationDisclosure.setBounds(correlationArea);
    }
    divider.setGripGap(correlationShown ? correlationDisclosure.getTabBounds().getWidth() + GAP * 2.0F : 0.0F);
    // The history handle keeps one place whether the lanes are shown or hidden, in the row that is free of content.
    historyDisclosure.setBounds(actionArea.removeFromRight(HISTORY_HANDLE_WIDTH));
}

/// Centers the band controls handle in the action row above the strips, clear of the strips and the rows above.
void ImageControlEditor::layoutBandControlsDisclosure()
{
    bandControlsDisclosure.setBounds(
        (bandStrips.front()->getX() + bandStrips.back()->getRight() - SECTION_ACTION_WIDTH) / 2,
        bandStrips.front()->getY() - CONTROLS_ACTION_HEIGHT,
        SECTION_ACTION_WIDTH,
        CONTROLS_ACTION_HEIGHT
    );
}

/// Places the spectrogram's hide action on its top border, or its restore handle in the content.
/// While the spectrogram alone owns the OpenGL context, its native window covers sibling components,
/// so the shown action becomes a child of the spectrogram and is painted with it.
/// Moving between parents keeps keyboard focus on the action.
void ImageControlEditor::placeSpectrogramDisclosure(const juce::Rectangle<int> boundsInContent)
{
    juce::Component& parent
        = plugin_shared::OPENGL_SURFACE == plugin_shared::OpenGLSurface::spectrogram && !spectrogramHidden
        ? static_cast<juce::Component&>(spectrogram)
        : content;
    if (spectrogramDisclosure.getParentComponent() != &parent) {
        const bool focused = spectrogramDisclosure.hasKeyboardFocus(false);
        parent.addAndMakeVisible(spectrogramDisclosure);
        if (focused && spectrogramDisclosure.isShowing()) {
            spectrogramDisclosure.grabKeyboardFocus();
        }
    }
    spectrogramDisclosure.setBounds(parent.getLocalArea(&content, boundsInContent));
}

/// Returns the editor height that fits the header and the band strips without the spectrogram,
/// and at least the open full-band panel's sliders and peak meters.
int ImageControlEditor::compactHeight() const
{
    const int top = HEADER_HEIGHT + GAP * 2
        + (processingToolbarShown && !processingToolbarInline ? plugin_shared::PROCESSING_TOOLBAR_HEIGHT + GAP : 0);
    const int rows = RESTORE_HANDLE_HEIGHT + GAP
        + (compactBandControls ? BAND_STRIP_COMPACT_HEIGHT : std::max(bandSectionHeight, BAND_STRIP_MIN_HEIGHT))
        + meterRowsHeight();
    return top + std::max(rows, fullBandPanelShown ? FULL_BAND_PANEL_MIN_HEIGHT : 0);
}

/// Returns the height of the correlation row or its restore handle, the shown history lanes,
/// and the band controls action row, which together sit above the band strips.
int ImageControlEditor::meterRowsHeight() const
{
    return (correlationShown ? BAND_CORRELATION_HEIGHT : RESTORE_HANDLE_HEIGHT)
        + (historyShown ? STEREO_HISTORY_HEIGHT : 0) + CONTROLS_ACTION_HEIGHT;
}

/// Returns the smallest resizable editor height, which grows by the history lanes while they are shown,
/// so the spectrogram keeps its minimum height above the band strips.
int ImageControlEditor::minimumEditorHeight() const
{
    return MIN_EDITOR_HEIGHT + (historyShown ? STEREO_HISTORY_HEIGHT : 0);
}

/// Returns the smallest resizable editor width, which grows by the open full-band panel beyond its rail,
/// so the band strips keep the width they have beside the rail at the minimum size.
int ImageControlEditor::minimumEditorWidth() const
{
    return MIN_EDITOR_WIDTH + (fullBandPanelShown ? FULL_BAND_PANEL_WIDTH - FULL_BAND_RAIL_WIDTH : 0);
}

/// Returns the content height in logical pixels, the editor height before the editor scale.
int ImageControlEditor::contentHeight() const
{
    return plugin_shared::logicalEditorLength(getHeight(), scalePercent);
}

/// Returns the content width in logical pixels, the editor width before the editor scale.
int ImageControlEditor::contentWidth() const
{
    return plugin_shared::logicalEditorLength(getWidth(), scalePercent);
}

/// Sets the editor's resize limits to content limits in logical pixels times the editor scale.
void ImageControlEditor::setContentLimits(
    const int minimumWidth,
    const int minimumHeight,
    const int maximumWidth,
    const int maximumHeight
)
{
    setResizeLimits(
        plugin_shared::scaledEditorLength(minimumWidth, scalePercent),
        plugin_shared::scaledEditorLength(minimumHeight, scalePercent),
        plugin_shared::scaledEditorLength(maximumWidth, scalePercent),
        plugin_shared::scaledEditorLength(maximumHeight, scalePercent)
    );
}

/// Sizes the editor to a content size in logical pixels times the editor scale.
void ImageControlEditor::setContentSize(const int width, const int height)
{
    setSize(
        plugin_shared::scaledEditorLength(width, scalePercent), plugin_shared::scaledEditorLength(height, scalePercent)
    );
}

/// Applies the editor scale of the editor settings, keeping the content size, and returns whether it changed.
/// The resize limits and the size change while layout writes are suppressed,
/// because the old size at the new scale is not a content size to save.
bool ImageControlEditor::applyEditorScale(const juce::ValueTree& editorState)
{
    const int percent = plugin_shared::validEditorScale(
        static_cast<int>(editorState.getProperty(EDITOR_SCALE_PROPERTY, DEFAULT_EDITOR_SCALE))
    );
    if (percent == scalePercent) {
        return false;
    }
    const juce::ScopedValueSetter<bool> transition(layoutTransition, true);
    const int width = contentWidth();
    const int height = contentHeight();
    scalePercent = percent;
    if (spectrogramHidden) {
        setContentLimits(minimumEditorWidth(), height, MAX_EDITOR_WIDTH, height);
    } else {
        setContentLimits(minimumEditorWidth(), minimumEditorHeight(), MAX_EDITOR_WIDTH, MAX_EDITOR_HEIGHT);
    }
    setContentSize(width, height);
    return true;
}

/// Hides the spectrogram and shrinks the editor to the header and the band strips, with only the width resizable,
/// or shows it again at the saved height.
/// The hide action can live inside the spectrogram, which loses keyboard focus when it hides,
/// so focus returns to the action once it is the restore handle.
void ImageControlEditor::applySpectrogramHidden(const bool hidden)
{
    const auto& editorState = imageControlProcessor.getEditorState();
    const int expandedHeight = static_cast<int>(editorState.getProperty(EDITOR_HEIGHT_PROPERTY, DEFAULT_HEIGHT));
    const int savedBandHeight = bandSectionHeight;
    const bool disclosureFocused = spectrogramDisclosure.hasKeyboardFocus(false);
    const juce::ScopedValueSetter<bool> transition(layoutTransition, true);
    spectrogramHidden = hidden;
    if (hidden) {
        spectrogram.endDrag();
    }
    spectrogram.setVisible(!hidden);
    divider.setVisible(!hidden && !compactBandControls);
    spectrogramWorker.requestClear();
    if (hidden) {
        const int height = compactHeight();
        setContentLimits(minimumEditorWidth(), height, MAX_EDITOR_WIDTH, height);
        setContentSize(std::max(contentWidth(), minimumEditorWidth()), height);
    } else {
        setContentLimits(minimumEditorWidth(), minimumEditorHeight(), MAX_EDITOR_WIDTH, MAX_EDITOR_HEIGHT);
        bandSectionHeight = savedBandHeight;
        setContentSize(std::max(contentWidth(), minimumEditorWidth()), std::max(expandedHeight, minimumEditorHeight()));
    }
    // Same size or not, the layout and the background change.
    resized();
    repaint();
    if (disclosureFocused && spectrogramDisclosure.isShowing() && !spectrogramDisclosure.hasKeyboardFocus(false)) {
        spectrogramDisclosure.grabKeyboardFocus();
    }
}

/// Accepts restored strip geometry and cancels unfinished control edits before restored settings relayout controls.
bool ImageControlEditor::synchronizeRestoredLayout()
{
    const auto generation = imageControlProcessor.getHistory().generation();
    if (layoutGeneration == generation) {
        return false;
    }
    layoutGeneration = generation;
    divider.cancelDrag();
    outputSlider.hideTextBox(true);
    outputSlider.endDrag();
    for (const auto& strip : bandStrips) {
        strip->discardPendingEdits();
    }
    fullBandPanel->discardPendingEdits();
    const auto& state = imageControlProcessor.getEditorState();
    bandSectionHeight = std::max(
        BAND_STRIP_MIN_HEIGHT,
        static_cast<int>(state.getProperty(BAND_SECTION_HEIGHT_PROPERTY, DEFAULT_BAND_SECTION_HEIGHT))
    );
    return true;
}

/// Shows or hides the history lanes and opens or collapses the full-band panel from the editor settings,
/// returning whether either changed.
/// The shared history clears once nothing draws it, and every history graph redraws after a change.
bool ImageControlEditor::applyMeterRowSettings(const juce::ValueTree& editorState)
{
    const bool showHistory = booleanSetting(editorState, SHOW_STEREO_HISTORY_PROPERTY);
    const bool showPanel = booleanSetting(editorState, SHOW_FULL_BAND_PANEL_PROPERTY);
    // The panel divides its own height, so its history lane changes no editor row.
    fullBandPanel->setHistoryEnabled(static_cast<bool>(editorState.getProperty(SHOW_FULL_BAND_HISTORY_PROPERTY, true)));
    if (historyShown == showHistory && fullBandPanelShown == showPanel) {
        return false;
    }
    if (historyShown != showHistory) {
        historyShown = showHistory;
        for (const auto& lane : historyLanes) {
            lane->setVisible(showHistory);
        }
    }
    if (fullBandPanelShown != showPanel) {
        fullBandPanelShown = showPanel;
        fullBandPanel->setExpanded(showPanel);
        if (!showPanel) {
            fullBandPanel->clearCorrelation();
        }
    }
    if (!historyShown && !fullBandPanelShown) {
        stereoHistory.clear();
    }
    for (const auto& lane : historyLanes) {
        lane->refresh(historySeconds);
    }
    fullBandPanel->refreshHistory(historySeconds);
    return true;
}

/// Applies row visibility and compact sizing together so a restored layout cannot overwrite expanded dimensions.
void ImageControlEditor::applyLayoutSettings()
{
    const auto& editorState = imageControlProcessor.getEditorState();
    const bool restored = synchronizeRestoredLayout();
    const bool scaleChanged = applyEditorScale(editorState);
    const bool showToolbar = static_cast<bool>(editorState.getProperty(SHOW_PROCESSING_TOOLBAR_PROPERTY, true));
    const bool toolbarChanged = processingToolbarShown != showToolbar;
    processingToolbarShown = showToolbar;
    processingToolbar.setVisible(showToolbar || processingToolbarInline);
    processingToolbarButton.setToggleState(showToolbar, juce::dontSendNotification);
    processingToolbarButton.setTooltip(
        showToolbar ? "Hide A/B comparison and presets" : "Show A/B comparison and presets"
    );
    const bool showCorrelation = static_cast<bool>(editorState.getProperty(SHOW_BAND_CORRELATION_PROPERTY, true));
    const bool correlationChanged = correlationShown != showCorrelation;
    if (correlationChanged) {
        correlationShown = showCorrelation;
        for (const auto& meter : correlationMeters) {
            meter->setVisible(showCorrelation);
            if (!showCorrelation) {
                meter->clearHistory();
            }
        }
    }
    const bool meterRowsChanged = applyMeterRowSettings(editorState);
    const bool compact = booleanSetting(editorState, COMPACT_BAND_CONTROLS_PROPERTY);
    const bool controlsChanged = compactBandControls != compact;
    if (controlsChanged) {
        if (compact && divider.hasKeyboardFocus(true) && isShowing()) {
            bandControlsDisclosure.grabKeyboardFocus();
        }
        compactBandControls = compact;
        for (const auto& strip : bandStrips) {
            strip->setCompact(compact);
        }
    }
    divider.setVisible(!spectrogramHidden && !compactBandControls);
    const bool maximized = booleanSetting(editorState, MAXIMIZE_SPECTROGRAM_PROPERTY);
    const bool maximizedChanged = shownMaximized != maximized;
    if (maximizedChanged) {
        shownMaximized = maximized;
        spectrogram.setMaximized(maximized);
    }
    const bool hidden = booleanSetting(editorState, HIDE_SPECTROGRAM_PROPERTY);
    if (shownHidden != hidden) {
        shownHidden = hidden;
        applySpectrogramHidden(hidden);
    } else if (
        toolbarChanged || correlationChanged || meterRowsChanged || controlsChanged || maximizedChanged || restored
        || scaleChanged
    )
    {
        if (hidden) {
            // Compact mode's fixed height follows the visible rows without replacing the saved expanded height.
            const juce::ScopedValueSetter<bool> transition(layoutTransition, true);
            const int height = compactHeight();
            setContentLimits(minimumEditorWidth(), height, MAX_EDITOR_WIDTH, height);
            setContentSize(std::max(contentWidth(), minimumEditorWidth()), height);
        } else if (meterRowsChanged) {
            // Showing the lanes or the panel grows a window smaller than the raised minimum,
            // and that size is saved.
            setContentLimits(minimumEditorWidth(), minimumEditorHeight(), MAX_EDITOR_WIDTH, MAX_EDITOR_HEIGHT);
            setContentSize(
                std::max(contentWidth(), minimumEditorWidth()), std::max(contentHeight(), minimumEditorHeight())
            );
        }
        resized();
        repaint();
    }
}

/// Keeps every frequency range inline only when all expanded headings fit at their actual column widths.
/// Runs on the message thread after strip bounds or crossover labels change, without ending active control edits.
void ImageControlEditor::updateBandHeadingLayout()
{
    const bool inlineRanges
        = std::ranges::all_of(bandStrips, [](const auto& strip) { return strip->canFitInlineRange(); });
    for (const auto& strip : bandStrips) {
        strip->setRangeOnSecondRow(!inlineRanges);
    }
}
}  // namespace esgrove::image_control
