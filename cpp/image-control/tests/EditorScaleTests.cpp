/// Tests ImageControl's editor scale:
/// the layout and resize limits at every scale, the compact height lock, the divider drag in content pixels,
/// the restore from the editor state and from host state, the Settings choice,
/// the desktop overlay scale, and that the scale stays outside sound snapshots and local undo.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/ui/DesktopOverlay.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "ProcessingState.h"
#include "tests/ControlLayoutTestSupport.h"
#include "tests/MeterDisplayTestSupport.h"
#include "ui/BandStrip.h"
#include "ui/SettingsPanel.h"
#include "ui/SplitDivider.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <array>
#include <cstddef>
#include <utility>
#include <vector>

namespace esgrove::image_control::test
{
namespace
{
/// Smallest content width with the full-band panel collapsed to its rail, in logical pixels.
constexpr int MIN_CONTENT_WIDTH {760};
/// Smallest content height with the history lanes hidden, in logical pixels.
constexpr int MIN_CONTENT_HEIGHT {600};
/// Largest content width and height, in logical pixels.
constexpr int MAX_CONTENT_LENGTH {4096};
/// Content size of a new editor, in logical pixels.
constexpr int DEFAULT_CONTENT_WIDTH {1000};
constexpr int DEFAULT_CONTENT_HEIGHT {764};

/// Returns a content length at an editor scale in percent, as the editor rounds it.
int scaled(const int length, const int percent)
{
    return juce::roundToInt(length * percent / 100.0);
}

/// Expects every visible content child to lie within the content.
void expectContentFits(const juce::Component& content)
{
    for (const auto* child : content.getChildren()) {
        if (child->isVisible() && !child->getBounds().isEmpty()) {
            EXPECT_TRUE(content.getLocalBounds().contains(child->getBounds())) << child->getComponentID();
        }
    }
}
}  // namespace

/// At every scale, the resize limits are the content limits times the scale,
/// and the content keeps its logical size, its transform, and a fitting layout at the minimum and maximum sizes.
TEST(EditorScale, LayoutFitsAtTheLimitsOfEveryScale)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    for (const int percent : EDITOR_SCALES) {
        SCOPED_TRACE(percent);
        editor.setEditorScale(percent);
        EXPECT_EQ(editor.editorScale(), percent);
        const auto* constrainer = editor.getConstrainer();
        ASSERT_NE(constrainer, nullptr);
        EXPECT_EQ(constrainer->getMinimumWidth(), scaled(MIN_CONTENT_WIDTH, percent));
        EXPECT_EQ(constrainer->getMinimumHeight(), scaled(MIN_CONTENT_HEIGHT, percent));
        EXPECT_EQ(constrainer->getMaximumWidth(), scaled(MAX_CONTENT_LENGTH, percent));
        EXPECT_EQ(constrainer->getMaximumHeight(), scaled(MAX_CONTENT_LENGTH, percent));
        for (const auto& [contentWidth, contentHeight] :
             std::vector<std::pair<int, int>> {
                 {MIN_CONTENT_WIDTH, MIN_CONTENT_HEIGHT},
                 {MAX_CONTENT_LENGTH, MAX_CONTENT_LENGTH},
             })
        {
            editor.setSize(scaled(contentWidth, percent), scaled(contentHeight, percent));
            EXPECT_EQ(editor.getContent().getWidth(), contentWidth);
            EXPECT_EQ(editor.getContent().getHeight(), contentHeight);
            EXPECT_EQ(
                editor.getContent().getTransform(), juce::AffineTransform::scale(static_cast<float>(percent / 100.0))
            );
            EXPECT_EQ(static_cast<int>(processor.getEditorState().getProperty(EDITOR_WIDTH_PROPERTY)), contentWidth);
            EXPECT_EQ(static_cast<int>(processor.getEditorState().getProperty(EDITOR_HEIGHT_PROPERTY)), contentHeight);
            expectContentFits(editor.getContent());
        }
    }
}

