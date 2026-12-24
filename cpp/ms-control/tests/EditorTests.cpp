/// Tests MSControlEditor through its real components:
/// the controls and their accessible names and roles, the layout at its size limits,
/// the cards, the band rows and the content height that follow the band count, the dimmed controls,
/// the shared slider gestures with local undo, and the tooltip bubble with the preset library feedback.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/tests/ThemeTestSupport.h"
#include "plugin-shared/tests/TooltipTestSupport.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/PeakMeter.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/Theme.h"
#include "plugin-shared/ui/TooltipOverlay.h"
#include "tests/EditorTestSupport.h"
#include <initializer_list>

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <cstddef>
#include <utility>
#include <vector>

namespace esgrove::ms_control::test
{
namespace
{
/// One control the editor must show, with its accessible title and role.
struct ExpectedControl final {
    /// Component id, the parameter id for parameter controls.
    const char* id;
    /// Accessible title.
    const char* title;
    /// Accessibility role.
    juce::AccessibilityRole role;
    /// Whether the control is a checkable toggle, which JUCE reports as a button with a checkable state.
    bool checkable;
};

/// Builds a mouse event at a position in a component with the given modifiers.
juce::MouseEvent mouseEvent(
    juce::Component& component,
    const juce::Point<float> position,
    const juce::ModifierKeys modifiers
)
{
    const auto now = juce::Time::getCurrentTime();
    return {
        juce::Desktop::getInstance().getMainMouseSource(),
        position,
        modifiers,
        1.0F,
        0.0F,
        0.0F,
        0.0F,
        0.0F,
        &component,
        &component,
        now,
        position,
        now,
        1,
        false,
    };
}

/// Returns whether a component is dimmed, from the property the editor sets with the opacity.
bool isDimmed(const juce::Component& component)
{
    return static_cast<bool>(component.getProperties().getWithDefault(DIMMED_PROPERTY, false));
}

/// Rests a still pointer over a component through the editor's tooltip bubble for longer than its rest delay,
/// in display-refresh steps, and returns the text the bubble shows.
juce::String restPointerOver(MSControlEditor& editor, juce::Component& component)
{
    constexpr double frameSeconds {1.0 / 60.0};
    constexpr int frames {60};
    auto& tooltips = editor.getTooltips();
    const plugin_shared::TooltipPointer pointer {
        .screenPosition = component.localPointToGlobal(component.getLocalBounds().getCentre()).toFloat(),
        .componentUnderPointer = &component,
    };
    for (int frame = 0; frame < frames; ++frame) {
        tooltips.advance(frameSeconds, pointer);
    }
    return tooltips.isVisible() ? tooltips.getShownText() : juce::String();
}

}  // namespace

/// Every control is present with its accessible title and native role.
TEST(Editor, ControlsHaveAccessibleNamesAndRoles)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    const std::vector<ExpectedControl> expected {
        {.id = "settings", .title = "Settings", .role = juce::AccessibilityRole::button, .checkable = false},
        {.id = "undo", .title = "Undo processing edit", .role = juce::AccessibilityRole::button, .checkable = false},
        {.id = "redo", .title = "Redo processing edit", .role = juce::AccessibilityRole::button, .checkable = false},
        {.id = BYPASS_ID, .title = "Bypass", .role = juce::AccessibilityRole::button, .checkable = true},
        {.id = MONO_ID, .title = "Mono", .role = juce::AccessibilityRole::button, .checkable = true},
        {.id = DELTA_ID, .title = "Delta", .role = juce::AccessibilityRole::button, .checkable = true},
        {.id = MID_ID, .title = "Mid", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = SIDE_ID, .title = "Side", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = WIDTH_ID, .title = "Width", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = RECOVER_ID, .title = "Recover", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = PAN_ID, .title = "Pan", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = OUTPUT_GAIN_ID, .title = "Output gain", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = SWAP_ID, .title = "Swap L/R", .role = juce::AccessibilityRole::button, .checkable = true},
        {
            .id = INVERT_LEFT_ID,
            .title = "Invert left polarity",
            .role = juce::AccessibilityRole::button,
            .checkable = true,
        },
        {
            .id = INVERT_RIGHT_ID,
            .title = "Invert right polarity",
            .role = juce::AccessibilityRole::button,
            .checkable = true,
        },
        {.id = BAND_COUNT_ID, .title = "Bands", .role = juce::AccessibilityRole::group, .checkable = false},
        {.id = "band1_mid", .title = "Band 1 Mid", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = "band2_side", .title = "Band 2 Side", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = "band3_width", .title = "Band 3 Width", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = "crossover1", .title = "Low crossover", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = "band4_mid", .title = "Band 4 Mid", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = "crossover2", .title = "Mid crossover", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = "crossover3", .title = "High crossover", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = LISTEN_ID, .title = "Listen", .role = juce::AccessibilityRole::group, .checkable = false},
    };
    for (const auto& [controlId, title, role, checkable] : expected) {
        auto* component = control<juce::Component>(editor, controlId);
        ASSERT_NE(component, nullptr) << controlId;
        EXPECT_EQ(component->getTitle(), title) << controlId;
        auto* handler = component->getAccessibilityHandler();
        ASSERT_NE(handler, nullptr) << controlId;
        EXPECT_EQ(handler->getRole(), role) << controlId;
        EXPECT_EQ(handler->getCurrentState().isCheckable(), checkable) << controlId;
    }
    EXPECT_NE(editor.getContent().findChildWithID("processing-toolbar"), nullptr);
}

