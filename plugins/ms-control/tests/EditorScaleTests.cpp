/// Tests MS Control's editor scale:
/// the layout and resize limits at every scale, the restore from the editor state and from host state,
/// the Settings menu, and that the scale stays outside sound snapshots and local undo.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "shared/state/ParameterHistory.h"
#include "shared/state/ProcessingState.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <array>
#include <cstddef>
#include <utility>
#include <vector>

namespace esgrove::ms_control::test
{
namespace
{
/// Returns a content length at an editor scale in percent, as the editor rounds it.
int scaled(const int length, const int percent)
{
    return juce::roundToInt(length * percent / 100.0);
}

/// Expects every visible content child to lie within the content and no two of them to overlap.
void expectTidyContent(const juce::Component& content)
{
    std::vector<juce::Component*> visible;
    for (auto* child : content.getChildren()) {
        if (child->isVisible() && !child->getBounds().isEmpty()) {
            visible.push_back(child);
        }
    }
    for (std::size_t first = 0; first < visible.size(); ++first) {
        EXPECT_TRUE(content.getLocalBounds().contains(visible[first]->getBounds())) << visible[first]->getComponentID();
        for (std::size_t second = first + 1; second < visible.size(); ++second) {
            EXPECT_FALSE(visible[first]->getBounds().intersects(visible[second]->getBounds()))
                << visible[first]->getComponentID() << " overlaps " << visible[second]->getComponentID();
        }
    }
}
}  // namespace

/// At every scale, the resize limits are the content limits times the scale,
/// and the content keeps its logical size and a tidy layout at the minimum and maximum sizes.
TEST(EditorScale, LayoutFitsAtTheLimitsOfEveryScale)
{
    MSControlProcessor processor;
    processor.getParameters().getParameter(BAND_COUNT_ID)->setValueNotifyingHost(1.0F);
    MSControlEditor editor(processor);
    editor.refresh();
    for (const int percent : EDITOR_SCALES) {
        SCOPED_TRACE(percent);
        editor.setEditorScale(percent);
        EXPECT_EQ(editor.editorScale(), percent);
        const auto* constrainer = editor.getConstrainer();
        ASSERT_NE(constrainer, nullptr);
        EXPECT_EQ(constrainer->getMinimumWidth(), scaled(EDITOR_MIN_WIDTH, percent));
        EXPECT_EQ(constrainer->getMinimumHeight(), scaled(EDITOR_MIN_HEIGHT, percent));
        EXPECT_EQ(constrainer->getMaximumWidth(), scaled(EDITOR_MAX_WIDTH, percent));
        EXPECT_EQ(constrainer->getMaximumHeight(), scaled(EDITOR_MAX_HEIGHT, percent));
        for (const auto& [contentWidth, contentHeight] :
             std::vector<std::pair<int, int>> {
                 {EDITOR_MIN_WIDTH, EDITOR_MIN_HEIGHT},
                 {EDITOR_MAX_WIDTH, EDITOR_MAX_HEIGHT},
             })
        {
            editor.setSize(scaled(contentWidth, percent), scaled(contentHeight, percent));
            EXPECT_EQ(editor.getContent().getWidth(), contentWidth);
            EXPECT_EQ(editor.getContent().getHeight(), contentHeight);
            EXPECT_EQ(
                editor.getContent().getTransform(), juce::AffineTransform::scale(static_cast<float>(percent / 100.0))
            );
            expectTidyContent(editor.getContent());
        }
    }
}

/// Changing the scale keeps the content size, stores the scale in the editor state,
/// and leaves the sound and the local history untouched.
TEST(EditorScale, ScaleKeepsContentSizeOutsideSoundAndHistory)
{
    MSControlProcessor processor;
    const auto sound = processor.getSoundSnapshot();
    MSControlEditor editor(processor);
    EXPECT_EQ(editor.editorScale(), DEFAULT_EDITOR_SCALE);
    EXPECT_EQ(editor.getWidth(), EDITOR_DEFAULT_WIDTH);
    EXPECT_EQ(editor.getHeight(), EDITOR_DEFAULT_HEIGHT);
    editor.setEditorScale(200);
    EXPECT_EQ(editor.getWidth(), 2 * EDITOR_DEFAULT_WIDTH);
    EXPECT_EQ(editor.getHeight(), 2 * EDITOR_DEFAULT_HEIGHT);
    EXPECT_EQ(editor.getContent().getWidth(), EDITOR_DEFAULT_WIDTH);
    EXPECT_EQ(static_cast<int>(processor.getEditorState().getProperty(EDITOR_SCALE_PROPERTY)), 200);
    EXPECT_FALSE(processor.getHistory().canUndo());
    EXPECT_TRUE(plugin_shared::sameProcessingState(sound, processor.getSoundSnapshot()));
    editor.setEditorScale(130);
    EXPECT_EQ(editor.editorScale(), DEFAULT_EDITOR_SCALE);
}

/// A new editor opens at the scale and size of the editor state,
/// including after the host restores a saved state into a new instance.
TEST(EditorScale, EditorRestoresScaleAndSizeFromState)
{
    MSControlProcessor source;
    {
        MSControlEditor editor(source);
        editor.setEditorScale(150);
        editor.setSize(scaled(900, 150), scaled(400, 150));
    }
    EXPECT_EQ(static_cast<int>(source.getEditorState().getProperty(EDITOR_WIDTH_PROPERTY)), 900);
    EXPECT_EQ(static_cast<int>(source.getEditorState().getProperty(EDITOR_HEIGHT_PROPERTY)), 400);
    juce::MemoryBlock saved;
    source.getStateInformation(saved);

    MSControlProcessor restored;
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_EQ(static_cast<int>(restored.getEditorState().getProperty(EDITOR_SCALE_PROPERTY)), 150);
    const MSControlEditor editor(restored);
    EXPECT_EQ(editor.editorScale(), 150);
    EXPECT_EQ(editor.getWidth(), scaled(900, 150));
    EXPECT_EQ(editor.getHeight(), scaled(400, 150));
}

/// A saved content size below the minimum,
/// a zero or negative size from a corrupt state, and an oversized one all open within the resize limits.
TEST(EditorScale, SavedSizesOpenWithinTheResizeLimits)
{
    constexpr std::array savedSizes {
        std::pair {900, 200},
        std::pair {0, 0},
        std::pair {-100, -300},
        std::pair {9000, 9000},
    };
    for (const auto& [width, height] : savedSizes) {
        MSControlProcessor processor;
        processor.getEditorState().setProperty(EDITOR_WIDTH_PROPERTY, width, nullptr);
        processor.getEditorState().setProperty(EDITOR_HEIGHT_PROPERTY, height, nullptr);
        MSControlEditor editor(processor);
        const auto* constrainer = editor.getConstrainer();
        ASSERT_NE(constrainer, nullptr);
        EXPECT_EQ(editor.getWidth(), std::clamp(width, EDITOR_MIN_WIDTH, EDITOR_MAX_WIDTH)) << width;
        EXPECT_EQ(editor.getHeight(), std::clamp(height, EDITOR_MIN_HEIGHT, EDITOR_MAX_HEIGHT)) << height;
        EXPECT_GE(editor.getHeight(), constrainer->getMinimumHeight());
        EXPECT_LE(editor.getHeight(), constrainer->getMaximumHeight());
        EXPECT_GE(editor.getWidth(), constrainer->getMinimumWidth());
        EXPECT_LE(editor.getWidth(), constrainer->getMaximumWidth());
    }
}
/// An open editor follows a host restore of another scale.
TEST(EditorScale, OpenEditorFollowsRestoredScale)
{
    MSControlProcessor source;
    source.getEditorState().setProperty(EDITOR_SCALE_PROPERTY, 125, nullptr);
    juce::MemoryBlock saved;
    source.getStateInformation(saved);
    MSControlProcessor processor;
    const MSControlEditor editor(processor);
    processor.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    static_cast<void>(processor.getEditorState());
    EXPECT_EQ(editor.editorScale(), 125);
    EXPECT_EQ(editor.getWidth(), scaled(EDITOR_DEFAULT_WIDTH, 125));
}

/// The Settings menu offers every scale and both themes, and ticks the current scale and theme.
TEST(EditorScale, SettingsMenuTicksTheCurrentScaleAndTheme)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    editor.setEditorScale(150);
    const auto menu = editor.settingsMenu();
    std::vector<juce::String> items;
    std::vector<juce::String> ticked;
    for (juce::PopupMenu::MenuItemIterator iterator(menu); iterator.next();) {
        const auto& item = iterator.getItem();
        if (item.itemID > 0) {
            items.push_back(item.text);
            if (item.isTicked) {
                ticked.push_back(item.text);
            }
        }
    }
    EXPECT_EQ(items, (std::vector<juce::String> {"100%", "125%", "150%", "200%", "Dark", "Light"}));
    EXPECT_EQ(ticked, (std::vector<juce::String> {"150%", "Dark"}));
}
}  // namespace esgrove::ms_control::test
