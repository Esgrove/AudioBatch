/// Tests the history lanes in the real editor: readouts and accessibility, bins fixed on the history clock,
/// a redraw on every display frame, the readings they plot, their alignment with the strips, the hidden default,
/// column alignment and height rules, persisted settings, and metering while only the lanes are shown.

#include "dsp/BandCorrelation.h"
#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/ui/CorrelationMeter.h"
#include "plugin-shared/ui/DisplayDisclosure.h"
#include "plugin-shared/ui/HistorySeries.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "tests/ControlLayoutTestSupport.h"
#include "tests/MeterDisplayTestSupport.h"
#include "tests/ViewInteractionTestSupport.h"
#include "ui/BandStrip.h"
#include "ui/SettingsPanel.h"
#include "ui/StereoHistory.h"
#include "ui/StereoHistoryLane.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <limits>
#include <utility>
#include <vector>

namespace esgrove::image_control::test
{
using plugin_shared::DisplayDisclosure;

namespace
{
/// Unavailable reading, as the processor reports silence.
constexpr float UNAVAILABLE {std::numeric_limits<float>::quiet_NaN()};
/// Band names in the order of the lanes.
constexpr std::array BAND_NAMES {"Low", "Low Mid", "High Mid", "High"};

/// Returns the strip that holds a band's Mid slider.
juce::Component* stripOf(const ImageControlEditor& editor, const std::size_t band)
{
    const auto* mid = childWithTitle(editor, juce::String(BAND_NAMES.at(band)) + " Mid");
    return mid != nullptr ? mid->getParentComponent() : nullptr;
}

/// Renders correlated audio that only the High band carries, so its correlation is +1.
void renderHighBand(ImageControlProcessor& processor)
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

/// Pushes one reading to every series of a history.
void pushAll(StereoHistory& history, const float correlation, const float width, const double elapsed)
{
    BandCorrelations correlations {};
    correlations.fill(correlation);
    MeasuredWidths widths {};
    widths.fill(width);
    history.push(correlations, widths, {.correlation = correlation, .width = width}, elapsed);
}
}  // namespace

TEST(StereoHistoryLane, ReadoutsFollowTheLatestCurrentBucketAsAReadOnlyValue)
{
    StereoHistory history;
    StereoHistoryLane lane(history, 0, "Low");
    EXPECT_EQ(lane.getTitle(), "Low stereo history");
    EXPECT_EQ(lane.valueText(), "Unavailable");
    pushAll(history, 0.5F, 1.25F, 0.0);
    lane.refresh(DEFAULT_HISTORY_SECONDS);
    EXPECT_EQ(lane.correlationText(), "+0.50");
    EXPECT_EQ(lane.widthText(), "1.25");
    EXPECT_EQ(lane.valueText(), "Correlation +0.50, width 1.25");
    const auto handler = lane.createAccessibilityHandler();
    ASSERT_NE(handler->getValueInterface(), nullptr);
    EXPECT_TRUE(handler->getValueInterface()->isReadOnly());
    EXPECT_EQ(handler->getValueInterface()->getCurrentValueAsString(), lane.valueText());

    // A one-sided reading has a width but no correlation, and Side-only power has no finite width.
    pushAll(history, UNAVAILABLE, std::numeric_limits<float>::infinity(), 0.1);
    lane.refresh(DEFAULT_HISTORY_SECONDS);
    EXPECT_EQ(lane.valueText(), "Correlation unavailable, width Side only");
    pushAll(history, -0.25F, 0.5F, 0.1);
    EXPECT_EQ(lane.correlationText(), "-0.25");

    // Readouts go blank once the readings stop, while the retained buckets still draw.
    pushAll(history, UNAVAILABLE, UNAVAILABLE, 0.2);
    lane.refresh(30.0);
    EXPECT_EQ(lane.valueText(), "Unavailable");
    EXPECT_DOUBLE_EQ(lane.spanSeconds(), 30.0);
    EXPECT_GT(history.series(0).size(), 0U);
}

/// Software painting traverses envelopes, gaps, one-sided and over-range widths, every span,
/// and a lane too narrow to plot, without pixel comparisons, and leaves the history and readouts unchanged.
TEST(StereoHistoryLane, SoftwarePaintPreservesHistoryAndReadouts)
{
    StereoHistory history;
    StereoHistoryLane lane(history, 0, "Low");
    lane.setSize(200, STEREO_HISTORY_HEIGHT);
    const juce::Image image(juce::Image::ARGB, lane.getWidth(), lane.getHeight(), true);
    juce::Graphics graphics(image);
    lane.paint(graphics);
    EXPECT_EQ(lane.valueText(), "Unavailable");

    // Alternating readings fill several buckets per column at the longer spans, so columns draw envelopes,
    // and widths above the display range draw the over-range marker.
    constexpr int readingCount {400};
    for (int reading = 0; reading < readingCount; ++reading) {
        const bool even = reading % 2 == 0;
        pushAll(history, even ? 0.75F : -0.5F, even ? 3.0F : 0.5F, reading * HISTORY_BUCKET_SECONDS);
    }
    // A silent stretch leaves a gap, then a one-sided reading has a width but no correlation,
    // and Side-only power has an infinite width.
    const double resumeSeconds {(readingCount + 40) * HISTORY_BUCKET_SECONDS};
    pushAll(history, UNAVAILABLE, 1.0F, resumeSeconds);
    pushAll(history, UNAVAILABLE, std::numeric_limits<float>::infinity(), resumeSeconds + HISTORY_BUCKET_SECONDS);
    pushAll(history, 0.25F, 1.5F, resumeSeconds + 2.0 * HISTORY_BUCKET_SECONDS);

    const std::size_t bucketCount = history.series(0).size();
    lane.refresh(DEFAULT_HISTORY_SECONDS);
    const juce::String value = lane.valueText();
    EXPECT_EQ(value, "Correlation +0.25, width 1.50");
    for (const double span : HISTORY_SPAN_CHOICES) {
        lane.refresh(span);
        lane.paint(graphics);
        EXPECT_DOUBLE_EQ(lane.spanSeconds(), span);
    }
    lane.setSize(0, STEREO_HISTORY_HEIGHT);
    lane.paint(graphics);
    EXPECT_EQ(history.series(0).size(), bucketCount);
    EXPECT_EQ(lane.valueText(), value);
}

TEST(StereoHistoryLane, BinsStayFixedOnTheHistoryClockWhileTimeAdvances)
{
    // A 30 second span over 200 columns puts three buckets in each bin.
    constexpr double span {30.0};
    constexpr int columns {200};
    StereoHistory history;
    for (int frame = 0; frame < 40 * 144; ++frame) {
        const auto phase = static_cast<float>(frame) * 0.05F;
        pushAll(history, std::sin(phase), 1.0F + 0.5F * std::cos(phase * 0.7F), 1.0 / 144.0);
    }
    auto previous = historyBins(history.series(0), history.nowSeconds(), span, columns);
    ASSERT_GE(previous.size(), 150U);
    for (int frame = 0; frame < 144; ++frame) {
        pushAll(history, 0.0F, 1.0F, 1.0 / 144.0);
        const auto now = history.nowSeconds();
        const auto current = historyBins(history.series(0), now, span, columns);
        ASSERT_FALSE(current.empty());
        // Every bin fully inside both frames keeps its place and its readings, so the trace only moves.
        for (const auto& bin : current) {
            if (bin.startSeconds < now - span + 1.0 || bin.endSeconds > now - 1.0) {
                continue;
            }
            const auto match = std::ranges::find_if(previous, [&bin](const StereoHistoryBin& other) {
                return juce::exactlyEqual(other.startSeconds, bin.startSeconds);
            });
            ASSERT_NE(match, previous.end()) << bin.startSeconds;
            EXPECT_TRUE(juce::exactlyEqual(match->endSeconds, bin.endSeconds));
            EXPECT_TRUE(
                juce::exactlyEqual(
                    match->readings.at(CORRELATION_READING).minimum, bin.readings.at(CORRELATION_READING).minimum
                )
            );
            EXPECT_TRUE(
                juce::exactlyEqual(
                    match->readings.at(CORRELATION_READING).maximum, bin.readings.at(CORRELATION_READING).maximum
                )
            );
            EXPECT_TRUE(
                juce::exactlyEqual(
                    match->readings.at(CORRELATION_READING).last, bin.readings.at(CORRELATION_READING).last
                )
            );
            EXPECT_TRUE(
                juce::exactlyEqual(match->readings.at(WIDTH_READING).minimum, bin.readings.at(WIDTH_READING).minimum)
            );
            EXPECT_TRUE(
                juce::exactlyEqual(match->readings.at(WIDTH_READING).maximum, bin.readings.at(WIDTH_READING).maximum)
            );
            EXPECT_TRUE(
                juce::exactlyEqual(match->readings.at(WIDTH_READING).last, bin.readings.at(WIDTH_READING).last)
            );
        }
        for (std::size_t index = 1; index < current.size(); ++index) {
            EXPECT_GE(current[index].startSeconds, current[index - 1].endSeconds - 1.0e-9);
        }
        previous = current;
    }
    // Spans that fit every bucket in its own pixel keep one bucket per bin.
    const auto fine = historyBins(history.series(0), history.nowSeconds(), 5.0, columns);
    EXPECT_NEAR(fine.front().endSeconds - fine.front().startSeconds, HISTORY_BUCKET_SECONDS, 1.0e-12);
    EXPECT_TRUE(historyBins(history.series(0), history.nowSeconds(), span, 0).empty());
}

TEST(StereoHistoryLane, RefreshFollowsEveryDisplayFrameWhileThereIsHistory)
{
    StereoHistory history;
    StereoHistoryLane lane(history, 0, "Low");
    lane.setSize(300, STEREO_HISTORY_HEIGHT);
    pushAll(history, 0.5F, 1.0F, 0.0);
    lane.refresh(60.0);
    // At 60 seconds over a few hundred pixels one frame moves the trace by a fraction of a pixel,
    // and the lane still redraws it for every frame.
    for (int frame = 0; frame < 20; ++frame) {
        pushAll(history, 0.5F, 1.0F, 1.0 / 144.0);
        lane.refresh(60.0);
        EXPECT_TRUE(juce::exactlyEqual(lane.shownSeconds(), history.nowSeconds()));
    }
}

TEST(StereoHistoryLane, TracesSelectWhichReadingsTheLaneReadsOut)
{
    StereoHistory history;
    StereoHistoryLane lane(history, 0, "Low");
    EXPECT_EQ(lane.shownTraces(), HistoryTraces::both);
    pushAll(history, 0.5F, 1.25F, 0.0);
    lane.refresh(DEFAULT_HISTORY_SECONDS);
    EXPECT_EQ(lane.valueText(), "Correlation +0.50, width 1.25");
    lane.setTraces(HistoryTraces::correlation);
    EXPECT_EQ(lane.shownTraces(), HistoryTraces::correlation);
    EXPECT_EQ(lane.valueText(), "Correlation +0.50");
    lane.setTraces(HistoryTraces::width);
    EXPECT_EQ(lane.valueText(), "Width 1.25");
    // A hidden reading never makes the lane report an unavailable one.
    pushAll(history, 0.25F, UNAVAILABLE, 0.1);
    EXPECT_EQ(lane.valueText(), "Unavailable");
    lane.setTraces(HistoryTraces::correlation);
    EXPECT_EQ(lane.valueText(), "Correlation +0.25");
    lane.setTraces(HistoryTraces::both);
    EXPECT_EQ(lane.valueText(), "Correlation +0.25, width unavailable");
}

TEST(StereoHistoryEditor, MetersAndLanesSpanTheirStripsSoTheGapsBetweenBandsMatch)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    state.setProperty(SHOW_STEREO_HISTORY_PROPERTY, true, nullptr);
    state.setProperty(EDITOR_WIDTH_PROPERTY, 1200, nullptr);
    state.setProperty(EDITOR_HEIGHT_PROPERTY, 900, nullptr);
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        SCOPED_TRACE(BAND_NAMES.at(band));
        auto* strip = stripOf(editor, band);
        auto* meter = dynamic_cast<plugin_shared::CorrelationMeter*>(
            childWithTitle(editor, juce::String(BAND_NAMES.at(band)) + " correlation")
        );
        auto* lane = dynamic_cast<StereoHistoryLane*>(
            childWithTitle(editor, juce::String(BAND_NAMES.at(band)) + " stereo history")
        );
        ASSERT_NE(strip, nullptr);
        ASSERT_NE(meter, nullptr);
        ASSERT_NE(lane, nullptr);
        // The meter track and the lane plot span exactly the strip panel below them,
        // so every row leaves the same gap between neighbouring bands.
        const auto track = meter->trackBounds() + meter->getPosition().toFloat();
        const auto plot = lane->plotBounds() + lane->getPosition().toFloat();
        EXPECT_FLOAT_EQ(track.getX(), static_cast<float>(strip->getX()));
        EXPECT_FLOAT_EQ(track.getRight(), static_cast<float>(strip->getRight()));
        EXPECT_FLOAT_EQ(plot.getX(), static_cast<float>(strip->getX()));
        EXPECT_FLOAT_EQ(plot.getRight(), static_cast<float>(strip->getRight()));
    }
}