/// The band count never changes the size of the window or its limits,
/// and the layout keeps every visible control inside the content
/// without overlaps from the smallest to the largest size, for every band count.
TEST(Editor, LayoutFitsEverySizeForEveryBandCount)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    for (const int contentHeight : {EDITOR_MIN_HEIGHT, 700, EDITOR_MAX_HEIGHT}) {
        for (const int contentWidth : {EDITOR_MIN_WIDTH, EDITOR_DEFAULT_WIDTH, EDITOR_MAX_WIDTH}) {
            editor.setSize(contentWidth, contentHeight);
            for (const int bands : {2, 3, 4}) {
                SCOPED_TRACE(
                    juce::String(contentWidth) + "x" + juce::String(contentHeight) + ", " + juce::String(bands)
                    + " bands"
                );
                setPlainValue(processor, BAND_COUNT_ID, static_cast<float>(bands - 2));
                editor.refresh();
                EXPECT_EQ(editor.shownBandCount(), bands);
                EXPECT_EQ(editor.getWidth(), contentWidth);
                EXPECT_EQ(editor.getHeight(), contentHeight);
                expectTidyLayout(editor);
                // The cards fill the window, so no height is left over.
                EXPECT_EQ(editor.getCards().back().getBottom(), contentHeight - 10);
            }
        }
    }
    const auto* constrainer = editor.getConstrainer();
    ASSERT_NE(constrainer, nullptr);
    EXPECT_EQ(constrainer->getMinimumHeight(), EDITOR_MIN_HEIGHT);
    EXPECT_EQ(constrainer->getMaximumHeight(), EDITOR_MAX_HEIGHT);
}