/// Changing the scale keeps the content size, stores the scale in the editor state,
/// and leaves the sound and the local history untouched.
TEST(EditorScale, ScaleKeepsContentSizeOutsideSoundAndHistory)
{
    ImageControlProcessor processor;
    const auto sound = processor.getSoundSnapshot();
    ImageControlEditor editor(processor);
    EXPECT_EQ(editor.editorScale(), DEFAULT_EDITOR_SCALE);
    EXPECT_EQ(editor.getWidth(), DEFAULT_CONTENT_WIDTH);
    EXPECT_EQ(editor.getHeight(), DEFAULT_CONTENT_HEIGHT);
    editor.setEditorScale(200);
    EXPECT_EQ(editor.getWidth(), 2 * DEFAULT_CONTENT_WIDTH);
    EXPECT_EQ(editor.getHeight(), 2 * DEFAULT_CONTENT_HEIGHT);
    EXPECT_EQ(editor.getContent().getWidth(), DEFAULT_CONTENT_WIDTH);
    EXPECT_EQ(editor.getContent().getHeight(), DEFAULT_CONTENT_HEIGHT);
    EXPECT_EQ(static_cast<int>(processor.getEditorState().getProperty(EDITOR_SCALE_PROPERTY)), 200);
    EXPECT_EQ(static_cast<int>(processor.getEditorState().getProperty(EDITOR_WIDTH_PROPERTY)), DEFAULT_CONTENT_WIDTH);
    EXPECT_FALSE(processor.getHistory().canUndo());
    EXPECT_TRUE(sameProcessingState(sound, processor.getSoundSnapshot()));
    editor.setEditorScale(130);
    EXPECT_EQ(editor.editorScale(), DEFAULT_EDITOR_SCALE);
    EXPECT_EQ(editor.getWidth(), DEFAULT_CONTENT_WIDTH);
}

/// A hidden spectrogram locks the height to the compact content height times the scale,
/// and a scale change keeps that lock and the saved expanded height.
TEST(EditorScale, CompactHeightLockFollowsTheScale)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    state.setProperty(HIDE_SPECTROGRAM_PROPERTY, true, nullptr);
    access.refresh(0.0);
    const int compactHeight = editor.getContent().getHeight();
    ASSERT_LT(compactHeight, DEFAULT_CONTENT_HEIGHT);
    for (const int percent : EDITOR_SCALES) {
        SCOPED_TRACE(percent);
        editor.setEditorScale(percent);
        const auto* constrainer = editor.getConstrainer();
        ASSERT_NE(constrainer, nullptr);
        EXPECT_EQ(constrainer->getMinimumHeight(), scaled(compactHeight, percent));
        EXPECT_EQ(constrainer->getMaximumHeight(), scaled(compactHeight, percent));
        EXPECT_EQ(editor.getHeight(), scaled(compactHeight, percent));
        EXPECT_EQ(editor.getContent().getHeight(), compactHeight);
        expectContentFits(editor.getContent());
    }
    editor.setEditorScale(150);
    state.setProperty(HIDE_SPECTROGRAM_PROPERTY, false, nullptr);
    access.refresh(0.0);
    EXPECT_EQ(editor.getHeight(), scaled(DEFAULT_CONTENT_HEIGHT, 150));
    EXPECT_EQ(static_cast<int>(state.getProperty(EDITOR_HEIGHT_PROPERTY)), DEFAULT_CONTENT_HEIGHT);
}

/// Dragging the divider moves the band strips by the screen movement in content pixels,
/// so the strips follow the pointer at every scale.
TEST(EditorScale, DividerDragMovesInContentPixels)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    editor.setEditorScale(200);
    auto* divider = childOfType<SplitDivider>(editor);
    auto* strip = childOfType<BandStrip>(editor);
    ASSERT_NE(divider, nullptr);
    ASSERT_NE(strip, nullptr);
    const int before = strip->getHeight();
    const auto start = divider->localPointToGlobal(juce::Point<int> {5, 5});
    const auto end = start.translated(0, -40);
    divider->mouseDown(mouseAtScreen(*divider, start, start));
    divider->mouseDrag(mouseAtScreen(*divider, end, start));
    divider->mouseUp(mouseAtScreen(*divider, end, start));
    EXPECT_EQ(strip->getHeight(), before + 20);
    EXPECT_EQ(static_cast<int>(processor.getEditorState().getProperty(BAND_SECTION_HEIGHT_PROPERTY)), before + 20);
}

/// A new editor opens at the scale and content size of the editor state,
/// including after the host restores a saved state into a new instance.
TEST(EditorScale, EditorRestoresScaleAndSizeFromState)
{
    ImageControlProcessor source;
    {
        ImageControlEditor editor(source);
        editor.setEditorScale(150);
        editor.setSize(scaled(900, 150), scaled(700, 150));
    }
    EXPECT_EQ(static_cast<int>(source.getEditorState().getProperty(EDITOR_WIDTH_PROPERTY)), 900);
    EXPECT_EQ(static_cast<int>(source.getEditorState().getProperty(EDITOR_HEIGHT_PROPERTY)), 700);
    juce::MemoryBlock saved;
    source.getStateInformation(saved);

    ImageControlProcessor restored;
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_EQ(static_cast<int>(restored.getEditorState().getProperty(EDITOR_SCALE_PROPERTY)), 150);
    const ImageControlEditor editor(restored);
    EXPECT_EQ(editor.editorScale(), 150);
    EXPECT_EQ(editor.getWidth(), scaled(900, 150));
    EXPECT_EQ(editor.getHeight(), scaled(700, 150));
}

