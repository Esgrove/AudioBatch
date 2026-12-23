/// Tests the full-band inspector:
/// peak meter ballistics from injected time, the rail and panel bounds beside every other section,
/// minimum width handling, slider attachment with undo and redo, the history lane threshold,
/// persisted settings, accessibility names, and live metering.

#include "dsp/BandCorrelation.h"
#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/tests/ThemeTestSupport.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/CorrelationMeter.h"
#include "plugin-shared/ui/DisplayDisclosure.h"
#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/PeakMeter.h"
#include "plugin-shared/ui/Theme.h"
#include "tests/ControlLayoutTestSupport.h"
#include "tests/MeterDisplayTestSupport.h"
#include "tests/ViewInteractionTestSupport.h"
#include "ui/BandStrip.h"
#include "ui/FullBandPanel.h"
#include "ui/SettingsPanel.h"
#include "ui/SpatialSpectrogramView.h"
#include "ui/StereoHistoryLane.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <cmath>
#include <iterator>
#include <limits>
#include <utility>
#include <vector>

namespace esgrove::image_control::test
{
using plugin_shared::DisplayDisclosure;

namespace
{
/// One full-band slider edit and the value that undoing it restores.
struct FullBandSliderEdit final {
    /// Accessible title of the slider.
    const char* title;
    /// Parameter the slider edits.
    const char* parameter;
    /// Value the edit sets.
    double value;
    /// Default the undo restores.
    float neutral;
};

/// Level of a linear peak of one half, in dBFS.
const float HALF_DECIBELS {20.0F * std::log10(0.5F)};

/// Returns the open panel or rail of an editor.
FullBandPanel& panelOf(const ImageControlEditor& editor)
{
    auto* panel = settingsControl<FullBandPanel>(editor, "full-band-panel");
    EXPECT_NE(panel, nullptr);
    return *panel;
}

/// Opens or closes the panel through its chevron, as a click does.
void clickChevron(const ImageControlEditor& editor)
{
    auto* chevron = settingsControl<juce::Button>(editor, "full-band-chevron");
    ASSERT_NE(chevron, nullptr);
    chevron->onClick();
}

/// Returns the band strips of an editor, from left to right.
std::vector<const BandStrip*> stripsOf(const ImageControlEditor& editor)
{
    std::vector<const BandStrip*> strips;
    for (const auto* child : editor.getContent().getChildren()) {
        if (const auto* strip = dynamic_cast<const BandStrip*>(child)) {
            strips.push_back(strip);
        }
    }
    return strips;
}

/// Renders equal channels, so the final output has Mid peaks of 0.25 and no Side.
void renderMidOnly(ImageControlProcessor& processor)
{
    juce::AudioBuffer<float> block(2, 256);
    juce::MidiBuffer midi;
    for (int pass = 0; pass < 200; ++pass) {
        for (int sample = 0; sample < 256; ++sample) {
            const float value = sample % 2 == 0 ? 0.25F : -0.25F;
            block.setSample(0, sample, value);
            block.setSample(1, sample, value);
        }
        processor.processBlock(block, midi);
    }
}

/// Expects the ticks of the rail's scale to start at the two meter tracks,
/// the first and the last one to meet the straight part of the tracks inside their rounded ends,
/// every number to centre on the ticks of its level,
/// and the 0 dBFS ticks to be there for the meters' 0 dBFS lines while the range holds 0 dBFS.
void expectRailTicksJoinTheTracks(
    const plugin_shared::PeakMeterScale& scale,
    const plugin_shared::PeakMeter& mid,
    const plugin_shared::PeakMeter& side
)
{
    const auto ticks = scale.ticks();
    const auto scaleBounds = scale.getBoundsInParent();
    const auto midTrack = (mid.trackBounds() + mid.getPosition().toFloat()).toNearestInt();
    const auto sideTrack = (side.trackBounds() + side.getPosition().toFloat()).toNearestInt();
    EXPECT_EQ(scaleBounds.getX(), midTrack.getRight());
    EXPECT_EQ(scaleBounds.getRight(), sideTrack.getX());
    const auto straightTop = static_cast<float>(midTrack.getY()) + plugin_shared::PEAK_TRACK_RADIUS;
    const auto straightBottom = static_cast<float>(midTrack.getBottom()) - plugin_shared::PEAK_TRACK_RADIUS;
    for (const auto& tick : ticks) {
        EXPECT_TRUE(
            juce::approximatelyEqual(tick.bounds.getX(), 0.0F)
            || juce::approximatelyEqual(tick.bounds.getRight(), static_cast<float>(scale.getWidth()))
        );
        EXPECT_GE(static_cast<float>(scaleBounds.getY()) + tick.bounds.getY(), straightTop);
        EXPECT_LE(static_cast<float>(scaleBounds.getY()) + tick.bounds.getBottom(), straightBottom);
    }
    for (const auto& number : scale.numbers()) {
        const auto tick = std::ranges::find(ticks, number.decibels, &plugin_shared::ScaleTick::decibels);
        ASSERT_NE(tick, ticks.end());
        EXPECT_NEAR(number.bounds.getCentreY(), tick->bounds.getCentreY(), 0.01F)
            << plugin_shared::peakScaleText(number.decibels);
    }
    const auto zeroTicks = std::ranges::count(ticks, 0.0F, &plugin_shared::ScaleTick::decibels);
    EXPECT_EQ(zeroTicks, scale.meterRange().maxDb >= 0 ? 2 : 0);
}
}  // namespace

TEST(PeakMeter, BarFallsSmoothlyWhileTheMarkerHoldsThenReleases)
{
    plugin_shared::PeakMeter meter("Mid", plugin_shared::ColourRole::accent, true);
    EXPECT_EQ(meter.getTitle(), "Full band Mid peak");
    EXPECT_EQ(meter.caption(), "M");
    EXPECT_EQ(meter.valueText(), "No signal");
    EXPECT_EQ(meter.readoutText(), "-inf");
    meter.push(0.5F, 0.0);
    EXPECT_NEAR(meter.levelDecibels(), HALF_DECIBELS, 1.0e-4F);
    EXPECT_NEAR(meter.holdDecibels(), HALF_DECIBELS, 1.0e-4F);
    // The bar falls on every refresh without a hold, while the marker holds for a second.
    for (int frame = 0; frame < 72; ++frame) {
        const float before = meter.levelDecibels();
        meter.push(0.0F, 1.0 / 144.0);
        EXPECT_LT(meter.levelDecibels(), before);
    }
    EXPECT_NEAR(meter.levelDecibels(), HALF_DECIBELS - 12.0F, 1.0e-3F);
    EXPECT_NEAR(meter.holdDecibels(), HALF_DECIBELS, 1.0e-4F);
    // The rest of a step past the hold releases the marker at 12 dB per second.
    meter.push(0.0F, 1.0);
    EXPECT_NEAR(meter.holdDecibels(), HALF_DECIBELS - 6.0F, 1.0e-3F);
    EXPECT_GE(meter.holdDecibels(), meter.levelDecibels());
    // A lower peak never pulls the bar below its release, and a higher one replaces both instantly.
    meter.push(1.0F, 0.1);
    EXPECT_NEAR(meter.levelDecibels(), 0.0F, 1.0e-6F);
    EXPECT_NEAR(meter.holdDecibels(), 0.0F, 1.0e-6F);
    meter.push(0.25F, 0.25);
    EXPECT_NEAR(meter.levelDecibels(), -6.0F, 1.0e-4F);
    EXPECT_NEAR(meter.holdDecibels(), 0.0F, 1.0e-6F);
    EXPECT_EQ(meter.readoutText(), "0.0");
    meter.push(2.0F, std::numeric_limits<double>::quiet_NaN());
    EXPECT_EQ(meter.readoutText(), "+6.0");
    ASSERT_TRUE(meter.heldPeakDecibels().has_value());
    EXPECT_GT(meter.heldPeakDecibels().value_or(0.0F), 0.0F);
    // A long silence releases the bar and the marker below the scale to silent, while the held readout remains.
    meter.push(0.0F, 10.0);
    EXPECT_TRUE(std::isinf(meter.levelDecibels()));
    EXPECT_TRUE(std::isinf(meter.holdDecibels()));
    EXPECT_EQ(meter.valueText(), "Peak silent, held +6.0 dBFS");
    const auto handler = meter.createAccessibilityHandler();
    ASSERT_NE(handler->getValueInterface(), nullptr);
    EXPECT_TRUE(handler->getValueInterface()->isReadOnly());
    EXPECT_EQ(handler->getValueInterface()->getCurrentValueAsString(), meter.valueText());

    // A left click resets the held readout, and clearing forgets the level and the marker too.
    meter.setSize(200, 12);
    meter.mouseDown(mouseEvent(meter, {10.0F, 6.0F}, {10.0F, 6.0F}, juce::ModifierKeys::leftButtonModifier));
    EXPECT_FALSE(meter.heldPeakDecibels().has_value());
    EXPECT_EQ(meter.readoutText(), "-inf");
    meter.push(0.5F, 0.0);
    meter.clear();
    EXPECT_TRUE(std::isinf(meter.levelDecibels()));
    EXPECT_TRUE(std::isinf(meter.holdDecibels()));
    EXPECT_FALSE(meter.heldPeakDecibels().has_value());
}

/// Software painting of the horizontal readout meter and the vertical rail meter traverses silence,
/// a level below 0 dBFS, and a level above it, without pixel comparisons, and leaves the ballistics unchanged.
TEST(PeakMeter, SoftwarePaintPreservesLevelAndHeldPeak)
{
    plugin_shared::PeakMeter readoutMeter("Mid", plugin_shared::ColourRole::accent, true);
    readoutMeter.setSize(200, 12);
    plugin_shared::PeakMeter railMeter("Side", plugin_shared::ColourRole::side, false);
    railMeter.setSize(8, 120);
    const juce::Image image(juce::Image::ARGB, 200, 120, true);
    juce::Graphics graphics(image);
    for (const float peak : {0.0F, 0.5F, 2.0F}) {
        for (auto* meter : {&readoutMeter, &railMeter}) {
            meter->push(peak, 0.0);
            const float level = meter->levelDecibels();
            const auto readout = meter->readoutText();
            meter->paint(graphics);
            EXPECT_EQ(meter->levelDecibels(), level);
            EXPECT_EQ(meter->readoutText(), readout);
        }
    }
    EXPECT_EQ(readoutMeter.readoutText(), "+6.0");
    EXPECT_GT(railMeter.levelDecibels(), 0.0F);
}

TEST(PeakMeter, TrackLeavesRoomForTheCaptionAndTheReadout)
{
    plugin_shared::PeakMeter horizontal("Side", plugin_shared::ColourRole::side, true);
    horizontal.setSize(240, 14);
    EXPECT_EQ(horizontal.caption(), "S");
    const auto track = horizontal.trackBounds();
    EXPECT_GT(track.getX(), 0.0F);
    EXPECT_LT(track.getRight(), 240.0F - 40.0F);
    EXPECT_LE(track.getHeight(), 14.0F);

    plugin_shared::PeakMeter vertical("Side", plugin_shared::ColourRole::side, false);
    vertical.setSize(10, 160);
    const auto column = vertical.trackBounds();
    EXPECT_GT(column.getY(), 0.0F);
    EXPECT_FLOAT_EQ(column.getBottom(), 160.0F);
    EXPECT_LE(column.getWidth(), 10.0F);
}

TEST(PeakMeterScale, NumbersFitWithoutOverlapAndKeepTheEndsAndZero)
{
    EXPECT_EQ(plugin_shared::peakScaleText(6.0F), "+6");
    EXPECT_EQ(plugin_shared::peakScaleText(0.0F), "0");
    EXPECT_EQ(plugin_shared::peakScaleText(-24.0F), "-24");
    EXPECT_FLOAT_EQ(plugin_shared::peakMeterProportion(-48.0F, {}), 0.0F);
    EXPECT_FLOAT_EQ(plugin_shared::peakMeterProportion(6.0F, {}), 1.0F);
    EXPECT_FLOAT_EQ(plugin_shared::peakMeterProportion(-100.0F, {}), 0.0F);

    plugin_shared::PeakMeterScale scale;
    scale.setSize(160, 14);
    const auto wide = scale.labelledDecibels();
    for (const float decibels : {0.0F, -48.0F, 6.0F, -24.0F, -12.0F}) {
        EXPECT_TRUE(std::ranges::contains(wide, decibels)) << decibels;
    }
    scale.setSize(16, 150);
    const auto tall = scale.labelledDecibels();
    EXPECT_TRUE(std::ranges::contains(tall, 0.0F));
    EXPECT_TRUE(std::ranges::contains(tall, -48.0F));
    EXPECT_GE(tall.size(), 4U);
    // A tiny scale drops numbers rather than overlapping them.
    scale.setSize(30, 14);
    EXPECT_LT(scale.labelledDecibels().size(), wide.size());
}

TEST(FullBandPanel, RailAndPanelTakeTheRightSideBesideEverySection)
{
    for (const auto* property :
         {
             static_cast<const char*>(nullptr),
             HIDE_SPECTROGRAM_PROPERTY,
             COMPACT_BAND_CONTROLS_PROPERTY,
             SHOW_STEREO_HISTORY_PROPERTY,
             MAXIMIZE_SPECTROGRAM_PROPERTY,
         })
    {
        for (const bool open : {false, true}) {
            SCOPED_TRACE(juce::String(property != nullptr ? property : "defaults") + (open ? " open" : " rail"));
            ImageControlProcessor processor;
            auto& state = processor.getEditorState();
            state.setProperty(EDITOR_WIDTH_PROPERTY, 1200, nullptr);
            state.setProperty(EDITOR_HEIGHT_PROPERTY, 900, nullptr);
            state.setProperty(SHOW_PROCESSING_TOOLBAR_PROPERTY, false, nullptr);
            if (property != nullptr) {
                state.setProperty(property, true, nullptr);
            }
            state.setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, open, nullptr);
            ImageControlEditor editor(processor);
            MeterDisplayTestAccess access(editor);
            access.disableDisplayCallbacks();
            const auto& panel = panelOf(editor);
            EXPECT_EQ(panel.isExpanded(), open);
            EXPECT_EQ(panel.getWidth(), open ? FULL_BAND_PANEL_WIDTH : FULL_BAND_RAIL_WIDTH);
            EXPECT_EQ(panel.getRight(), editor.getWidth() - 8);
            EXPECT_EQ(panel.getBottom(), editor.getHeight() - 8);
            // The panel starts below the header row and its gap, level with the spectrogram or the first row.
            EXPECT_EQ(panel.getY(), 44);
            const auto strips = stripsOf(editor);
            ASSERT_EQ(strips.size(), BAND_COUNT);
            EXPECT_EQ(strips.front()->getX(), 8);
            EXPECT_LE(std::abs(strips.back()->getRight() - (panel.getX() - 8)), static_cast<int>(BAND_COUNT));
            if (const auto* view = childOfType<SpatialSpectrogramView>(editor); view != nullptr && view->isVisible()) {
                EXPECT_EQ(view->getRight(), panel.getX() - 8);
            }
            EXPECT_GE(panel.getHeight(), open ? FULL_BAND_PANEL_MIN_HEIGHT : 0);
        }
    }
}