/// The cards lie inside the content without overlaps, the main ones side by side above Bands and Meters,
/// and every visible control below the toolbar sits inside one of them,
/// apart from the handle in the margin that opens the scope.
TEST(Editor, ControlsBelowTheToolbarSitInsideTheirCards)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    for (const int bands : {2, 3, 4}) {
        setPlainValue(processor, BAND_COUNT_ID, static_cast<float>(bands - 2));
        editor.refresh();
        for (const auto& [contentWidth, contentHeight] :
             {std::pair {EDITOR_MIN_WIDTH, EDITOR_MIN_HEIGHT}, std::pair {EDITOR_MAX_WIDTH, EDITOR_MAX_HEIGHT}})
        {
            SCOPED_TRACE(juce::String(contentWidth) + " wide, " + juce::String(bands) + " bands");
            editor.setSize(contentWidth, contentHeight);
            const auto cards = editor.getCards();
            ASSERT_EQ(cards.size(), CARD_COUNT);
            const auto& content = editor.getContent();
            for (std::size_t first = 0; first < cards.size(); ++first) {
                EXPECT_FALSE(cards[first].isEmpty());
                EXPECT_TRUE(content.getLocalBounds().contains(cards[first]));
                for (std::size_t second = first + 1; second < cards.size(); ++second) {
                    EXPECT_FALSE(cards[first].intersects(cards[second])) << first << " and " << second;
                }
            }
            for (std::size_t card = 1; card < MAIN_CARD_COUNT; ++card) {
                EXPECT_EQ(cards[card].getY(), cards[0].getY());
                EXPECT_EQ(cards[card].getHeight(), cards[0].getHeight());
                EXPECT_GT(cards[card].getX(), cards[card - 1].getRight());
            }
            EXPECT_EQ(cards[MAIN_CARD_COUNT - 1].getRight(), cards[MAIN_CARD_COUNT].getRight());
            EXPECT_GT(cards[MAIN_CARD_COUNT].getY(), cards[0].getBottom());
            EXPECT_GT(cards[MAIN_CARD_COUNT + 1].getY(), cards[MAIN_CARD_COUNT].getBottom());
            const auto* toolbar = content.findChildWithID("processing-toolbar");
            ASSERT_NE(toolbar, nullptr);
            EXPECT_LE(toolbar->getBottom(), cards[0].getY());
            for (const auto* child : content.getChildren()) {
                if (!child->isVisible() || child->getBounds().isEmpty() || child->getY() < toolbar->getBottom()
                    || child->getComponentID() == "scope-disclosure")
                {
                    continue;
                }
                EXPECT_TRUE(
                    std::ranges::any_of(
                        cards, [child](const juce::Rectangle<int>& card) { return card.contains(child->getBounds()); }
                    )
                ) << child->getTitle()
                  << child->getComponentID();
            }
            // Each card holds its own controls.
            const auto inCard = [&editor, &cards](const std::size_t card, const char* controlId) {
                const auto* component = control<juce::Component>(editor, controlId);
                return component != nullptr && cards[card].contains(component->getBounds());
            };
            EXPECT_TRUE(inCard(0, SWAP_ID) && inCard(0, INVERT_LEFT_ID) && inCard(0, INVERT_RIGHT_ID));
            EXPECT_TRUE(inCard(1, MID_ID) && inCard(1, SIDE_ID));
            EXPECT_TRUE(inCard(2, WIDTH_ID) && inCard(2, RECOVER_ID));
            EXPECT_TRUE(inCard(3, PAN_ID) && inCard(3, OUTPUT_GAIN_ID));
            EXPECT_TRUE(inCard(MAIN_CARD_COUNT, BAND_COUNT_ID));
            EXPECT_TRUE(inCard(MAIN_CARD_COUNT + 1, "mid-meter") && inCard(MAIN_CARD_COUNT + 1, "width-readout"));
        }
    }
}

/// The peak meters take most of the Meters card at every width.
/// A wider editor widens them more than the correlation meter,
/// which stops at its largest width and leaves all further width to them.
TEST(Editor, PeakMetersTakeTheWidthTheCorrelationMeterLeaves)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    const auto widths = [&editor](const int contentWidth) {
        editor.setSize(contentWidth, editor.getHeight());
        return std::pair {
            control<juce::Component>(editor, "mid-meter")->getWidth(),
            control<juce::Component>(editor, "correlation-meter")->getWidth(),
        };
    };
    const auto [narrowPeaks, narrowCorrelation] = widths(EDITOR_MIN_WIDTH);
    const auto [defaultPeaks, defaultCorrelation] = widths(800);
    const auto [widePeaks, wideCorrelation] = widths(EDITOR_MAX_WIDTH - 200);
    const auto [widestPeaks, widestCorrelation] = widths(EDITOR_MAX_WIDTH);
    EXPECT_GT(narrowPeaks, 2 * narrowCorrelation);
    EXPECT_GT(defaultCorrelation, narrowCorrelation);
    EXPECT_GT(defaultPeaks - narrowPeaks, defaultCorrelation - narrowCorrelation);
    EXPECT_GT(wideCorrelation, defaultCorrelation);
    EXPECT_EQ(widestCorrelation, wideCorrelation);
    EXPECT_EQ(widestPeaks - widePeaks, 200);
    EXPECT_EQ(
        control<juce::Component>(editor, "side-meter")->getBounds().withY(0),
        control<juce::Component>(editor, "mid-meter")->getBounds().withY(0)
    );
    // The measured width ends at the edge of its card, in line with the controls of the Output card above it.
    const auto* widthReadout = control<juce::Label>(editor, "width-readout");
    EXPECT_EQ(widthReadout->getRight(), control<juce::Component>(editor, OUTPUT_GAIN_ID)->getRight());
    EXPECT_EQ(widthReadout->getJustificationType(), juce::Justification(juce::Justification::centredRight));
    EXPECT_GT(widthReadout->getX(), control<juce::Component>(editor, "correlation-meter")->getRight());
}