TEST(StereoHistoryEditor, SettingsChooseTheReadingsOfEveryLaneAndOlderStatesPlotBoth)
{
    ImageControlProcessor source;
    juce::MemoryBlock saved;
    source.getStateInformation(saved);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(saved.getData(), static_cast<int>(saved.getSize()));
    ASSERT_NE(xml, nullptr);
    auto* editorState = xml->getChildByName("EditorState");
    ASSERT_NE(editorState, nullptr);
    editorState->removeAttribute(HISTORY_TRACES_PROPERTY);
    juce::AudioProcessor::copyXmlToBinary(*xml, saved);
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    state.setProperty(HISTORY_TRACES_PROPERTY, "width", nullptr);
    processor.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_EQ(historyTracesSetting(state), HistoryTraces::both);
    state.setProperty(SHOW_STEREO_HISTORY_PROPERTY, true, nullptr);
    state.setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, true, nullptr);
    state.setProperty(EDITOR_HEIGHT_PROPERTY, 900, nullptr);
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    std::vector<StereoHistoryLane*> lanes;
    for (const auto* name : {"Low", "Low Mid", "High Mid", "High", "Full band"}) {
        auto* lane = dynamic_cast<StereoHistoryLane*>(childWithTitle(editor, juce::String(name) + " stereo history"));
        ASSERT_NE(lane, nullptr) << name;
        lanes.push_back(lane);
    }

    SettingsPanel settings(processor.getParameters(), processor.getHistory(), state);
    auto* choice = settingsControl<plugin_shared::RadioChoice>(settings, HISTORY_TRACES_PROPERTY);
    ASSERT_NE(choice, nullptr);
    ASSERT_EQ(choice->optionCount(), 3U);
    EXPECT_EQ(choice->option(0).getButtonText(), "Both");
    EXPECT_EQ(choice->option(1).getButtonText(), "Correlation");
    EXPECT_EQ(choice->option(2).getButtonText(), "Width");
    EXPECT_EQ(choice->selectedIndex(), 0U);
    // Each option index selects its readings, in the order the options show.
    const std::array selections {
        std::pair<std::size_t, HistoryTraces> {1, HistoryTraces::correlation},
        std::pair<std::size_t, HistoryTraces> {2, HistoryTraces::width},
        std::pair<std::size_t, HistoryTraces> {0, HistoryTraces::both},
    };
    for (const auto& [index, traces] : selections) {
        choice->option(index).setToggleState(true, juce::sendNotificationSync);
        EXPECT_EQ(historyTracesSetting(state), traces);
        access.refresh(0.0);
        for (const auto* lane : lanes) {
            EXPECT_EQ(lane->shownTraces(), traces) << lane->getTitle();
        }
    }

    // State recalls move the selection without writing back, unknown names plot both, and the reset restores both.
    state.setProperty(HISTORY_TRACES_PROPERTY, "correlation", nullptr);
    EXPECT_EQ(choice->selectedIndex(), 1U);
    EXPECT_TRUE(choice->option(1).getToggleState());
    state.setProperty(HISTORY_TRACES_PROPERTY, "sideways", nullptr);
    EXPECT_EQ(historyTracesSetting(state), HistoryTraces::both);
    EXPECT_EQ(choice->selectedIndex(), 0U);
    state.setProperty(HISTORY_TRACES_PROPERTY, "width", nullptr);
    settings.resetDisplayAppearance();
    EXPECT_EQ(historyTracesSetting(state), HistoryTraces::both);
}