TEST(FullBandPanel, OpeningRaisesTheMinimumWidthAndWidensOnlyNarrowWindows)
{
    for (const bool hidden : {false, true}) {
        SCOPED_TRACE(hidden);
        ImageControlProcessor processor;
        auto& state = processor.getEditorState();
        state.setProperty(EDITOR_WIDTH_PROPERTY, 760, nullptr);
        state.setProperty(HIDE_SPECTROGRAM_PROPERTY, hidden, nullptr);
        state.setProperty(COMPACT_BAND_CONTROLS_PROPERTY, hidden, nullptr);
        ImageControlEditor editor(processor);
        MeterDisplayTestAccess access(editor);
        access.disableDisplayCallbacks();
        ASSERT_EQ(editor.getWidth(), 760);
        const int openMinimum = 760 + FULL_BAND_PANEL_WIDTH - FULL_BAND_RAIL_WIDTH;
        clickChevron(editor);
        EXPECT_TRUE(booleanSetting(state, SHOW_FULL_BAND_PANEL_PROPERTY));
        EXPECT_EQ(editor.getWidth(), openMinimum);
        ASSERT_NE(editor.getConstrainer(), nullptr);
        EXPECT_EQ(editor.getConstrainer()->getMinimumWidth(), openMinimum);
        EXPECT_EQ(static_cast<int>(state.getProperty(EDITOR_WIDTH_PROPERTY)), openMinimum);
        // The strips keep the width they have beside the rail at the minimum size.
        const auto strips = stripsOf(editor);
        ASSERT_EQ(strips.size(), BAND_COUNT);
        EXPECT_EQ(strips.back()->getRight() - strips.front()->getX(), 760 - 8 * 3 - FULL_BAND_RAIL_WIDTH);
        const auto& panel = panelOf(editor);
        EXPECT_GE(panel.getHeight(), FULL_BAND_PANEL_MIN_HEIGHT);
        auto* width = childWithTitle(editor, "Full band Width");
        ASSERT_NE(width, nullptr);
        EXPECT_TRUE(width->isVisible());
        EXPECT_LE(width->getBottom(), panel.getHeight());

        editor.setSize(1400, editor.getHeight());
        clickChevron(editor);
        clickChevron(editor);
        EXPECT_EQ(editor.getWidth(), 1400);
        clickChevron(editor);
        EXPECT_FALSE(booleanSetting(state, SHOW_FULL_BAND_PANEL_PROPERTY));
        EXPECT_EQ(editor.getConstrainer()->getMinimumWidth(), 760);
        EXPECT_EQ(editor.getWidth(), 1400);
    }
}