/// Every radio choice shows the whole text of each option at the smallest editor size.
TEST(Editor, RadioChoicesKeepTheWholeTextOfEveryOptionAtTheMinimumSize)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    editor.setSize(EDITOR_MIN_WIDTH, editor.getHeight());
    for (const auto* choiceId : {BAND_COUNT_ID, LISTEN_ID}) {
        SCOPED_TRACE(choiceId);
        const auto* choice = control<plugin_shared::RadioChoice>(editor, choiceId);
        ASSERT_NE(choice, nullptr);
        for (std::size_t option = 0; option < choice->optionCount(); ++option) {
            EXPECT_GE(choice->option(option).getWidth(), choice->naturalOptionWidth(option))
                << choice->option(option).getButtonText();
            EXPECT_TRUE(choice->getLocalBounds().contains(choice->option(option).getBounds()))
                << choice->option(option).getButtonText();
        }
    }
}

/// A new editor shows two bands. Each band count shows the trims of its bands and the crossovers between them,
/// with band names for the band count.
TEST(Editor, BandRowsFollowTheBandCount)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    const auto expectVisible = [&editor](const std::initializer_list<const char*> controlIds, const bool visible) {
        for (const auto* controlId : controlIds) {
            EXPECT_EQ(control<juce::Component>(editor, controlId)->isVisible(), visible) << controlId;
        }
    };
    const auto visibleNames = [&editor] {
        std::vector<juce::String> names;
        for (auto* child : editor.getContent().getChildren()) {
            if (const auto* label = dynamic_cast<juce::Label*>(child); label != nullptr && label->isVisible()) {
                names.push_back(label->getText());
            }
        }
        return names;
    };
    const auto expectNames = [&visibleNames](const std::initializer_list<const char*> expected, const bool shown) {
        const auto names = visibleNames();
        for (const auto* name : expected) {
            EXPECT_EQ(std::ranges::contains(names, juce::String(name)), shown) << name;
        }
    };
    EXPECT_EQ(editor.shownBandCount(), 2);
    expectVisible({"band1_mid", "band2_side", "band2_width", "crossover1"}, true);
    expectVisible({"band3_mid", "band3_side", "band4_width", "crossover2", "crossover3"}, false);
    expectNames({"Low", "High"}, true);
    expectNames({"Middle", "Low Mid", "High Mid"}, false);

    setPlainValue(processor, BAND_COUNT_ID, 1.0F);
    editor.refresh();
    EXPECT_EQ(editor.shownBandCount(), 3);
    expectVisible({"band3_mid", "band3_side", "band3_width", "crossover1", "crossover2"}, true);
    expectVisible({"band4_mid", "band4_side", "band4_width", "crossover3"}, false);
    expectNames({"Low", "Middle", "High"}, true);

    setPlainValue(processor, BAND_COUNT_ID, 2.0F);
    editor.refresh();
    EXPECT_EQ(editor.shownBandCount(), 4);
    expectVisible({"band4_mid", "band4_side", "band4_width", "crossover1", "crossover2", "crossover3"}, true);
    expectNames({"Low", "Low Mid", "High Mid", "High"}, true);
    expectNames({"Middle"}, false);
}