TEST(StereoHistoryEditor, HiddenByDefaultWithAHandleThatKeepsTheBandLayout)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    EXPECT_FALSE(booleanSetting(processor.getEditorState(), SHOW_STEREO_HISTORY_PROPERTY));
    auto* handle = settingsControl<DisplayDisclosure>(editor, "history-disclosure");
    ASSERT_NE(handle, nullptr);
    EXPECT_EQ(handle->getTitle(), "Show History");
    EXPECT_TRUE(handle->isVisible());
    EXPECT_TRUE(handle->getWantsKeyboardFocus());
    auto* meter = childWithTitle(editor, "High correlation");
    auto* strip = stripOf(editor, BAND_COUNT - 1);
    ASSERT_NE(meter, nullptr);
    ASSERT_NE(strip, nullptr);
    // The handle sits in the existing action row at the right, so the rows keep their spacing.
    EXPECT_EQ(strip->getY() - meter->getBottom(), 12);
    EXPECT_GE(handle->getY(), meter->getBottom());
    EXPECT_LE(handle->getBottom(), strip->getY());
    EXPECT_EQ(handle->getRight(), strip->getRight());
    EXPECT_FALSE(handle->isIndicatorShown());
    handle->setHighlighted(false);
    EXPECT_FALSE(handle->isHighlighted());
    for (const auto* name : BAND_NAMES) {
        auto* lane = childWithTitle(editor, juce::String(name) + " stereo history");
        ASSERT_NE(lane, nullptr);
        EXPECT_FALSE(lane->isVisible());
    }
}