TEST(FullBandPanel, SlidersEditTheFullBandParametersWithUndoAndRedo)
{
    ImageControlProcessor processor;
    processor.getEditorState().setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, true, nullptr);
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    auto& history = processor.getHistory();
    for (const auto& [title, parameter, value, neutral] :
         {
             FullBandSliderEdit {.title = "Full band Mid", .parameter = FULL_MID_ID, .value = -3.0, .neutral = 0.0F},
             FullBandSliderEdit {.title = "Full band Side", .parameter = FULL_SIDE_ID, .value = 4.5, .neutral = 0.0F},
             FullBandSliderEdit {.title = "Full band Width", .parameter = FULL_WIDTH_ID, .value = 0.6, .neutral = 1.0F},
         })
    {
        SCOPED_TRACE(title);
        auto* slider = dynamic_cast<plugin_shared::ControlSlider*>(childWithTitle(editor, title));
        ASSERT_NE(slider, nullptr);
        slider->setValue(value, juce::sendNotificationSync);
        EXPECT_NEAR(parameterValue(processor, parameter), value, 1.0e-4);
        ASSERT_TRUE(history.canUndo());
        EXPECT_TRUE(history.undo());
        EXPECT_NEAR(parameterValue(processor, parameter), neutral, 1.0e-4F);
        EXPECT_NEAR(slider->getValue(), neutral, 1.0e-4);
        EXPECT_TRUE(history.redo());
        EXPECT_NEAR(parameterValue(processor, parameter), value, 1.0e-4);
        EXPECT_TRUE(history.undo());
    }
    // Host automation moves the slider without entering local history.
    setParameterInGesture(*processor.getParameters().getParameter(FULL_SIDE_ID), -6.0F);
    EXPECT_NEAR(
        dynamic_cast<plugin_shared::ControlSlider*>(childWithTitle(editor, "Full band Side"))->getValue(), -6.0, 1.0e-4
    );
    EXPECT_FALSE(history.canUndo());
}

