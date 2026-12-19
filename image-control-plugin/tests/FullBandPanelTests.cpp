/// Tests the full-band inspector:
/// peak meter ballistics from injected time, the rail and panel bounds beside every other section,
/// minimum width handling, slider attachment with undo and redo, the history lane threshold,
/// persisted settings, accessibility names, and live metering.

#include "dsp/BandCorrelation.h"
#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "tests/ControlLayoutTestSupport.h"
#include "tests/MeterDisplayTestSupport.h"
#include "tests/ViewInteractionTestSupport.h"
#include "ui/BandStrip.h"
#include "ui/ControlSlider.h"
#include "ui/FullBandPanel.h"
#include "ui/SettingsPanel.h"
#include "ui/SpatialSpectrogramView.h"
#include "ui/StereoHistoryLane.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <cmath>
#include <limits>
#include <vector>

namespace esgrove::image_control::test
{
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
    for (const auto* child : editor.getChildren()) {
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
}  // namespace

TEST(PeakMeter, BallisticsRiseInstantlyHoldThenReleaseFromElapsedTime)
{
    PeakMeter meter("Mid", true);
    EXPECT_EQ(meter.getTitle(), "Full band Mid peak");
    EXPECT_EQ(meter.valueText(), "No signal");
    EXPECT_EQ(meter.readoutText(), "-inf");
    meter.push(0.5F, 0.0);
    EXPECT_NEAR(meter.levelDecibels(), HALF_DECIBELS, 1.0e-4F);
    // Silence within the hold keeps the level, and the rest of the step releases at 12 dB per second.
    meter.push(0.0F, 0.5);
    EXPECT_NEAR(meter.levelDecibels(), HALF_DECIBELS, 1.0e-4F);
    meter.push(0.0F, 1.0);
    EXPECT_NEAR(meter.levelDecibels(), HALF_DECIBELS - 6.0F, 1.0e-4F);
    // A lower peak never pulls the level below the release, and a higher one replaces it instantly.
    meter.push(0.25F, 0.0);
    EXPECT_NEAR(meter.levelDecibels(), HALF_DECIBELS - 6.0F, 1.0e-4F);
    meter.push(1.0F, 0.1);
    EXPECT_NEAR(meter.levelDecibels(), 0.0F, 1.0e-6F);
    EXPECT_EQ(meter.readoutText(), "0.0");
    meter.push(2.0F, std::numeric_limits<double>::quiet_NaN());
    EXPECT_EQ(meter.readoutText(), "+6.0");
    ASSERT_TRUE(meter.heldPeakDecibels().has_value());
    EXPECT_GT(meter.heldPeakDecibels().value_or(0.0F), 0.0F);
    // A long silence releases below the scale to silent, while the held readout remains.
    meter.push(0.0F, 10.0);
    EXPECT_TRUE(std::isinf(meter.levelDecibels()));
    EXPECT_EQ(meter.valueText(), "Peak silent, held +6.0 dBFS");
    const auto handler = meter.createAccessibilityHandler();
    ASSERT_NE(handler->getValueInterface(), nullptr);
    EXPECT_TRUE(handler->getValueInterface()->isReadOnly());
    EXPECT_EQ(handler->getValueInterface()->getCurrentValueAsString(), meter.valueText());

    // A left click resets the held readout, and clearing forgets the level too.
    meter.setSize(200, 12);
    meter.mouseDown(mouseEvent(meter, {10.0F, 6.0F}, {10.0F, 6.0F}, juce::ModifierKeys::leftButtonModifier));
    EXPECT_FALSE(meter.heldPeakDecibels().has_value());
    EXPECT_EQ(meter.readoutText(), "-inf");
    meter.push(0.5F, 0.0);
    meter.clear();
    EXPECT_TRUE(std::isinf(meter.levelDecibels()));
    EXPECT_FALSE(meter.heldPeakDecibels().has_value());
}

/// Software painting of the horizontal readout meter and the vertical rail meter traverses silence,
/// a level below 0 dBFS, and a level above it, without pixel comparisons, and leaves the ballistics unchanged.
TEST(PeakMeter, SoftwarePaintPreservesLevelAndHeldPeak)
{
    PeakMeter readoutMeter("Mid", true);
    readoutMeter.setSize(200, 12);
    PeakMeter railMeter("Side", false);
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
        auto* slider = dynamic_cast<ControlSlider*>(childWithTitle(editor, title));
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
    EXPECT_NEAR(dynamic_cast<ControlSlider*>(childWithTitle(editor, "Full band Side"))->getValue(), -6.0, 1.0e-4);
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

    SettingsPanel settings(state);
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
        editor.addToDesktop(0);
        editor.setVisible(true);
        access.refresh(0.0);
        renderMidOnly(processor);
        access.refresh(0.1);
        auto* mid = dynamic_cast<PeakMeter*>(childWithTitle(editor, "Full band Mid peak"));
        auto* side = dynamic_cast<PeakMeter*>(childWithTitle(editor, "Full band Side peak"));
        auto* correlation = dynamic_cast<BandCorrelationMeter*>(childWithTitle(editor, "Full band correlation"));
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