TEST(StereoHistoryEditor, ShowingAlignsLanesWithStripsRaisesTheMinimumHeightAndPersists)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    state.setProperty(EDITOR_WIDTH_PROPERTY, 760, nullptr);
    state.setProperty(EDITOR_HEIGHT_PROPERTY, 600, nullptr);
    for (const bool correlation : {true, false}) {
        SCOPED_TRACE(correlation);
        state.setProperty(SHOW_BAND_CORRELATION_PROPERTY, correlation, nullptr);
        state.setProperty(SHOW_STEREO_HISTORY_PROPERTY, false, nullptr);
        state.setProperty(EDITOR_HEIGHT_PROPERTY, 600, nullptr);
        ImageControlEditor editor(processor);
        MeterDisplayTestAccess access(editor);
        access.disableDisplayCallbacks();
        ASSERT_EQ(editor.getHeight(), 600);
        auto* handle = settingsControl<DisplayDisclosure>(editor, "history-disclosure");
        ASSERT_NE(handle, nullptr);
        handle->onClick();
        EXPECT_TRUE(booleanSetting(state, SHOW_STEREO_HISTORY_PROPERTY));
        EXPECT_EQ(handle->getTitle(), "Hide History");
        // The shown handle is a chevron that points at the lanes from the same place in the row below them.
        const auto* lastLane = childWithTitle(editor, juce::String(BAND_NAMES.back()) + " stereo history");
        const auto* lastStrip = stripOf(editor, BAND_COUNT - 1);
        ASSERT_NE(lastLane, nullptr);
        ASSERT_NE(lastStrip, nullptr);
        EXPECT_TRUE(handle->isIndicatorShown());
        EXPECT_FALSE(handle->isIndicatorPointingDown());
        const auto handleBounds = editor.getLocalArea(handle->getParentComponent(), handle->getBounds());
        const auto laneBounds = editor.getLocalArea(lastLane->getParentComponent(), lastLane->getBounds());
        const auto stripBounds = editor.getLocalArea(lastStrip->getParentComponent(), lastStrip->getBounds());
        EXPECT_EQ(handleBounds.getRight(), stripBounds.getRight());
        EXPECT_GE(handleBounds.getY(), laneBounds.getBottom());
        EXPECT_LE(handleBounds.getBottom(), stripBounds.getY());
        EXPECT_EQ(editor.getHeight(), 600 + STEREO_HISTORY_HEIGHT);
        EXPECT_EQ(static_cast<int>(state.getProperty(EDITOR_HEIGHT_PROPERTY)), 600 + STEREO_HISTORY_HEIGHT);
        ASSERT_NE(editor.getConstrainer(), nullptr);
        EXPECT_EQ(editor.getConstrainer()->getMinimumHeight(), 600 + STEREO_HISTORY_HEIGHT);
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            const juce::String name {BAND_NAMES.at(band)};
            auto* lane = childWithTitle(editor, name + " stereo history");
            auto* strip = stripOf(editor, band);
            ASSERT_NE(lane, nullptr);
            ASSERT_NE(strip, nullptr);
            EXPECT_TRUE(lane->isVisible());
            EXPECT_EQ(lane->getX(), strip->getX());
            EXPECT_EQ(lane->getWidth(), strip->getWidth());
            EXPECT_EQ(lane->getHeight(), STEREO_HISTORY_HEIGHT);
            EXPECT_LE(lane->getBottom(), strip->getY());
            EXPECT_GE(strip->getHeight(), BAND_STRIP_MIN_HEIGHT);
            if (correlation) {
                auto* meter = childWithTitle(editor, name + " correlation");
                ASSERT_NE(meter, nullptr);
                EXPECT_GE(lane->getY(), meter->getBottom());
            }
        }
        handle->onClick();
        EXPECT_FALSE(booleanSetting(state, SHOW_STEREO_HISTORY_PROPERTY));
        EXPECT_EQ(editor.getConstrainer()->getMinimumHeight(), 600);
        EXPECT_EQ(editor.getHeight(), 600 + STEREO_HISTORY_HEIGHT);
        EXPECT_FALSE(childWithTitle(editor, "Low stereo history")->isVisible());
    }
}

