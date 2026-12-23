/// Tests MS Control's editor scale:
/// the layout and resize limits at every scale, the restore from the editor state and from host state,
/// and that the scale stays outside sound snapshots and local undo.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/state/ProcessingState.h"
#include "tests/EditorTestSupport.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <array>
#include <utility>

namespace esgrove::ms_control::test
{
namespace
{
/// The size that a state from before the window size was saved holds, and the width its editor opens at.
struct OlderSize final {
    /// Saved width of the controls without the scope.
    const char* controls;
    /// Saved content height.
    const char* height;
    /// Whether the scope was open.
    bool scopeShown;
    /// Width of the window, with the open scope.
    int expectedWidth;
};

/// Returns a content length at an editor scale in percent, as the editor rounds it.
int scaled(const int length, const int percent)
{
    return juce::roundToInt(length * percent / 100.0);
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
             {std::pair {EDITOR_MIN_WIDTH, EDITOR_MIN_HEIGHT}, std::pair {EDITOR_MAX_WIDTH, EDITOR_MAX_HEIGHT}})
        {
            editor.setSize(scaled(contentWidth, percent), scaled(contentHeight, percent));
            EXPECT_EQ(editor.getContent().getWidth(), contentWidth);
            EXPECT_EQ(editor.getContent().getHeight(), contentHeight);
            EXPECT_EQ(
                editor.getContent().getTransform(), juce::AffineTransform::scale(static_cast<float>(percent / 100.0))
            );
            expectTidyLayout(editor);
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
    constexpr int height {700};
    {
        MSControlEditor editor(source);
        editor.setEditorScale(150);
        editor.setSize(scaled(900, 150), scaled(height, 150));
    }
    EXPECT_EQ(static_cast<int>(source.getEditorState().getProperty(WINDOW_WIDTH_PROPERTY)), 900);
    EXPECT_EQ(static_cast<int>(source.getEditorState().getProperty(WINDOW_HEIGHT_PROPERTY)), height);
    juce::MemoryBlock saved;
    source.getStateInformation(saved);

    MSControlProcessor restored;
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_EQ(static_cast<int>(restored.getEditorState().getProperty(EDITOR_SCALE_PROPERTY)), 150);
    const MSControlEditor editor(restored);
    EXPECT_EQ(editor.editorScale(), 150);
    EXPECT_EQ(editor.getWidth(), scaled(900, 150));
    EXPECT_EQ(editor.getHeight(), scaled(height, 150));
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
        processor.getEditorState().setProperty(WINDOW_WIDTH_PROPERTY, width, nullptr);
        processor.getEditorState().setProperty(WINDOW_HEIGHT_PROPERTY, height, nullptr);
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

/// A state from before the window size was saved holds the width of the controls and the height of its band count.
/// It opens as wide as the window was, including its open scope, at the smallest height,
/// also in an editor that is already open. The next saved state holds only the window size.
TEST(EditorScale, OlderStatesOpenAtTheWidthTheyHad)
{
    for (const auto& older :
         {
             OlderSize {.controls = "800", .height = "456", .scopeShown = false, .expectedWidth = 800},
             OlderSize {.controls = "900", .height = "456", .scopeShown = true, .expectedWidth = 900 + 358 + 8},
             OlderSize {.controls = "1600", .height = "512", .scopeShown = true, .expectedWidth = 1600 + 414 + 8},
             OlderSize {.controls = "junk", .height = "-4", .scopeShown = true, .expectedWidth = 740 + 358 + 8},
             OlderSize {.controls = "99999", .height = "99999", .scopeShown = false, .expectedWidth = 1600},
         })
    {
        SCOPED_TRACE(older.controls);
        MSControlProcessor source;
        auto& state = source.getEditorState();
        state.removeProperty(WINDOW_WIDTH_PROPERTY, nullptr);
        state.removeProperty(WINDOW_HEIGHT_PROPERTY, nullptr);
        state.setProperty("editorWidth", older.controls, nullptr);
        state.setProperty("editorHeight", older.height, nullptr);
        state.setProperty(SHOW_STEREO_SCOPE_PROPERTY, older.scopeShown, nullptr);
        juce::MemoryBlock saved;
        source.getStateInformation(saved);

        MSControlProcessor restored;
        const MSControlEditor open(restored);
        restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
        EXPECT_FALSE(restored.getEditorState().hasProperty("editorWidth"));
        EXPECT_FALSE(restored.getEditorState().hasProperty("editorHeight"));
        const MSControlEditor reopened(restored);
        for (const auto* editor : {&open, &reopened}) {
            EXPECT_EQ(editor->getWidth(), older.expectedWidth);
            EXPECT_EQ(editor->getHeight(), EDITOR_MIN_HEIGHT);
        }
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

}  // namespace esgrove::ms_control::test
