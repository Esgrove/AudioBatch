/// Tests how MS Control's editor uses its window:
/// the scope opens and closes inside the window at any size and scale,
/// and goes beside, below, or in the place of the cards.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/ui/EditorScale.h"
#include "scope/ScopeView.h"
#include "tests/EditorTestSupport.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <utility>

namespace esgrove::ms_control::test
{
namespace
{
/// Window sizes with the open scope in the place of the cards, beside them, and below them.
constexpr std::array WINDOW_SIZES {
    std::pair {800, 540},
    std::pair {EDITOR_DEFAULT_WIDTH, 540},
    std::pair {800, 900},
};

/// Expects the controls and the plot of the open scope to lie inside its card without touching each other.
void expectTidyScope(MSControlEditor& editor)
{
    const auto& scope = editor.getScopeView();
    const auto& children = scope.getChildren();
    for (int first = 0; first < children.size(); ++first) {
        EXPECT_FALSE(children[first]->getBounds().isEmpty());
        EXPECT_TRUE(scope.getLocalBounds().contains(children[first]->getBounds()));
        for (int second = first + 1; second < children.size(); ++second) {
            EXPECT_FALSE(children[first]->getBounds().intersects(children[second]->getBounds()));
        }
    }
}
}  // namespace

/// Opening and closing the scope never changes the size of the window, its limits, or the saved size,
/// for every scale, also for a pixel size between two logical ones.
TEST(EditorWindow, OpeningAndClosingKeepTheWindowSize)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    const auto saved = [&processor] {
        const auto size = windowSizeSetting(processor.getEditorState());
        return std::pair {size.width, size.height};
    };
    for (const int percent : EDITOR_SCALES) {
        editor.setEditorScale(percent);
        for (const auto& [contentWidth, contentHeight] : WINDOW_SIZES) {
            for (const int offset : {0, 1, 2, 3}) {
                SCOPED_TRACE(juce::String(percent) + "%, " + juce::String(contentWidth) + "+" + juce::String(offset));
                editor.setSize(
                    plugin_shared::scaledEditorLength(contentWidth, percent) + offset,
                    plugin_shared::scaledEditorLength(contentHeight, percent) + offset
                );
                const auto bounds = editor.getBounds();
                const auto size = saved();
                const int minimumWidth = editor.getConstrainer()->getMinimumWidth();
                for (const bool shown : {true, false}) {
                    setScopeShown(processor, shown);
                    EXPECT_EQ(editor.getScopeView().isVisible(), shown);
                    EXPECT_EQ(editor.getBounds(), bounds);
                    EXPECT_EQ(saved(), size);
                    EXPECT_EQ(editor.getConstrainer()->getMinimumWidth(), minimumWidth);
                }
            }
        }
    }
}

/// The scope goes beside the cards in a wide editor, below them in a high one,
/// and in the place of all cards but the meters in a small one, for every band count.
/// Where it fits beside and below, it goes where it is larger.
TEST(EditorWindow, ScopePlacementFollowsTheWindow)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    MSControlEditor editor(processor);
    const auto expectPlacement = [&editor](const int width, const int height, const ScopePlacement placement) {
        SCOPED_TRACE(juce::String(width) + "x" + juce::String(height));
        editor.setSize(width, height);
        const auto scope = editor.getScopeView().getBounds();
        const auto cards = editor.getCards();
        EXPECT_EQ(cards.front().isEmpty(), placement == ScopePlacement::inPlace);
        EXPECT_EQ(cards[MAIN_CARD_COUNT].isEmpty(), placement == ScopePlacement::inPlace);
        EXPECT_FALSE(cards.back().isEmpty());
        if (placement == ScopePlacement::beside) {
            EXPECT_EQ(scope.getX(), cards.back().getRight() + SCOPE_GAP);
            EXPECT_EQ(scope.getY(), cards.front().getY());
            EXPECT_EQ(scope.getBottom(), cards.back().getBottom());
        } else if (placement == ScopePlacement::below) {
            EXPECT_EQ(scope.getY(), cards.back().getBottom() + SCOPE_GAP);
            EXPECT_EQ(scope.getWidth(), cards.back().getWidth());
        } else {
            EXPECT_EQ(scope.getBottom(), cards.back().getY() - SCOPE_GAP);
            EXPECT_EQ(scope.getWidth(), cards.back().getWidth());
        }
        expectTidyLayout(editor);
        expectTidyScope(editor);
        for (const auto* controlId : {MID_ID, SWAP_ID, OUTPUT_GAIN_ID, BAND_COUNT_ID, "band1_mid", "crossover1"}) {
            EXPECT_EQ(control<juce::Component>(editor, controlId)->isVisible(), placement != ScopePlacement::inPlace)
                << controlId;
        }
        EXPECT_TRUE(control<juce::Component>(editor, "mid-meter")->isVisible());
    };
    for (const int bands : {2, 3, 4}) {
        SCOPED_TRACE(bands);
        setPlainValue(processor, BAND_COUNT_ID, static_cast<float>(bands - 2));
        editor.refresh();
        expectPlacement(EDITOR_MIN_WIDTH, EDITOR_MIN_HEIGHT, ScopePlacement::inPlace);
        expectPlacement(EDITOR_DEFAULT_WIDTH, EDITOR_DEFAULT_HEIGHT, ScopePlacement::beside);
        expectPlacement(EDITOR_MAX_WIDTH, EDITOR_MIN_HEIGHT, ScopePlacement::beside);
        expectPlacement(EDITOR_MIN_WIDTH, EDITOR_MAX_HEIGHT, ScopePlacement::below);
        expectPlacement(EDITOR_DEFAULT_WIDTH, EDITOR_MAX_HEIGHT, ScopePlacement::below);
        expectPlacement(EDITOR_MAX_WIDTH, EDITOR_MAX_HEIGHT, ScopePlacement::beside);
    }
    // At the default height the scope beside the cards is about as wide as high.
    editor.setSize(EDITOR_DEFAULT_WIDTH, EDITOR_DEFAULT_HEIGHT);
    EXPECT_NEAR(editor.getScopeView().getWidth(), editor.getScopeView().getHeight(), 60);
    // Closing the scope in a small editor brings the controls back.
    editor.setSize(EDITOR_MIN_WIDTH, EDITOR_MIN_HEIGHT);
    setScopeShown(processor, false);
    EXPECT_TRUE(control<juce::Component>(editor, MID_ID)->isVisible());
    EXPECT_TRUE(control<juce::Component>(editor, "crossover3")->isVisible());
}
}  // namespace esgrove::ms_control::test