/// Input and band switches use the same icons, but only the band switches require stereo input.
TEST(Editor, ChannelIconsFollowAutomationBandCountAndInputLayout)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    editor.setSize(EDITOR_MIN_WIDTH, EDITOR_MIN_HEIGHT);
    for (const auto* parameterId : {SWAP_ID, INVERT_LEFT_ID, INVERT_RIGHT_ID}) {
        auto* button = control<juce::DrawableButton>(editor, parameterId);
        ASSERT_NE(button, nullptr);
        EXPECT_NE(button->getCurrentImage(), nullptr);
        EXPECT_TRUE(button->getTooltip().isNotEmpty());
    }
    std::vector<juce::DrawableButton*> buttons;
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        for (const auto& parameterId :
             {swapParameterId(band), invertLeftParameterId(band), invertRightParameterId(band)})
        {
            auto* button = control<juce::DrawableButton>(editor, parameterId);
            ASSERT_NE(button, nullptr) << parameterId;
            buttons.push_back(button);
            EXPECT_EQ(button->isVisible(), band < MIN_BANDS);
            EXPECT_TRUE(button->isEnabled());
            EXPECT_TRUE(button->getWantsKeyboardFocus());
            EXPECT_TRUE(button->getTitle().startsWith("Band " + juce::String(band + 1) + " "));
            EXPECT_TRUE(button->getTooltip().isNotEmpty());
            EXPECT_NE(button->getCurrentImage(), nullptr);
            setPlainValue(processor, parameterId, 1.0F);
            EXPECT_TRUE(button->getToggleState());
            EXPECT_FALSE(processor.getHistory().canUndo());
            button->setToggleState(false, juce::sendNotificationSync);
            EXPECT_FLOAT_EQ(processor.getParameters().getParameter(parameterId)->getValue(), 0.0F);
            ASSERT_TRUE(processor.getHistory().undo());
            EXPECT_TRUE(button->getToggleState());
        }
    }
    setPlainValue(processor, BAND_COUNT_ID, 2.0F);
    editor.refresh();
    expectTidyLayout(editor);
    juce::AudioProcessor::BusesLayout layout;
    layout.inputBuses.add(juce::AudioChannelSet::mono());
    layout.outputBuses.add(juce::AudioChannelSet::stereo());
    ASSERT_TRUE(processor.setBusesLayout(layout));
    editor.refresh();
    for (const auto* button : buttons) {
        EXPECT_TRUE(button->isVisible());
        EXPECT_GE(button->getWidth(), 18);
        EXPECT_FALSE(button->isEnabled());
        EXPECT_TRUE(button->getToggleState());
    }
    EXPECT_TRUE(control<juce::Button>(editor, INVERT_LEFT_ID)->isEnabled());
    EXPECT_TRUE(control<juce::Button>(editor, INVERT_RIGHT_ID)->isEnabled());
    juce::Component& focused = *buttons.front();
    EXPECT_FALSE(focused.keyPressed(juce::KeyPress(juce::KeyPress::spaceKey)));
    layout.inputBuses.set(0, juce::AudioChannelSet::stereo());
    ASSERT_TRUE(processor.setBusesLayout(layout));
    editor.refresh();
    EXPECT_TRUE(focused.keyPressed(juce::KeyPress(juce::KeyPress::spaceKey)));
    EXPECT_TRUE(focused.keyPressed(juce::KeyPress(juce::KeyPress::returnKey)));
}

/// Selecting a band count in the editor writes the parameter as one undoable edit.
TEST(Editor, BandCountChoiceIsOneUndoableEdit)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    auto* bands = control<plugin_shared::RadioChoice>(editor, BAND_COUNT_ID);
    ASSERT_NE(bands, nullptr);
    bands->option(2).setToggleState(true, juce::sendNotificationSync);
    const auto& parameter = *processor.getParameters().getParameter(BAND_COUNT_ID);
    EXPECT_FLOAT_EQ(plainValue(parameter), 2.0F);
    editor.refresh();
    EXPECT_EQ(editor.shownBandCount(), 4);
    ASSERT_TRUE(processor.getHistory().canUndo());
    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_FLOAT_EQ(plainValue(parameter), 0.0F);
    editor.refresh();
    EXPECT_EQ(editor.shownBandCount(), 2);
    EXPECT_EQ(bands->selectedIndex(), 0U);
}

/// Mono to stereo dims the controls that need Side, mono to mono also dims Pan and Invert R,
/// and stereo dims Recover only while Width is at or above 1 in every band.
TEST(Editor, DimsControlsWithoutEffect)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    const auto dimmed
        = [&editor](const char* controlId) { return isDimmed(*control<juce::Component>(editor, controlId)); };
    EXPECT_TRUE(dimmed(RECOVER_ID));
    EXPECT_FALSE(dimmed(SIDE_ID));
    setPlainValue(processor, WIDTH_ID, 0.5F);
    editor.refresh();
    EXPECT_FALSE(dimmed(RECOVER_ID));
    setPlainValue(processor, WIDTH_ID, 1.0F);
    setPlainValue(processor, BAND_COUNT_ID, 1.0F);
    setPlainValue(processor, bandWidthParameterId(1), 0.8F);
    editor.refresh();
    EXPECT_FALSE(dimmed(RECOVER_ID));
    EXPECT_FLOAT_EQ(control<juce::Component>(editor, SIDE_ID)->getAlpha(), 1.0F);

    juce::AudioProcessor::BusesLayout monoToStereo;
    monoToStereo.inputBuses.add(juce::AudioChannelSet::mono());
    monoToStereo.outputBuses.add(juce::AudioChannelSet::stereo());
    ASSERT_TRUE(processor.setBusesLayout(monoToStereo));
    editor.refresh();
    for (const auto* controlId : {SIDE_ID, WIDTH_ID, RECOVER_ID, SWAP_ID, "band1_side", "band2_width"}) {
        EXPECT_TRUE(dimmed(controlId)) << controlId;
    }
    for (const auto* controlId : {MID_ID, PAN_ID, INVERT_LEFT_ID, INVERT_RIGHT_ID, OUTPUT_GAIN_ID, "band1_mid"}) {
        EXPECT_FALSE(dimmed(controlId)) << controlId;
    }
    EXPECT_FLOAT_EQ(control<juce::Component>(editor, SIDE_ID)->getAlpha(), DIMMED_ALPHA);

    juce::AudioProcessor::BusesLayout monoToMono;
    monoToMono.inputBuses.add(juce::AudioChannelSet::mono());
    monoToMono.outputBuses.add(juce::AudioChannelSet::mono());
    ASSERT_TRUE(processor.setBusesLayout(monoToMono));
    editor.refresh();
    for (const auto* controlId : {SIDE_ID, WIDTH_ID, RECOVER_ID, PAN_ID, SWAP_ID, INVERT_RIGHT_ID}) {
        EXPECT_TRUE(dimmed(controlId)) << controlId;
    }
    for (const auto* controlId : {MID_ID, INVERT_LEFT_ID, OUTPUT_GAIN_ID, "band1_mid", "band2_mid"}) {
        EXPECT_FALSE(dimmed(controlId)) << controlId;
    }
}