/// A saved content size below the minimum, such as the earlier 560 pixel minimum height,
/// a zero or negative size from a corrupt state, and an oversized one all open within the resize limits.
TEST(EditorScale, SavedSizesOpenWithinTheResizeLimits)
{
    constexpr std::array savedSizes {
        std::pair {DEFAULT_CONTENT_WIDTH, 560},
        std::pair {0, 0},
        std::pair {-100, -300},
        std::pair {9000, 9000},
    };
    for (const auto& [width, height] : savedSizes) {
        ImageControlProcessor processor;
        processor.getEditorState().setProperty(EDITOR_WIDTH_PROPERTY, width, nullptr);
        processor.getEditorState().setProperty(EDITOR_HEIGHT_PROPERTY, height, nullptr);
        ImageControlEditor editor(processor);
        const auto* constrainer = editor.getConstrainer();
        ASSERT_NE(constrainer, nullptr);
        EXPECT_EQ(editor.getWidth(), std::clamp(width, MIN_CONTENT_WIDTH, MAX_CONTENT_LENGTH)) << width;
        EXPECT_EQ(editor.getHeight(), std::clamp(height, MIN_CONTENT_HEIGHT, MAX_CONTENT_LENGTH)) << height;
        EXPECT_GE(editor.getHeight(), constrainer->getMinimumHeight());
        EXPECT_LE(editor.getHeight(), constrainer->getMaximumHeight());
        EXPECT_GE(editor.getWidth(), constrainer->getMinimumWidth());
        EXPECT_LE(editor.getWidth(), constrainer->getMaximumWidth());
    }
}
/// An open editor follows a host restore of another scale at its next refresh, keeping its content size.
TEST(EditorScale, OpenEditorFollowsRestoredScale)
{
    ImageControlProcessor source;
    source.getEditorState().setProperty(EDITOR_SCALE_PROPERTY, 125, nullptr);
    juce::MemoryBlock saved;
    source.getStateInformation(saved);
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    processor.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    access.refresh(0.0);
    EXPECT_EQ(editor.editorScale(), 125);
    EXPECT_EQ(editor.getWidth(), scaled(DEFAULT_CONTENT_WIDTH, 125));
    EXPECT_EQ(editor.getContent().getWidth(), DEFAULT_CONTENT_WIDTH);
}

/// The Settings choice offers every scale, selects the current one, and sets the scale the editor applies.
TEST(EditorScale, SettingsChoiceSelectsAndSetsTheScale)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    const SettingsPanel panel(processor.getParameters(), processor.getHistory(), state);
    auto* choice = settingsControl<plugin_shared::RadioChoice>(panel, EDITOR_SCALE_PROPERTY);
    ASSERT_NE(choice, nullptr);
    ASSERT_EQ(choice->optionCount(), EDITOR_SCALES.size());
    for (std::size_t index = 0; index < EDITOR_SCALES.size(); ++index) {
        EXPECT_EQ(choice->option(index).getButtonText(), juce::String(EDITOR_SCALES.at(index)) + "%");
    }
    EXPECT_TRUE(choice->option(0).getToggleState());
    choice->setSelectedIndex(2, juce::sendNotificationSync);
    EXPECT_EQ(static_cast<int>(state.getProperty(EDITOR_SCALE_PROPERTY)), 150);
    access.refresh(0.0);
    EXPECT_EQ(editor.editorScale(), 150);
    editor.setEditorScale(200);
    EXPECT_TRUE(choice->option(3).getToggleState());
}

/// A desktop overlay over the content draws at the editor scale, so the Settings callout and tooltips match it.
TEST(EditorScale, DesktopOverlaysMatchTheContentScale)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    const juce::Component window;
    const float unscaled = plugin_shared::desktopScaleMatching(window, editor.getContent());
    editor.setEditorScale(150);
    EXPECT_FLOAT_EQ(plugin_shared::desktopScaleMatching(window, editor.getContent()), unscaled * 1.5F);
}
}  // namespace esgrove::image_control::test