TEST(StereoHistoryEditor, HiddenSpectrogramHeightIncludesTheLanesAndKeepsTheSavedExpandedHeight)
{
    for (const bool compact : {false, true}) {
        SCOPED_TRACE(compact);
        ImageControlProcessor processor;
        auto& state = processor.getEditorState();
        state.setProperty(EDITOR_HEIGHT_PROPERTY, 900, nullptr);
        state.setProperty(HIDE_SPECTROGRAM_PROPERTY, true, nullptr);
        state.setProperty(COMPACT_BAND_CONTROLS_PROPERTY, compact, nullptr);
        ImageControlEditor editor(processor);
        MeterDisplayTestAccess access(editor);
        access.disableDisplayCallbacks();
        const int withoutHistory = editor.getHeight();
        state.setProperty(SHOW_STEREO_HISTORY_PROPERTY, true, nullptr);
        access.refresh(0.0);
        EXPECT_EQ(editor.getHeight() - withoutHistory, STEREO_HISTORY_HEIGHT);
        EXPECT_EQ(static_cast<int>(state.getProperty(EDITOR_HEIGHT_PROPERTY)), 900);
        state.setProperty(SHOW_STEREO_HISTORY_PROPERTY, false, nullptr);
        access.refresh(0.0);
        EXPECT_EQ(editor.getHeight(), withoutHistory);
        state.setProperty(SHOW_STEREO_HISTORY_PROPERTY, true, nullptr);
        state.setProperty(HIDE_SPECTROGRAM_PROPERTY, false, nullptr);
        access.refresh(0.0);
        EXPECT_EQ(editor.getHeight(), 900);
        EXPECT_EQ(static_cast<int>(state.getProperty(EDITOR_HEIGHT_PROPERTY)), 900);
    }
}