/// Mono to stereo with one channel inverted makes the signal pure Side,
/// so Side, Width, Recover below Width 1, and the band Side and Width trims act and Mid and the band Mid trims do not.
/// Inverting both channels gives pure Mid again, and mono to mono has no Side whatever the polarity.
TEST(Editor, MonoInputDimmingFollowsThePolarities)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    const auto dimmed
        = [&editor](const char* controlId) { return isDimmed(*control<juce::Component>(editor, controlId)); };
    juce::AudioProcessor::BusesLayout monoToStereo;
    monoToStereo.inputBuses.add(juce::AudioChannelSet::mono());
    monoToStereo.outputBuses.add(juce::AudioChannelSet::stereo());
    ASSERT_TRUE(processor.setBusesLayout(monoToStereo));
    setPlainValue(processor, WIDTH_ID, 0.5F);
    for (const auto* invertedId : {INVERT_LEFT_ID, INVERT_RIGHT_ID}) {
        setPlainValue(processor, INVERT_LEFT_ID, 0.0F);
        setPlainValue(processor, INVERT_RIGHT_ID, 0.0F);
        setPlainValue(processor, invertedId, 1.0F);
        editor.refresh();
        for (const auto* controlId : {SIDE_ID, WIDTH_ID, RECOVER_ID, "band1_side", "band2_width"}) {
            EXPECT_FALSE(dimmed(controlId)) << invertedId << " " << controlId;
        }
        for (const auto* controlId : {MID_ID, SWAP_ID, "band1_mid", "band2_mid"}) {
            EXPECT_TRUE(dimmed(controlId)) << invertedId << " " << controlId;
        }
    }
    setPlainValue(processor, INVERT_LEFT_ID, 1.0F);
    setPlainValue(processor, INVERT_RIGHT_ID, 1.0F);
    editor.refresh();
    EXPECT_TRUE(dimmed(SIDE_ID));
    EXPECT_FALSE(dimmed(MID_ID));

    juce::AudioProcessor::BusesLayout monoToMono;
    monoToMono.inputBuses.add(juce::AudioChannelSet::mono());
    monoToMono.outputBuses.add(juce::AudioChannelSet::mono());
    ASSERT_TRUE(processor.setBusesLayout(monoToMono));
    setPlainValue(processor, INVERT_RIGHT_ID, 0.0F);
    editor.refresh();
    EXPECT_TRUE(dimmed(SIDE_ID));
    EXPECT_FALSE(dimmed(MID_ID));
}

/// The crossover sliders show the ordered frequencies the processor applies,
/// so a low crossover above the high one pushes the shown high crossover up by the minimum ratio,
/// and the text follows a change of the other crossover at the next refresh.
TEST(Editor, CrossoverSlidersShowTheAppliedFrequencies)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    auto* low = control<plugin_shared::ControlSlider>(editor, crossoverParameterId(0));
    auto* high = control<plugin_shared::ControlSlider>(editor, crossoverParameterId(1));
    ASSERT_NE(low, nullptr);
    ASSERT_NE(high, nullptr);
    const auto textOf = [&processor](const std::size_t crossover, const float frequency) {
        const auto& parameter = *processor.getParameters().getParameter(crossoverParameterId(crossover));
        return parameter.getText(parameter.convertTo0to1(frequency), 0);
    };
    setPlainValue(processor, crossoverParameterId(1), 1000.0F);
    setPlainValue(processor, crossoverParameterId(0), 4000.0F);
    editor.refresh();
    const auto applied = orderCrossovers({4000.0F, 1000.0F});
    ASSERT_GT(applied[1], 4000.0F);
    EXPECT_EQ(low->getTextFromValue(low->getValue()), textOf(0, applied[0]));
    EXPECT_EQ(high->getTextFromValue(high->getValue()), textOf(1, applied[1]));

    setPlainValue(processor, crossoverParameterId(0), 300.0F);
    editor.refresh();
    EXPECT_EQ(high->getTextFromValue(high->getValue()), textOf(1, 1000.0F));
}

