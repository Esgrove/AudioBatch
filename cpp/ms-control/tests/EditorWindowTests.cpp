/// Tests how MS Control's editor uses its window:
/// the scope opens and closes inside the window at any size and scale,
/// and goes beside, below, or in the place of the cards, and the toolbar joins a wide header.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/ProcessingToolbar.h"
#include "scope/ScopeView.h"
#include "tests/EditorTestSupport.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <cstddef>
#include <utility>
#include <vector>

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
    // Beside the cards the scope grows with the window up to a square.
    editor.setSize(EDITOR_DEFAULT_WIDTH, EDITOR_DEFAULT_HEIGHT);
    EXPECT_LT(editor.getScopeView().getWidth(), editor.getScopeView().getHeight());
    editor.setSize(EDITOR_MAX_WIDTH, EDITOR_DEFAULT_HEIGHT);
    EXPECT_EQ(editor.getScopeView().getWidth(), editor.getScopeView().getHeight());
    // Closing the scope in a small editor brings the controls back.
    editor.setSize(EDITOR_MIN_WIDTH, EDITOR_MIN_HEIGHT);
    setScopeShown(processor, false);
    EXPECT_TRUE(control<juce::Component>(editor, MID_ID)->isVisible());
    EXPECT_TRUE(control<juce::Component>(editor, "crossover3")->isVisible());
}

/// The A/B and preset toolbar stands in the header after Redo from 1030 pixels, where every control has room,
/// and on its own row in a narrower window. The cards take the row it leaves.
TEST(EditorWindow, ToolbarJoinsAWideHeader)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    const auto headerControls = [&editor] {
        std::vector<juce::Rectangle<int>> controls;
        const int cardsTop = editor.getCards().front().getY();
        for (const auto* child : editor.getContent().getChildren()) {
            if (child->isVisible() && !child->getBounds().isEmpty() && child->getBottom() <= cardsTop) {
                controls.push_back(child->getBounds());
            }
        }
        return controls;
    };
    const auto* toolbar = control<juce::Component>(editor, "processing-toolbar");
    const auto* bypass = control<juce::Component>(editor, BYPASS_ID);
    ASSERT_TRUE(toolbar != nullptr && bypass != nullptr);
    int cardsTopBelow = 0;
    for (const auto& [width, inHeader] :
         {
             std::pair {EDITOR_MIN_WIDTH, false},
             std::pair {1029, false},
             std::pair {1030, true},
             std::pair {EDITOR_DEFAULT_WIDTH, true},
             std::pair {EDITOR_MAX_WIDTH, true},
         })
    {
        SCOPED_TRACE(width);
        editor.setSize(width, EDITOR_MIN_HEIGHT);
        EXPECT_EQ(toolbar->getBounds().getCentreY() == bypass->getBounds().getCentreY(), inHeader);
        EXPECT_GE(toolbar->getWidth(), plugin_shared::PROCESSING_TOOLBAR_INLINE_MIN_WIDTH);
        const auto controls = headerControls();
        EXPECT_GE(controls.size(), 10U);
        for (std::size_t first = 0; first < controls.size(); ++first) {
            EXPECT_TRUE(editor.getContent().getLocalBounds().contains(controls.at(first)));
            for (std::size_t second = first + 1; second < controls.size(); ++second) {
                EXPECT_FALSE(controls.at(first).intersects(controls.at(second))) << first << " and " << second;
            }
        }
        const int cardsTop = editor.getCards().front().getY();
        if (inHeader) {
            EXPECT_LT(cardsTop, cardsTopBelow);
        } else {
            cardsTopBelow = cardsTop;
        }
        EXPECT_EQ(editor.getCards().back().getBottom(), EDITOR_MIN_HEIGHT - editor.getCards().front().getX());
    }
}

/// A higher window hardly grows the Meters card,
/// and the correlation meter keeps its height, so its axis labels stay at its line.
TEST(EditorWindow, MetersStayCompactInAHighWindow)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    const auto* correlation = control<juce::Component>(editor, "correlation-meter");
    ASSERT_NE(correlation, nullptr);
    editor.setSize(EDITOR_MIN_WIDTH, EDITOR_MIN_HEIGHT);
    const int meterHeight = correlation->getHeight();
    const int cardHeight = editor.getCards().back().getHeight();
    editor.setSize(EDITOR_MIN_WIDTH, EDITOR_MAX_HEIGHT);
    EXPECT_EQ(correlation->getHeight(), meterHeight);
    EXPECT_LE(editor.getCards().back().getHeight(), cardHeight + 12);
    EXPECT_NEAR(correlation->getBounds().getCentreY(), editor.getCards().back().getCentreY(), 1);
}
}  // namespace esgrove::ms_control::test
