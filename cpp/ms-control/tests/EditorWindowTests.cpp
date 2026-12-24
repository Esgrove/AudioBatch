/// Tests how MS Control's editor uses its window:
/// the scope opens and closes inside the window at any size and scale,
/// and goes beside, below, or in the place of the cards, and the toolbar joins a wide header.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/ProcessingToolbar.h"
#include "scope/ScopeSettings.h"
#include "scope/ScopeView.h"
#include "tests/EditorTestSupport.h"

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
        if (!children[first]->isVisible()) {
            continue;
        }
        EXPECT_FALSE(children[first]->getBounds().isEmpty());
        EXPECT_TRUE(scope.getLocalBounds().contains(children[first]->getBounds()));
        for (int second = first + 1; second < children.size(); ++second) {
            EXPECT_FALSE(
                children[second]->isVisible() && children[first]->getBounds().intersects(children[second]->getBounds())
            );
        }
    }
}

/// Returns on how many lines the sliders of a band stand,
/// and expects them in reading order and no narrower than on one line.
int bandSliderLines(MSControlEditor& editor, const int band, const int bands)
{
    std::vector<juce::Rectangle<int>> sliders;
    for (const auto* name : {"_mid", "_side", "_width"}) {
        sliders.push_back(control<juce::Component>(editor, "band" + juce::String(band) + name)->getBounds());
    }
    if (band < bands) {
        const auto* crossover = control<juce::Component>(editor, "crossover" + juce::String(band));
        EXPECT_TRUE(crossover->isVisible());
        sliders.push_back(crossover->getBounds());
    }
    // The channel switches follow Solo: a four-unit gap, three square buttons and two two-unit gaps.
    constexpr int channelSpace {4 + 3 * 20 + 2 * 2};
    const int oneLineWidth = (editor.getCards()[MAIN_CARD_COUNT].getWidth() - 24 - 92 - channelSpace - 36) / 4;

    for (std::size_t slider = 0; slider < sliders.size(); ++slider) {
        EXPECT_GE(sliders.at(slider).getWidth(), oneLineWidth);
        if (slider > 0) {
            const auto& before = sliders.at(slider - 1);
            const auto& after = sliders.at(slider);
            EXPECT_TRUE(
                after.getY() > before.getY() || (after.getY() == before.getY() && after.getX() > before.getX())
            );
        }
    }
    if (sliders.at(0).getY() == sliders.at(2).getY()) {
        return 1;
    }
    return sliders.at(0).getY() == sliders.at(1).getY() ? 2 : 4;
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
        if (placement == ScopePlacement::right) {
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
        expectPlacement(EDITOR_DEFAULT_WIDTH, EDITOR_DEFAULT_HEIGHT, ScopePlacement::right);
        expectPlacement(EDITOR_MAX_WIDTH, EDITOR_MIN_HEIGHT, ScopePlacement::right);
        expectPlacement(EDITOR_MIN_WIDTH, EDITOR_MAX_HEIGHT, ScopePlacement::below);
        expectPlacement(EDITOR_DEFAULT_WIDTH, EDITOR_MAX_HEIGHT, ScopePlacement::below);
        expectPlacement(EDITOR_MAX_WIDTH, EDITOR_MAX_HEIGHT, ScopePlacement::right);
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

/// The sliders of the bands stand on one line in a low window, on two in a higher one,
/// and each on a line of its own in a high one, in the order that the keyboard follows.
/// More height never gives fewer lines, every band has the same, and no slider is narrower than on one line.
TEST(EditorWindow, BandSlidersTakeMoreLinesInAHigherWindow)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    for (const auto& [bands, lowest] : {std::pair {2, 2}, std::pair {3, 1}, std::pair {4, 1}}) {
        setPlainValue(processor, BAND_COUNT_ID, static_cast<float>(bands - 2));
        editor.refresh();
        for (const int width : {EDITOR_MIN_WIDTH, EDITOR_DEFAULT_WIDTH, EDITOR_MAX_WIDTH}) {
            int previous = lowest;
            for (int height = EDITOR_MIN_HEIGHT; height <= EDITOR_MAX_HEIGHT; height += 16) {
                SCOPED_TRACE(juce::String(bands) + " bands, " + juce::String(width) + "x" + juce::String(height));
                editor.setSize(width, height);
                expectTidyLayout(editor);
                std::vector<int> lines;
                for (int band = 1; band <= bands; ++band) {
                    lines.push_back(bandSliderLines(editor, band, bands));
                }
                EXPECT_EQ(std::ranges::count(lines, lines.front()), bands);
                EXPECT_GE(lines.front(), previous);
                if (height == EDITOR_MIN_HEIGHT) {
                    EXPECT_EQ(lines.front(), lowest);
                }
                previous = lines.front();
            }
            EXPECT_EQ(previous, 4);
        }
    }
}

/// A chosen side holds at every window size: the scope is there or in the place of the control cards, never elsewhere.
/// It takes the side as soon as there is room, grows without a jump, and nothing overlaps or leaves the area.
TEST(EditorWindow, AChosenSideHoldsAtEverySize)
{
    constexpr int cardsHeight {414};
    constexpr int cardsWidth {640};
    constexpr int metersHeight {72};
    for (const auto& [choice, side] :
         {
             std::pair {ScopePlacementChoice::right, ScopePlacement::right},
             std::pair {ScopePlacementChoice::left, ScopePlacement::left},
             std::pair {ScopePlacementChoice::below, ScopePlacement::below},
             std::pair {ScopePlacementChoice::above, ScopePlacement::above},
         })
    {
        const bool beside = side == ScopePlacement::right || side == ScopePlacement::left;
        for (int width = 720; width <= 2020; width += 4) {
            for (int height = cardsHeight; height <= 1140; height += 6) {
                SCOPED_TRACE(
                    juce::String(static_cast<int>(side)) + " " + juce::String(width) + "x" + juce::String(height)
                );
                const juce::Rectangle<int> area {10, 88, width, height};
                const auto [cards, scope, placement] = editorSections(area, {.placement = choice, .shown = true});
                const int room = beside ? width - cardsWidth - SCOPE_GAP - 210 : height - cardsHeight - SCOPE_GAP - 160;
                ASSERT_EQ(placement, room >= 0 ? side : ScopePlacement::inPlace);
                ASSERT_TRUE(area.contains(cards) && area.contains(scope));
                ASSERT_FALSE(cards.expanded(SCOPE_GAP - 1).intersects(scope));
                if (placement == ScopePlacement::inPlace) {
                    ASSERT_EQ(cards.getHeight(), metersHeight);
                    ASSERT_EQ(scope.getBottom(), cards.getY() - SCOPE_GAP);
                } else {
                    ASSERT_GE(cards.getWidth(), cardsWidth);
                    ASSERT_GE(cards.getHeight(), cardsHeight);
                    ASSERT_GE(scope.getWidth(), 210);
                    ASSERT_GE(scope.getHeight(), 160);
                    ASSERT_EQ(scope.getX() > cards.getX(), side == ScopePlacement::right);
                    ASSERT_EQ(scope.getX() < cards.getX(), side == ScopePlacement::left);
                    ASSERT_EQ(scope.getY() > cards.getY(), side == ScopePlacement::below);
                    ASSERT_EQ(scope.getY() < cards.getY(), side == ScopePlacement::above);
                }
            }
        }
    }
}

/// The setting moves the open scope at once, keeps the size of the window, and lays its controls out at every side.
/// A scope too narrow for the Colours and Rendering buttons leaves them out.
TEST(EditorWindow, TheScopeMovesToTheChosenSide)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    MSControlEditor editor(processor);
    auto& state = processor.getEditorState();
    setPlainValue(processor, BAND_COUNT_ID, 2.0F);
    editor.refresh();
    for (const auto& [width, height] :
         {
             std::pair {878, 680},
             std::pair {EDITOR_DEFAULT_WIDTH, 760},
             std::pair {EDITOR_MAX_WIDTH, EDITOR_MAX_HEIGHT},
         })
    {
        editor.setSize(width, height);
        std::vector<juce::Rectangle<int>> places;
        for (const auto* placement : {"right", "left", "below", "above"}) {
            SCOPED_TRACE(juce::String(width) + " " + placement);
            state.setProperty(SCOPE_PLACEMENT_PROPERTY, placement, nullptr);
            const auto& scope = editor.getScopeView();
            EXPECT_EQ(editor.getWidth(), width);
            EXPECT_EQ(std::ranges::find(places, scope.getBounds()), places.end());
            places.push_back(scope.getBounds());
            EXPECT_TRUE(control<juce::Component>(editor, MID_ID)->isVisible());
            // Even beside a narrow scope, leave room for a 64-unit value field and 41 units of track.
            EXPECT_GE(control<juce::Component>(editor, "band1_mid")->getWidth(), 105);
            for (const auto* button : {"scope-colours", "scope-rendering"}) {
                EXPECT_EQ(scope.findChildWithID(button)->isVisible(), scope.getWidth() >= 340);
            }
            expectTidyLayout(editor);
            expectTidyScope(editor);
        }
    }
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