/// The shared slider's double-click reset and numeric entry write the parameter as undoable local edits.
TEST(Editor, SliderGesturesAndNumericEntryAreUndoable)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* mid = control<plugin_shared::ControlSlider>(editor, MID_ID);
    ASSERT_NE(mid, nullptr);
    const auto& parameter = *processor.getParameters().getParameter(MID_ID);
    auto& history = processor.getHistory();

    mid->grabKeyboardFocus();
    ASSERT_TRUE(mid->keyPressed(juce::KeyPress(juce::KeyPress::returnKey)));
    juce::Label* valueBox = nullptr;
    for (auto* child : mid->getChildren()) {
        if (auto* label = dynamic_cast<juce::Label*>(child)) {
            valueBox = label;
        }
    }
    ASSERT_NE(valueBox, nullptr);
    ASSERT_NE(valueBox->getCurrentTextEditor(), nullptr);
    valueBox->getCurrentTextEditor()->setText("3.5", false);
    valueBox->hideEditor(false);
    EXPECT_NEAR(plainValue(parameter), 3.5F, 0.001F);
    ASSERT_TRUE(history.canUndo());

    const juce::Point<float> position {20.0F, 12.0F};
    const auto event = mouseEvent(*mid, position, juce::ModifierKeys::leftButtonModifier);
    mid->mouseDown(event);
    mid->mouseDoubleClick(event);
    mid->mouseUp(event);
    EXPECT_NEAR(plainValue(parameter), 0.0F, 0.001F);

    ASSERT_TRUE(history.undo());
    EXPECT_NEAR(plainValue(parameter), 3.5F, 0.001F);
    ASSERT_TRUE(history.undo());
    EXPECT_NEAR(plainValue(parameter), 0.0F, 0.001F);
    EXPECT_FALSE(history.canUndo());
}

/// Command B toggles Bypass as one local edit, and Command Z undoes it.
TEST(Editor, ShortcutsToggleBypassAndUndo)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    const auto& bypass = *processor.getParameters().getParameter(BYPASS_ID);
    ASSERT_TRUE(editor.keyPressed(juce::KeyPress('b', juce::ModifierKeys::commandModifier, 0)));
    EXPECT_FLOAT_EQ(bypass.getValue(), 1.0F);
    ASSERT_TRUE(editor.keyPressed(juce::KeyPress('z', juce::ModifierKeys::commandModifier, 0)));
    EXPECT_FLOAT_EQ(bypass.getValue(), 0.0F);
    ASSERT_TRUE(editor.keyPressed(
        juce::KeyPress(
            'z', juce::ModifierKeys(juce::ModifierKeys::commandModifier).withFlags(juce::ModifierKeys::shiftModifier), 0
        )
    ));
    EXPECT_FLOAT_EQ(bypass.getValue(), 1.0F);
}

/// Resting the pointer on a control shows its tooltip in the editor's bubble,
/// and on the preset selector the preset library feedback, which reaches the user only through tooltips.
TEST(Editor, TooltipsShowTheControlAndPresetLibraryFeedback)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    editor.refresh();
    auto* mid = control<juce::Slider>(editor, MID_ID);
    ASSERT_NE(mid, nullptr);
    EXPECT_EQ(restPointerOver(editor, *mid), "Level of Mid, what both channels share. Double-click to reset");

    auto* selector = findDescendant(editor.getContent(), "preset-selector");
    ASSERT_NE(selector, nullptr);
    auto* client = dynamic_cast<juce::TooltipClient*>(selector);
    ASSERT_NE(client, nullptr);
    const auto feedback = client->getTooltip();
    ASSERT_TRUE(feedback.contains("Click the name to edit"));
    EXPECT_EQ(restPointerOver(editor, *selector), feedback);
}