TEST(FullBandPanel, HistoryLaneAndCorrelationAppearOnlyWhenTheyFit)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    state.setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, true, nullptr);
    state.setProperty(EDITOR_HEIGHT_PROPERTY, 900, nullptr);
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    auto* lane = childWithTitle(editor, "Full band stereo history");
    auto* correlation = childWithTitle(editor, "Full band correlation");
    ASSERT_NE(lane, nullptr);
    ASSERT_NE(correlation, nullptr);
    const auto& panel = panelOf(editor);
    EXPECT_TRUE(panel.isHistoryShown());
    EXPECT_TRUE(lane->isVisible());
    EXPECT_TRUE(correlation->isVisible());
    EXPECT_GE(lane->getHeight(), STEREO_HISTORY_HEIGHT);
    EXPECT_LE(correlation->getBottom(), lane->getY());
    EXPECT_LE(lane->getBottom(), panel.getHeight());
    // The correlation meter and the history lane span the same width as the sliders above them.
    auto* width = childWithTitle(editor, "Full band Width");
    ASSERT_NE(width, nullptr);
    EXPECT_EQ(correlation->getX(), width->getX());
    EXPECT_EQ(correlation->getRight(), width->getRight());
    EXPECT_EQ(lane->getX(), width->getX());
    EXPECT_EQ(lane->getRight(), width->getRight());

    // The shortest fixed-height layout keeps the sliders and drops what no longer fits.
    state.setProperty(HIDE_SPECTROGRAM_PROPERTY, true, nullptr);
    state.setProperty(COMPACT_BAND_CONTROLS_PROPERTY, true, nullptr);
    state.setProperty(SHOW_BAND_CORRELATION_PROPERTY, false, nullptr);
    access.refresh(0.0);
    EXPECT_FALSE(panel.isHistoryShown());
    EXPECT_FALSE(lane->isVisible());
    EXPECT_GE(panel.getHeight(), FULL_BAND_PANEL_MIN_HEIGHT);
    EXPECT_TRUE(childWithTitle(editor, "Full band Width")->isVisible());
    EXPECT_EQ(static_cast<int>(state.getProperty(EDITOR_HEIGHT_PROPERTY)), 900);
}