TEST(StereoHistoryEditor, OlderStatesRestoreHiddenHistoryWithTheDefaultSpan)
{
    ImageControlProcessor source;
    juce::MemoryBlock saved;
    source.getStateInformation(saved);
    const auto xml = juce::AudioProcessor::getXmlFromBinary(saved.getData(), static_cast<int>(saved.getSize()));
    ASSERT_NE(xml, nullptr);
    auto* editorState = xml->getChildByName("EditorState");
    ASSERT_NE(editorState, nullptr);
    editorState->removeAttribute(SHOW_STEREO_HISTORY_PROPERTY);
    editorState->removeAttribute(HISTORY_SECONDS_PROPERTY);
    juce::AudioProcessor::copyXmlToBinary(*xml, saved);
    ImageControlProcessor restored;
    restored.getEditorState().setProperty(SHOW_STEREO_HISTORY_PROPERTY, true, nullptr);
    restored.getEditorState().setProperty(HISTORY_SECONDS_PROPERTY, 60.0, nullptr);
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_FALSE(booleanSetting(restored.getEditorState(), SHOW_STEREO_HISTORY_PROPERTY));
    EXPECT_DOUBLE_EQ(historySpanSetting(restored.getEditorState()), DEFAULT_HISTORY_SECONDS);

    // Saved spans round trip, and values that are not a choice fall back to the default.
    juce::ValueTree state("EditorState");
    for (const double span : HISTORY_SPAN_CHOICES) {
        state.setProperty(HISTORY_SECONDS_PROPERTY, span, nullptr);
        EXPECT_DOUBLE_EQ(historySpanSetting(state), span);
    }
    for (const juce::var& invalid : {juce::var(7.0), juce::var("ten"), juce::var(-10.0), juce::var("30")}) {
        state.setProperty(HISTORY_SECONDS_PROPERTY, invalid, nullptr);
        const double expected = invalid.toString() == "30" ? 30.0 : DEFAULT_HISTORY_SECONDS;
        EXPECT_DOUBLE_EQ(historySpanSetting(state), expected) << invalid.toString();
    }
}

