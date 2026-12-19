/// Tests the history lanes in the real editor: readouts and accessibility, the hidden default,
/// column alignment and height rules, persisted settings, and metering while only the lanes are shown.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "tests/ViewInteractionTestSupport.h"
#include "ui/BandStrip.h"
#include "ui/DisplayDisclosure.h"
#include "ui/SettingsPanel.h"
#include "ui/StereoHistory.h"
#include "ui/StereoHistoryLane.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <cmath>
#include <cstddef>
#include <limits>
#include <vector>

namespace esgrove::image_control::test
{
/// Reaches the editor's history and its display update without a display refresh or OpenGL context.
struct StereoHistoryEditorTestAccess {
    /// Selects the real editor under observation.
    explicit StereoHistoryEditorTestAccess(ImageControlEditor& observed) : editor(observed) {}

    /// Leaves component destruction to the observed editor.
    ~StereoHistoryEditorTestAccess() = default;

    StereoHistoryEditorTestAccess(const StereoHistoryEditorTestAccess&) = delete;
    StereoHistoryEditorTestAccess(StereoHistoryEditorTestAccess&&) = delete;
    StereoHistoryEditorTestAccess& operator=(const StereoHistoryEditorTestAccess&) = delete;
    StereoHistoryEditorTestAccess& operator=(StereoHistoryEditorTestAccess&&) = delete;

    /// Reads the editor-owned history the lanes draw.
    [[nodiscard]] const StereoHistory& history() const
    {
        return editor.stereoHistory;
    }

    /// Detaches graphics and VBlank, so the test drives every refresh itself.
    void disableDisplayCallbacks()
    {
        editor.openGLContext.detach();
        editor.vblankAttachment = juce::VBlankAttachment {};
    }

    /// Applies settings and feeds the meters and lanes as one display refresh does.
    void refresh(const double elapsed)
    {
        editor.applyViewSettings();
        editor.updateCorrelationDisplays(elapsed);
    }

    /// Editor under observation, which outlives this accessor.
    ImageControlEditor& editor;
};

namespace
{
/// Unavailable reading, as the processor reports silence.
constexpr float UNAVAILABLE {std::numeric_limits<float>::quiet_NaN()};
/// Band names in the order of the lanes.
constexpr std::array BAND_NAMES {"Low", "Low Mid", "High Mid", "High"};

/// Finds a component by its component id, or null when absent.
/// The hierarchy owns the result, which must be checked and used only while that hierarchy retains it.
juce::Component* childWithId(const juce::Component& parent, const juce::String& identifier)
{
    std::vector<juce::Component*> pending;
    for (auto* child : parent.getChildren()) {
        pending.push_back(child);
    }
    while (!pending.empty()) {
        auto* child = pending.back();
        pending.pop_back();
        if (child->getComponentID() == identifier) {
            return child;
        }
        for (auto* nested : child->getChildren()) {
            pending.push_back(nested);
        }
    }
    return nullptr;
}

/// Returns the strip that holds a band's Mid slider.
juce::Component* stripOf(const ImageControlEditor& editor, const std::size_t band)
{
    auto* mid = childWithTitle(editor, juce::String(BAND_NAMES.at(band)) + " Mid");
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

TEST(StereoHistoryEditor, HiddenByDefaultWithAHandleThatKeepsTheBandLayout)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    StereoHistoryEditorTestAccess access(editor);
    access.disableDisplayCallbacks();
    EXPECT_FALSE(booleanSetting(processor.getEditorState(), SHOW_STEREO_HISTORY_PROPERTY));
    auto* handle = dynamic_cast<DisplayDisclosure*>(childWithId(editor, "history-disclosure"));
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
    handle->setRevealed(false);
    EXPECT_FALSE(handle->isIndicatorVisible());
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
        StereoHistoryEditorTestAccess access(editor);
        access.disableDisplayCallbacks();
        ASSERT_EQ(editor.getHeight(), 600);
        auto* handle = dynamic_cast<DisplayDisclosure*>(childWithId(editor, "history-disclosure"));
        ASSERT_NE(handle, nullptr);
        handle->onClick();
        EXPECT_TRUE(booleanSetting(state, SHOW_STEREO_HISTORY_PROPERTY));
        EXPECT_EQ(handle->getTitle(), "Hide History");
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
        StereoHistoryEditorTestAccess access(editor);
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
    SettingsPanel settings(state);
    auto* show = buttonWithText(settings, "Show correlation and width history");
    auto* span = dynamic_cast<juce::ComboBox*>(childWithId(settings, HISTORY_SECONDS_PROPERTY));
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
        StereoHistoryEditorTestAccess access(editor);
        access.disableDisplayCallbacks();
        editor.addToDesktop(0);
        editor.setVisible(true);
        access.refresh(0.0);
        renderHighBand(processor);
        EXPECT_NEAR(processor.getBandCorrelations().back(), 1.0F, 1.0e-6F);
        access.refresh(0.1);
        const auto& high = access.history().series(BAND_COUNT - 1);
        ASSERT_EQ(high.size(), 1U);
        EXPECT_NEAR(high.bucket(0).correlationLast, 1.0F, 1.0e-6F);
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