/// The history lane of the open panel is shown by default and never takes more than its cap from vertical meters.
/// Its handle and its setting hide it, which gives its height to the vertical meters,
/// and a labelled row at the bottom of the panel restores it.
TEST(FullBandPanel, HistoryHandleAndSettingHideTheLaneAndGrowTheMeters)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    EXPECT_TRUE(static_cast<bool>(state.getProperty(SHOW_FULL_BAND_HISTORY_PROPERTY)));
    state.setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, true, nullptr);
    state.setProperty(EDITOR_HEIGHT_PROPERTY, 900, nullptr);
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    const auto& panel = panelOf(editor);
    auto* lane = childWithTitle(editor, "Full band stereo history");
    auto* correlation = childWithTitle(editor, "Full band correlation");
    auto* mid = dynamic_cast<plugin_shared::PeakMeter*>(childWithTitle(editor, "Full band Mid peak"));
    auto* handle = settingsControl<DisplayDisclosure>(editor, "full-band-history-disclosure");
    ASSERT_NE(lane, nullptr);
    ASSERT_NE(correlation, nullptr);
    ASSERT_NE(mid, nullptr);
    ASSERT_NE(handle, nullptr);
    const int editorHeight = editor.getHeight();

    EXPECT_TRUE(panel.isHistoryShown());
    EXPECT_TRUE(panel.areMetersVertical());
    EXPECT_GE(lane->getHeight(), STEREO_HISTORY_HEIGHT);
    EXPECT_LE(lane->getHeight(), FULL_BAND_HISTORY_MAX_HEIGHT);
    EXPECT_TRUE(handle->isVisible());
    EXPECT_EQ(handle->getTitle(), "Hide Full band history");
    EXPECT_TRUE(handle->isIndicatorShown());
    EXPECT_GE(handle->getY(), correlation->getBottom());
    EXPECT_LE(handle->getBottom(), lane->getY());
    const int metersWithHistory = mid->getHeight();
    EXPECT_GE(metersWithHistory, FULL_BAND_VERTICAL_METERS_MIN_HEIGHT);

    handle->onClick();
    EXPECT_FALSE(static_cast<bool>(state.getProperty(SHOW_FULL_BAND_HISTORY_PROPERTY)));
    EXPECT_FALSE(panel.isHistoryShown());
    EXPECT_FALSE(lane->isVisible());
    EXPECT_TRUE(panel.areMetersVertical());
    EXPECT_GT(mid->getHeight(), metersWithHistory);
    EXPECT_TRUE(correlation->isVisible());
    EXPECT_LE(mid->getBottom(), correlation->getY());
    // The restore row is labelled and sits below everything else, inside the panel.
    EXPECT_TRUE(handle->isVisible());
    EXPECT_EQ(handle->getTitle(), "Show Full band history");
    EXPECT_GE(handle->getY(), correlation->getBottom());
    EXPECT_TRUE(panel.getLocalBounds().contains(handle->getBounds()));
    EXPECT_EQ(editor.getHeight(), editorHeight);

    // The setting in Settings is the same switch.
    const SettingsPanel settings(processor.getParameters(), processor.getHistory(), state);
    auto* toggle = buttonWithText(settings, "Show full band history");
    ASSERT_NE(toggle, nullptr);
    EXPECT_FALSE(toggle->getToggleState());
    toggle->setToggleState(true, juce::sendNotificationSync);
    access.refresh(0.0);
    EXPECT_TRUE(panel.isHistoryShown());
    EXPECT_EQ(mid->getHeight(), metersWithHistory);

    // The rail shows neither the lane nor its handle.
    clickChevron(editor);
    EXPECT_FALSE(handle->isVisible());
    EXPECT_FALSE(lane->isVisible());
}

/// A panel too short for vertical meters beside its history keeps horizontal meters and gives the lane the rest,
/// and hiding the lane there turns the meters vertical.
TEST(FullBandPanel, HidingTheHistoryTurnsTheMetersVerticalInAShortPanel)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    state.setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, true, nullptr);
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    auto& panel = panelOf(editor);
    auto* lane = childWithTitle(editor, "Full band stereo history");
    auto* correlation = childWithTitle(editor, "Full band correlation");
    auto* handle = settingsControl<DisplayDisclosure>(editor, "full-band-history-disclosure");
    ASSERT_NE(lane, nullptr);
    ASSERT_NE(correlation, nullptr);
    ASSERT_NE(handle, nullptr);
    // The minimum height, the correlation meter with its gap, and 180 pixels for the handle and the lane.
    panel.setSize(panel.getWidth(), FULL_BAND_PANEL_MIN_HEIGHT + 6 + BAND_CORRELATION_HEIGHT + 180);
    EXPECT_TRUE(panel.isHistoryShown());
    EXPECT_FALSE(panel.areMetersVertical());
    EXPECT_GT(lane->getHeight(), FULL_BAND_HISTORY_MAX_HEIGHT);
    EXPECT_EQ(lane->getBottom(), panel.getHeight() - 10);
    EXPECT_LE(handle->getBottom(), lane->getY());

    panel.setHistoryEnabled(false);
    EXPECT_FALSE(panel.isHistoryShown());
    EXPECT_TRUE(panel.areMetersVertical());
    EXPECT_TRUE(correlation->isVisible());
    EXPECT_TRUE(handle->isVisible());
    EXPECT_EQ(handle->getBottom(), panel.getHeight() - 10);

    // At the minimum height nothing but the sliders and the horizontal meters fits, and no handle offers the lane.
    panel.setHistoryEnabled(true);
    panel.setSize(panel.getWidth(), FULL_BAND_PANEL_MIN_HEIGHT);
    EXPECT_FALSE(panel.isHistoryShown());
    EXPECT_FALSE(panel.areMetersVertical());
    EXPECT_FALSE(correlation->isVisible());
    EXPECT_FALSE(handle->isVisible());
    panel.setHistoryEnabled(false);
    EXPECT_FALSE(handle->isVisible());
}

TEST(FullBandPanel, SettingsAndOlderStatesControlThePersistedVisibility)
{
    ImageControlProcessor source;
    juce::MemoryBlock saved;
    source.getStateInformation(saved);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(saved.getData(), static_cast<int>(saved.getSize()));
    ASSERT_NE(xml, nullptr);
    auto* editorState = xml->getChildByName("EditorState");
    ASSERT_NE(editorState, nullptr);
    editorState->removeAttribute(SHOW_FULL_BAND_PANEL_PROPERTY);
    juce::AudioProcessor::copyXmlToBinary(*xml, saved);
    ImageControlProcessor restored;
    auto& state = restored.getEditorState();
    state.setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, true, nullptr);
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_FALSE(booleanSetting(state, SHOW_FULL_BAND_PANEL_PROPERTY));

    SettingsPanel settings(restored.getParameters(), restored.getHistory(), state);
    auto* toggle = buttonWithText(settings, "Show full band controls");
    ASSERT_NE(toggle, nullptr);
    toggle->setToggleState(true, juce::sendNotificationSync);
    EXPECT_TRUE(booleanSetting(state, SHOW_FULL_BAND_PANEL_PROPERTY));
    settings.resetDisplayAppearance();
    EXPECT_TRUE(booleanSetting(state, SHOW_FULL_BAND_PANEL_PROPERTY));
    const ImageControlEditor editor(restored);
    EXPECT_TRUE(panelOf(editor).isExpanded());
}