/// Every shown control has a tooltip, and the longest fits in the smallest window,
/// with four bands, the scope in place of the controls, and the Settings.
TEST(Editor, EveryControlExplainsItselfInTheSmallestWindow)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    setPlainValue(processor, BAND_COUNT_ID, 2.0F);
    editor.refresh();
    editor.setSize(editor.getConstrainer()->getMinimumWidth(), editor.getConstrainer()->getMinimumHeight());
    auto& content = editor.getContent();
    ASSERT_GT(plugin_shared::test::expectControlTooltips(content, content), 30);

    auto* settings = control<juce::Button>(editor, "settings");
    ASSERT_NE(settings, nullptr);
    settings->onClick();
    ASSERT_GT(plugin_shared::test::expectControlTooltips(content, content), 50);
}

/// The name of the shown display explains how to read it, and follows the display.
TEST(Editor, TheScopeExplainsItsDisplay)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    auto& state = processor.getEditorState();
    state.setProperty(SHOW_STEREO_SCOPE_PROPERTY, true, nullptr);
    editor.refresh();
    auto* display = dynamic_cast<juce::Button*>(findDescendant(editor.getContent(), "scope-display"));
    ASSERT_NE(display, nullptr);
    std::vector<juce::String> explanations;
    for (const auto* name : SCOPE_DISPLAY_NAMES) {
        state.setProperty(SCOPE_MODE_PROPERTY, name, nullptr);
        editor.refresh();
        const auto tooltip = display->getTooltip();
        EXPECT_TRUE(tooltip.isNotEmpty()) << name;
        EXPECT_FALSE(std::ranges::contains(explanations, tooltip)) << name;
        explanations.push_back(tooltip);
        plugin_shared::test::expectTooltipFits(editor.getContent(), *display);
    }
}

/// The editor draws its background, the Bypass button, the slider value boxes, and the meters in the theme it applies,
/// and returns to the dark colours with the dark theme.
TEST(Editor, FollowsAThemeChange)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    auto* bypass = control<juce::TextButton>(editor, BYPASS_ID);
    auto* mid = control<plugin_shared::ControlSlider>(editor, MID_ID);
    ASSERT_NE(bypass, nullptr);
    ASSERT_NE(mid, nullptr);
    plugin_shared::PeakMeter* meter = nullptr;
    for (auto* child : editor.getContent().getChildren()) {
        if (auto* match = dynamic_cast<plugin_shared::PeakMeter*>(child); match != nullptr && meter == nullptr) {
            meter = match;
        }
    }
    ASSERT_NE(meter, nullptr);

    const auto expectTheme = [&](const plugin_shared::Theme theme) {
        const auto& palette = plugin_shared::paletteOf(theme);
        EXPECT_EQ(editor.findColour(juce::ResizableWindow::backgroundColourId), juce::Colour(palette.window));
        EXPECT_EQ(bypass->findColour(juce::TextButton::buttonOnColourId), juce::Colour(palette.alert));
        EXPECT_EQ(meter->colour(), juce::Colour(palette.accent));
        for (const auto& parameterId : {juce::String(SWAP_ID), invertLeftParameterId(0), invertRightParameterId(0)}) {
            auto* button = control<juce::DrawableButton>(editor, parameterId);
            ASSERT_NE(button, nullptr);
            for (const bool active : {true, false}) {
                setPlainValue(processor, parameterId, active ? 1.0F : 0.0F);
                const auto* image = button->getCurrentImage();
                ASSERT_NE(image, nullptr);
                const auto* icon = dynamic_cast<const juce::DrawablePath*>(&image->getDrawable());
                ASSERT_NE(icon, nullptr);
                const auto colour = active ? juce::TextButton::textColourOnId : juce::TextButton::textColourOffId;
                EXPECT_EQ(icon->getFill().colour, button->findColour(colour));
            }
        }
        const juce::Label* valueBox = nullptr;
        for (auto* child : mid->getChildren()) {
            if (const auto* label = dynamic_cast<juce::Label*>(child)) {
                valueBox = label;
            }
        }
        ASSERT_NE(valueBox, nullptr);
        EXPECT_EQ(valueBox->findColour(juce::Label::textColourId), juce::Colour(palette.textStrong));
    };
    expectTheme(plugin_shared::Theme::dark);
    {
        const plugin_shared::test::ScopedTheme light(plugin_shared::Theme::light);
        editor.applyTheme();
        expectTheme(plugin_shared::Theme::light);
    }
    editor.applyTheme();
    expectTheme(plugin_shared::Theme::dark);
}

}  // namespace esgrove::ms_control::test