TEST(StereoHistoryEditor, SettingsBindVisibilityAndSpanAndTheAppearanceResetRestoresOnlyTheSpan)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    SettingsPanel settings(processor.getParameters(), processor.getHistory(), state);
    auto* show = buttonWithText(settings, "Show correlation and width history");
    auto* span = settingsControl<juce::ComboBox>(settings, HISTORY_SECONDS_PROPERTY);
    ASSERT_NE(show, nullptr);
    ASSERT_NE(span, nullptr);
    EXPECT_EQ(span->getTitle(), "History span");
    EXPECT_EQ(span->getNumItems(), static_cast<int>(HISTORY_SPAN_CHOICES.size()));
    EXPECT_EQ(span->getText(), "10 s");
    show->setToggleState(true, juce::sendNotificationSync);
    EXPECT_TRUE(booleanSetting(state, SHOW_STEREO_HISTORY_PROPERTY));
    span->setSelectedId(3, juce::sendNotificationSync);
    EXPECT_DOUBLE_EQ(historySpanSetting(state), 30.0);
    state.setProperty(HISTORY_SECONDS_PROPERTY, 60.0, nullptr);
    EXPECT_EQ(span->getText(), "60 s");
    state.setProperty(HISTORY_SECONDS_PROPERTY, 7.0, nullptr);
    EXPECT_EQ(span->getText(), "10 s");
    state.setProperty(HISTORY_SECONDS_PROPERTY, 5.0, nullptr);
    settings.resetDisplayAppearance();
    EXPECT_DOUBLE_EQ(historySpanSetting(state), DEFAULT_HISTORY_SECONDS);
    EXPECT_TRUE(booleanSetting(state, SHOW_STEREO_HISTORY_PROPERTY));
}

TEST(StereoHistoryEditor, LanesAloneKeepMeteringAndClearWhenHidden)
{
    ImageControlProcessor processor;
    processor.prepareToPlay(48'000.0, 256);
    auto& state = processor.getEditorState();
    state.setProperty(SHOW_BAND_CORRELATION_PROPERTY, false, nullptr);
    state.setProperty(SHOW_STEREO_HISTORY_PROPERTY, true, nullptr);
    {
        ImageControlEditor editor(processor);
        MeterDisplayTestAccess access(editor);
        access.disableDisplayCallbacks();
        plugin_shared::test::showOnDesktop(editor);
        editor.setVisible(true);
        access.refresh(0.0);
        renderHighBand(processor);
        EXPECT_NEAR(processor.getBandCorrelations().back(), 1.0F, 1.0e-6F);
        access.refresh(0.1);
        const auto& high = access.history().series(BAND_COUNT - 1);
        ASSERT_EQ(high.size(), 1U);
        EXPECT_NEAR(high.bucket(0).readings.at(CORRELATION_READING).last, 1.0F, 1.0e-6F);
        auto* lane = dynamic_cast<StereoHistoryLane*>(childWithTitle(editor, "High stereo history"));
        ASSERT_NE(lane, nullptr);
        EXPECT_EQ(lane->correlationText(), "+1.00");

        // Hiding the lanes clears them and, with the correlation row hidden too, stops metering.
        state.setProperty(SHOW_STEREO_HISTORY_PROPERTY, false, nullptr);
        access.refresh(0.1);
        EXPECT_EQ(access.history().series(BAND_COUNT - 1).size(), 0U);
        renderHighBand(processor);
        EXPECT_TRUE(std::isnan(processor.getBandCorrelations().back()));

        state.setProperty(SHOW_STEREO_HISTORY_PROPERTY, true, nullptr);
        access.refresh(0.1);
        renderHighBand(processor);
        access.refresh(0.1);
        EXPECT_EQ(access.history().series(BAND_COUNT - 1).size(), 1U);
        editor.setVisible(false);
        EXPECT_EQ(access.history().series(BAND_COUNT - 1).size(), 0U);
    }
    processor.releaseResources();
}
}  // namespace esgrove::image_control::test