TEST(FullBandPanel, ControlsAndMetersHaveAccessibleNamesInEachState)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    auto* chevron = settingsControl<juce::Button>(editor, "full-band-chevron");
    ASSERT_NE(chevron, nullptr);
    EXPECT_EQ(chevron->getTitle(), "Show full band controls");
    EXPECT_TRUE(chevron->getWantsKeyboardFocus());
    EXPECT_TRUE(childWithTitle(editor, "Full band Mid peak, collapsed")->isVisible());
    EXPECT_TRUE(childWithTitle(editor, "Full band Side peak, collapsed")->isVisible());
    EXPECT_FALSE(childWithTitle(editor, "Full band Mid")->isVisible());
    clickChevron(editor);
    EXPECT_EQ(chevron->getTitle(), "Hide full band controls");
    for (const auto* title :
         {
             "Full band Mid",
             "Full band Side",
             "Full band Width",
             "Full band Mid peak",
             "Full band Side peak",
             "Full band correlation",
             "Full band stereo history",
         })
    {
        auto* control = childWithTitle(editor, title);
        ASSERT_NE(control, nullptr) << title;
        EXPECT_TRUE(control->isVisible()) << title;
    }
    EXPECT_FALSE(childWithTitle(editor, "Full band Mid peak, collapsed")->isVisible());
}

/// The meter range spans the straight part of the track, which continues past both ends by its rounded end,
/// so the first and the last scale tick meet a straight edge of the bar.
TEST(PeakMeter, LevelsSpanTheStraightPartOfTheTrack)
{
    for (const auto& [width, height] : {std::pair {240, 14}, std::pair {10, 160}}) {
        plugin_shared::PeakMeter meter("Mid", plugin_shared::ColourRole::accent, false);
        meter.setSize(width, height);
        const auto track = meter.trackBounds();
        const auto levels = meter.levelBounds();
        EXPECT_GT(plugin_shared::PEAK_TRACK_RADIUS, 0.0F);
        if (height > width) {
            EXPECT_FLOAT_EQ(levels.getX(), track.getX());
            EXPECT_FLOAT_EQ(levels.getWidth(), track.getWidth());
            EXPECT_FLOAT_EQ(levels.getY(), track.getY() + plugin_shared::PEAK_TRACK_RADIUS);
            EXPECT_FLOAT_EQ(levels.getBottom(), track.getBottom() - plugin_shared::PEAK_TRACK_RADIUS);
        } else {
            EXPECT_FLOAT_EQ(levels.getY(), track.getY());
            EXPECT_FLOAT_EQ(levels.getHeight(), track.getHeight());
            EXPECT_FLOAT_EQ(levels.getX(), track.getX() + plugin_shared::PEAK_TRACK_RADIUS);
            EXPECT_FLOAT_EQ(levels.getRight(), track.getRight() - plugin_shared::PEAK_TRACK_RADIUS);
        }
    }
}

/// A vertical meter with a readout has a thicker bar than one without and shows its held peak below the bar,
/// with the unit only when it is as wide as the readout of a horizontal meter.
TEST(PeakMeter, VerticalReadoutSitsBelowAThickerBar)
{
    plugin_shared::PeakMeter plain("Mid", plugin_shared::ColourRole::accent, false);
    plugin_shared::PeakMeter large("Mid", plugin_shared::ColourRole::accent, true);
    plain.setSize(64, 200);
    large.setSize(64, 200);
    EXPECT_TRUE(plain.readoutBounds().isEmpty());
    EXPECT_GT(large.trackBounds().getWidth(), plain.trackBounds().getWidth());
    EXPECT_FLOAT_EQ(large.trackBounds().getCentreX(), 32.0F);
    const auto readout = large.readoutBounds();
    EXPECT_FLOAT_EQ(readout.getWidth(), 64.0F);
    EXPECT_FLOAT_EQ(readout.getBottom(), 200.0F);
    EXPECT_GT(readout.getY(), large.trackBounds().getBottom());
    EXPECT_FLOAT_EQ(plain.trackBounds().getBottom(), 200.0F);

    plugin_shared::PeakMeter horizontal("Mid", plugin_shared::ColourRole::accent, true);
    horizontal.setSize(240, 14);
    EXPECT_FLOAT_EQ(horizontal.readoutBounds().getRight(), 240.0F);
    EXPECT_GT(horizontal.readoutBounds().getX(), horizontal.trackBounds().getRight());
}

/// A horizontal scale placed around level bounds spans exactly them with its ticks,
/// and keeps room past both ends, so every number centres under its tick, the first and the last one included.
TEST(PeakMeterScale, HorizontalNumbersCentreUnderTheirTicks)
{
    plugin_shared::PeakMeterScale scale;
    const juce::Rectangle<int> levels(40, 20, 300, 14);
    scale.setBoundsAroundLevels(levels);
    EXPECT_EQ((scale.levelBounds() + scale.getPosition().toFloat()).toNearestInt(), levels);
    for (const int minDb : plugin_shared::METER_MIN_DB_CHOICES) {
        for (const int maxDb : plugin_shared::METER_MAX_DB_CHOICES) {
            if (maxDb - minDb < plugin_shared::MIN_METER_SPAN_DB) {
                continue;
            }
            SCOPED_TRACE(juce::String(minDb) + " to " + juce::String(maxDb));
            scale.setMeterRange({.minDb = minDb, .maxDb = maxDb});
            const auto ticks = scale.ticks();
            const auto numbers = scale.numbers();
            ASSERT_FALSE(ticks.empty());
            EXPECT_FLOAT_EQ(ticks.front().bounds.getX(), scale.levelBounds().getX());
            EXPECT_FLOAT_EQ(ticks.back().bounds.getRight(), scale.levelBounds().getRight());
            EXPECT_TRUE(
                std::ranges::contains(numbers, static_cast<float>(minDb), &plugin_shared::ScaleNumber::decibels)
            );
            EXPECT_TRUE(
                std::ranges::contains(numbers, static_cast<float>(maxDb), &plugin_shared::ScaleNumber::decibels)
            );
            for (const auto& number : numbers) {
                const auto tick = std::ranges::find(ticks, number.decibels, &plugin_shared::ScaleTick::decibels);
                ASSERT_NE(tick, ticks.end());
                EXPECT_NEAR(number.bounds.getCentreX(), tick->bounds.getCentreX(), 0.01F)
                    << plugin_shared::peakScaleText(number.decibels);
                EXPECT_TRUE(scale.getLocalBounds().toFloat().contains(number.bounds));
            }
        }
    }
}

/// Only the 0 dBFS tick takes the colour of the meters' 0 dBFS line,
/// which is stronger than the other ticks in both themes.
TEST(PeakMeterScale, ZeroTickContinuesTheZeroLineInItsColour)
{
    EXPECT_EQ(plugin_shared::peakScaleTickRole(0.0F), plugin_shared::PEAK_ZERO_LINE_ROLE);
    for (const float decibels : {-48.0F, -6.0F, 6.0F, 12.0F}) {
        EXPECT_EQ(plugin_shared::peakScaleTickRole(decibels), plugin_shared::ColourRole::muted) << decibels;
    }
    for (const auto theme : {plugin_shared::Theme::dark, plugin_shared::Theme::light}) {
        const auto& palette = plugin_shared::paletteOf(theme);
        const auto zeroLine = plugin_shared::paletteColour(palette, plugin_shared::PEAK_ZERO_LINE_ROLE);
        EXPECT_GT(
            plugin_shared::test::contrastRatio(zeroLine, palette.control),
            plugin_shared::test::contrastRatio(palette.muted, palette.control)
        );
    }
}

/// The rail and the tall open panel stand their meters around a vertical scale that touches both tracks,
/// and the open panel too short for that lays them over a horizontal scale.
/// Each scale spans exactly the meter range on its meters.
TEST(FullBandPanel, MeterCaptionsColoursAndScalesLineUpInEachState)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    state.setProperty(EDITOR_HEIGHT_PROPERTY, 900, nullptr);
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    for (const auto* layout : {"rail", "open tall", "open short"}) {
        SCOPED_TRACE(layout);
        const bool open = juce::String(layout) != "rail";
        if (panelOf(editor).isExpanded() != open) {
            clickChevron(editor);
        }
        if (juce::String(layout) == "open short") {
            // The shortest fixed-height layout leaves the panel only its minimum height.
            state.setProperty(HIDE_SPECTROGRAM_PROPERTY, true, nullptr);
            state.setProperty(COMPACT_BAND_CONTROLS_PROPERTY, true, nullptr);
            state.setProperty(SHOW_BAND_CORRELATION_PROPERTY, false, nullptr);
            access.refresh(0.0);
        }
        const bool vertical = juce::String(layout) != "open short";
        EXPECT_EQ(panelOf(editor).areMetersVertical(), open && vertical);
        const juce::String suffix = open ? "" : ", collapsed";
        auto* mid = dynamic_cast<plugin_shared::PeakMeter*>(childWithTitle(editor, "Full band Mid peak" + suffix));
        auto* side = dynamic_cast<plugin_shared::PeakMeter*>(childWithTitle(editor, "Full band Side peak" + suffix));
        auto* scale = settingsControl<plugin_shared::PeakMeterScale>(
            editor, open ? "full-band-peak-scale" : "full-band-rail-peak-scale"
        );
        ASSERT_NE(mid, nullptr);
        ASSERT_NE(side, nullptr);
        ASSERT_NE(scale, nullptr);
        EXPECT_EQ(mid->caption(), "M");
        EXPECT_EQ(side->caption(), "S");
        EXPECT_NE(mid->colour(), side->colour());
        EXPECT_TRUE(scale->isVisible());
        const auto midTrack = (mid->trackBounds() + mid->getBoundsInParent().getPosition().toFloat()).toNearestInt();
        const auto sideTrack = (side->trackBounds() + side->getBoundsInParent().getPosition().toFloat()).toNearestInt();
        const auto midLevels = (mid->levelBounds() + mid->getBoundsInParent().getPosition().toFloat()).toNearestInt();
        const auto sideLevels
            = (side->levelBounds() + side->getBoundsInParent().getPosition().toFloat()).toNearestInt();
        const auto scaleBounds = scale->getBoundsInParent();
        const auto scaleLevels = (scale->levelBounds() + scaleBounds.getPosition().toFloat()).toNearestInt();
        EXPECT_TRUE(midTrack.contains(midLevels));
        EXPECT_TRUE(scaleBounds.contains(scaleLevels));
        EXPECT_TRUE(panelOf(editor).getLocalBounds().contains(mid->getBoundsInParent()));
        EXPECT_TRUE(panelOf(editor).getLocalBounds().contains(side->getBoundsInParent()));
        if (vertical) {
            EXPECT_EQ(midLevels.getY(), sideLevels.getY());
            EXPECT_EQ(scaleLevels.getY(), midLevels.getY());
            EXPECT_EQ(scaleLevels.getBottom(), midLevels.getBottom());
            EXPECT_EQ(scaleBounds.getX(), midTrack.getRight());
            EXPECT_EQ(scaleBounds.getRight(), sideTrack.getX());
        } else {
            EXPECT_EQ(midLevels.getX(), sideLevels.getX());
            EXPECT_EQ(midLevels.getRight(), sideLevels.getRight());
            EXPECT_EQ(scaleLevels.getX(), sideLevels.getX());
            EXPECT_EQ(scaleLevels.getRight(), sideLevels.getRight());
            EXPECT_GE(scaleBounds.getY(), sideTrack.getBottom());
        }
        if (open) {
            // The held-peak readouts keep clear of the bars, below vertical ones and beside horizontal ones.
            for (const auto* meter : {mid, side}) {
                EXPECT_FALSE(meter->readoutBounds().isEmpty());
                EXPECT_FALSE(meter->readoutBounds().intersects(meter->trackBounds()));
                EXPECT_TRUE(meter->getLocalBounds().toFloat().contains(meter->readoutBounds()));
            }
            if (vertical) {
                EXPECT_GT(midTrack.getHeight(), 100);
                EXPECT_FALSE(mid->getBoundsInParent().intersects(side->getBoundsInParent()));
            }
        } else {
            EXPECT_LE(side->getBoundsInParent().getRight(), FULL_BAND_RAIL_WIDTH);
        }
        EXPECT_TRUE(std::ranges::contains(scale->labelledDecibels(), 0.0F));
    }
}

/// Every number of the rail's scale has room for its whole text between the meters,
/// and no tick touches a number, for every range the settings can select and at several editor heights.
TEST(FullBandPanel, RailScaleNumbersFitBetweenTheMetersClearOfTheTicks)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    ASSERT_FALSE(panelOf(editor).isExpanded());
    auto* scale = settingsControl<plugin_shared::PeakMeterScale>(editor, "full-band-rail-peak-scale");
    auto* mid = dynamic_cast<plugin_shared::PeakMeter*>(childWithTitle(editor, "Full band Mid peak, collapsed"));
    auto* side = dynamic_cast<plugin_shared::PeakMeter*>(childWithTitle(editor, "Full band Side peak, collapsed"));
    ASSERT_NE(scale, nullptr);
    ASSERT_NE(mid, nullptr);
    ASSERT_NE(side, nullptr);
    const auto font = plugin_shared::peakScaleFont();
    for (const int height : {560, 720, 1000}) {
        state.setProperty(EDITOR_HEIGHT_PROPERTY, height, nullptr);
        for (const int minDb : plugin_shared::METER_MIN_DB_CHOICES) {
            for (const int maxDb : plugin_shared::METER_MAX_DB_CHOICES) {
                if (maxDb - minDb < plugin_shared::MIN_METER_SPAN_DB) {
                    continue;
                }
                SCOPED_TRACE(juce::String(minDb) + " to " + juce::String(maxDb) + " at " + juce::String(height));
                plugin_shared::storeMeterRange(state, {.minDb = minDb, .maxDb = maxDb});
                access.refresh(0.0);
                const auto numbers = scale->numbers();
                const auto ticks = scale->ticks();
                const auto local = scale->getLocalBounds().toFloat();
                EXPECT_GE(numbers.size(), 2U);
                for (const auto& number : numbers) {
                    const auto text = plugin_shared::peakScaleText(number.decibels);
                    EXPECT_TRUE(local.contains(number.bounds)) << text;
                    EXPECT_LE(juce::GlyphArrangement::getStringWidth(font, text), number.bounds.getWidth()) << text;
                    for (const auto& tick : ticks) {
                        EXPECT_FALSE(tick.bounds.intersects(number.bounds)) << text;
                    }
                }
                for (const auto& tick : ticks) {
                    EXPECT_TRUE(local.contains(tick.bounds));
                }
                // The column is wide enough that every level keeps its tick on both sides of the numbers.
                const int levels = (maxDb - minDb) / plugin_shared::PEAK_SCALE_TICK_DB + 1;
                EXPECT_EQ(std::ssize(ticks), levels * 2);
                expectRailTicksJoinTheTracks(*scale, *mid, *side);
                EXPECT_LE(side->getBoundsInParent().getRight(), FULL_BAND_RAIL_WIDTH);
            }
        }
    }
}

TEST(FullBandPanel, PeaksAndFullBandReadingsFlowOnlyWhileShowing)
{
    ImageControlProcessor processor;
    processor.prepareToPlay(48'000.0, 256);
    auto& state = processor.getEditorState();
    state.setProperty(SHOW_BAND_CORRELATION_PROPERTY, false, nullptr);
    state.setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, true, nullptr);
    {
        ImageControlEditor editor(processor);
        MeterDisplayTestAccess access(editor);
        access.disableDisplayCallbacks();
        plugin_shared::test::showOnDesktop(editor);
        editor.setVisible(true);
        access.refresh(0.0);
        renderMidOnly(processor);
        access.refresh(0.1);
        auto* mid = dynamic_cast<plugin_shared::PeakMeter*>(childWithTitle(editor, "Full band Mid peak"));
        auto* side = dynamic_cast<plugin_shared::PeakMeter*>(childWithTitle(editor, "Full band Side peak"));
        auto* correlation
            = dynamic_cast<plugin_shared::CorrelationMeter*>(childWithTitle(editor, "Full band correlation"));
        ASSERT_NE(mid, nullptr);
        ASSERT_NE(side, nullptr);
        ASSERT_NE(correlation, nullptr);
        EXPECT_NEAR(mid->levelDecibels(), 20.0F * std::log10(0.25F), 0.01F);
        EXPECT_TRUE(std::isinf(side->levelDecibels()));
        EXPECT_NEAR(correlation->trendValue().value_or(0.0F), 1.0F, 1.0e-5F);
        EXPECT_EQ(access.history().series(FULL_BAND_METER).size(), 1U);

        // Hiding the editor stops peak metering and clears every meter.
        editor.setVisible(false);
        EXPECT_FALSE(mid->heldPeakDecibels().has_value());
        EXPECT_FALSE(correlation->trendValue().has_value());
        EXPECT_EQ(access.history().series(FULL_BAND_METER).size(), 0U);
        renderMidOnly(processor);
        const auto peaks = processor.takeMidSidePeaks();
        EXPECT_FLOAT_EQ(peaks.mid, 0.0F);
    }
    processor.releaseResources();
}
}  // namespace esgrove::image_control::test
