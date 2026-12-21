/// Tests MSControlEditor through its real components:
/// the controls and their accessible names and roles, the layout at its size limits,
/// the band rows that follow the band count, the Phase and Slope choices, the dimmed controls,
/// the shared slider gestures with local undo, and the tooltip bubble with the preset library feedback.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "shared/state/ParameterHistory.h"
#include "shared/tests/ThemeTestSupport.h"
#include "shared/ui/ControlSlider.h"
#include "shared/ui/PeakMeter.h"
#include "shared/ui/RadioChoice.h"
#include "shared/ui/Theme.h"
#include "shared/ui/ThemePreference.h"
#include "shared/ui/TooltipOverlay.h"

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

/// Returns the content child with the given component id, cast to the expected type, or nullptr.
template<typename Control>
Control* control(MSControlEditor& editor, const juce::String& componentId)
{
    return dynamic_cast<Control*>(editor.getContent().findChildWithID(componentId));
}

/// Returns the plain value of a parameter.
float plainValue(const juce::RangedAudioParameter& parameter)
{
    return parameter.convertFrom0to1(parameter.getValue());
}

/// Sets a parameter to a plain value as the host would.
void setPlainValue(MSControlProcessor& processor, const juce::String& parameterId, const float value)
{
    auto* parameter = processor.getParameters().getParameter(parameterId);
    parameter->setValueNotifyingHost(parameter->convertTo0to1(value));
}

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

/// Expects every visible content child to lie within the content and no two of them to overlap.
void expectTidyLayout(MSControlEditor& editor)
{
    const auto& content = editor.getContent();
    std::vector<juce::Component*> visible;
    for (auto* child : content.getChildren()) {
        if (child->isVisible() && !child->getBounds().isEmpty()) {
            visible.push_back(child);
        }
    }
    for (std::size_t first = 0; first < visible.size(); ++first) {
        EXPECT_TRUE(content.getLocalBounds().contains(visible[first]->getBounds()))
            << visible[first]->getTitle() << visible[first]->getComponentID() << " at "
            << visible[first]->getBounds().toString() << " in " << content.getLocalBounds().toString();
        for (std::size_t second = first + 1; second < visible.size(); ++second) {
            EXPECT_FALSE(visible[first]->getBounds().intersects(visible[second]->getBounds()))
                << visible[first]->getTitle() << visible[first]->getComponentID() << " overlaps "
                << visible[second]->getTitle() << visible[second]->getComponentID();
        }
    }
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

/// Returns the descendant of a component with the given component id, searching every level, or nullptr.
juce::Component* findDescendant(const juce::Component& parent, const juce::String& componentId)
{
    std::vector<juce::Component*> pending(parent.getChildren().begin(), parent.getChildren().end());
    while (!pending.empty()) {
        auto* component = pending.back();
        pending.pop_back();
        if (component->getComponentID() == componentId) {
            return component;
        }
        pending.insert(pending.end(), component->getChildren().begin(), component->getChildren().end());
    }
    return nullptr;
}
}  // namespace

/// Every control is present with its accessible title and native role.
TEST(Editor, ControlsHaveAccessibleNamesAndRoles)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    editor.addToDesktop(0);
    editor.setVisible(true);
    const std::vector<ExpectedControl> expected {
        {.id = "undo", .title = "Undo processing edit", .role = juce::AccessibilityRole::button, .checkable = false},
        {.id = "redo", .title = "Redo processing edit", .role = juce::AccessibilityRole::button, .checkable = false},
        {.id = BYPASS_ID, .title = "Bypass", .role = juce::AccessibilityRole::button, .checkable = true},
        {.id = MID_ID, .title = "Mid", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = SIDE_ID, .title = "Side", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = WIDTH_ID, .title = "Width", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = RECOVER_ID, .title = "Recover", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = PAN_ID, .title = "Pan", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = OUTPUT_GAIN_ID, .title = "Output", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = PAN_LAW_ID, .title = "Pan law", .role = juce::AccessibilityRole::group, .checkable = false},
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
        {.id = PHASE_ID, .title = "Crossover phase", .role = juce::AccessibilityRole::group, .checkable = false},
        {.id = SLOPE_ID, .title = "Crossover slope", .role = juce::AccessibilityRole::group, .checkable = false},
        {.id = "band1_mid", .title = "Band 1 Mid", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = "band2_side", .title = "Band 2 Side", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = "band3_width", .title = "Band 3 Width", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = "crossover1", .title = "Low crossover", .role = juce::AccessibilityRole::slider, .checkable = false},
        {.id = "crossover2", .title = "High crossover", .role = juce::AccessibilityRole::slider, .checkable = false},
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

/// The layout keeps every visible control inside the content
/// without overlaps at the minimum, default, and maximum sizes, for every band count.
TEST(Editor, LayoutFitsAtItsSizeLimitsForEveryBandCount)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    for (const float bands : {0.0F, 1.0F, 2.0F}) {
        setPlainValue(processor, BAND_COUNT_ID, bands);
        editor.refresh();
        for (const auto& [contentWidth, contentHeight] :
             std::vector<std::pair<int, int>> {
                 {EDITOR_MIN_WIDTH, EDITOR_MIN_HEIGHT},
                 {EDITOR_DEFAULT_WIDTH, EDITOR_DEFAULT_HEIGHT},
                 {EDITOR_MAX_WIDTH, EDITOR_MAX_HEIGHT},
             })
        {
            editor.setSize(contentWidth, contentHeight);
            SCOPED_TRACE(
                juce::String(contentWidth) + "x" + juce::String(contentHeight) + ", " + juce::String(bands + 1.0F)
                + " bands"
            );
            expectTidyLayout(editor);
        }
    }
}

/// Every radio choice shows the whole text of each option at the smallest editor size.
TEST(Editor, RadioChoicesKeepTheWholeTextOfEveryOptionAtTheMinimumSize)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    editor.setSize(EDITOR_MIN_WIDTH, EDITOR_MIN_HEIGHT);
    for (const auto* choiceId : {PAN_LAW_ID, BAND_COUNT_ID, PHASE_ID, SLOPE_ID, LISTEN_ID}) {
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

/// Band trims and crossovers show only with two or three bands, with band names for the band count.
TEST(Editor, BandTrimsShowOnlyWithTwoOrThreeBands)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    EXPECT_EQ(editor.shownBandCount(), 1);
    for (const auto* controlId : {"band1_mid", "band1_side", "band1_width", "crossover1", "crossover2"}) {
        EXPECT_FALSE(control<juce::Component>(editor, controlId)->isVisible()) << controlId;
    }

    setPlainValue(processor, BAND_COUNT_ID, 1.0F);
    editor.refresh();
    EXPECT_EQ(editor.shownBandCount(), 2);
    for (const auto* controlId : {"band1_mid", "band2_side", "band2_width", "crossover1"}) {
        EXPECT_TRUE(control<juce::Component>(editor, controlId)->isVisible()) << controlId;
    }
    for (const auto* controlId : {"band3_mid", "band3_side", "band3_width", "crossover2"}) {
        EXPECT_FALSE(control<juce::Component>(editor, controlId)->isVisible()) << controlId;
    }

    setPlainValue(processor, BAND_COUNT_ID, 2.0F);
    editor.refresh();
    EXPECT_EQ(editor.shownBandCount(), 3);
    for (const auto* controlId : {"band3_mid", "band3_side", "band3_width", "crossover1", "crossover2"}) {
        EXPECT_TRUE(control<juce::Component>(editor, controlId)->isVisible()) << controlId;
    }
    std::vector<juce::String> names;
    for (auto* child : editor.getContent().getChildren()) {
        if (const auto* label = dynamic_cast<juce::Label*>(child); label != nullptr && label->isVisible()) {
            names.push_back(label->getText());
        }
    }
    for (const auto* name : {"Low", "Middle", "High"}) {
        EXPECT_NE(std::ranges::find(names, juce::String(name)), names.end()) << name;
    }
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
    EXPECT_EQ(editor.shownBandCount(), 3);
    ASSERT_TRUE(processor.getHistory().canUndo());
    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_FLOAT_EQ(plainValue(parameter), 0.0F);
    editor.refresh();
    EXPECT_EQ(editor.shownBandCount(), 1);
    EXPECT_EQ(bands->selectedIndex(), 0U);
}

/// Choosing Phase and Slope in the editor writes each parameter as one undoable edit,
/// switches the reported latency, and dims Slope while it has no effect: in Linear mode or with one band.
TEST(Editor, PhaseAndSlopeChoicesAreUndoableAndDimSlopeWithoutEffect)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    auto* phase = control<plugin_shared::RadioChoice>(editor, PHASE_ID);
    auto* slope = control<plugin_shared::RadioChoice>(editor, SLOPE_ID);
    ASSERT_NE(phase, nullptr);
    ASSERT_NE(slope, nullptr);
    EXPECT_EQ(phase->selectedIndex(), 1U);
    EXPECT_TRUE(isDimmed(*slope));
    setPlainValue(processor, BAND_COUNT_ID, 1.0F);
    editor.refresh();
    EXPECT_FALSE(isDimmed(*slope));

    slope->option(1).setToggleState(true, juce::sendNotificationSync);
    EXPECT_FLOAT_EQ(plainValue(*processor.getParameters().getParameter(SLOPE_ID)), 1.0F);
    phase->option(0).setToggleState(true, juce::sendNotificationSync);
    const auto& phaseParameter = *processor.getParameters().getParameter(PHASE_ID);
    EXPECT_FLOAT_EQ(plainValue(phaseParameter), 0.0F);
    EXPECT_GT(processor.getLatencySamples(), 0);
    editor.refresh();
    EXPECT_TRUE(isDimmed(*slope));

    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_FLOAT_EQ(plainValue(phaseParameter), 1.0F);
    EXPECT_EQ(processor.getLatencySamples(), 0);
    editor.refresh();
    EXPECT_FALSE(isDimmed(*slope));
    EXPECT_EQ(phase->selectedIndex(), 1U);
    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_FLOAT_EQ(plainValue(*processor.getParameters().getParameter(SLOPE_ID)), 0.0F);
}

/// Mono to stereo dims the controls that need Side, mono to mono also dims Pan, the Pan law, and Invert R,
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
    for (const auto* controlId :
         {MID_ID, PAN_ID, PAN_LAW_ID, INVERT_LEFT_ID, INVERT_RIGHT_ID, OUTPUT_GAIN_ID, "band1_mid"})
    {
        EXPECT_FALSE(dimmed(controlId)) << controlId;
    }
    EXPECT_FLOAT_EQ(control<juce::Component>(editor, SIDE_ID)->getAlpha(), DIMMED_ALPHA);

    juce::AudioProcessor::BusesLayout monoToMono;
    monoToMono.inputBuses.add(juce::AudioChannelSet::mono());
    monoToMono.outputBuses.add(juce::AudioChannelSet::mono());
    ASSERT_TRUE(processor.setBusesLayout(monoToMono));
    editor.refresh();
    for (const auto* controlId : {SIDE_ID, WIDTH_ID, RECOVER_ID, PAN_ID, PAN_LAW_ID, SWAP_ID, INVERT_RIGHT_ID}) {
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
    editor.addToDesktop(0);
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
    EXPECT_EQ(restPointerOver(editor, *mid), "Level of the Mid, before Width. Double-click to reset");

    auto* selector = findDescendant(editor.getContent(), "preset-selector");
    ASSERT_NE(selector, nullptr);
    auto* client = dynamic_cast<juce::TooltipClient*>(selector);
    ASSERT_NE(client, nullptr);
    const auto feedback = client->getTooltip();
    ASSERT_TRUE(feedback.contains("Click the name to edit"));
    EXPECT_EQ(restPointerOver(editor, *selector), feedback);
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

/// Every editor follows the shared theme preference at once, and the Settings menu ticks the selected theme.
TEST(Editor, FollowsTheSharedThemePreference)
{
    const plugin_shared::test::ScopedTheme restore(plugin_shared::Theme::dark);
    const juce::SharedResourcePointer<plugin_shared::ThemePreference> preference;
    MSControlProcessor firstProcessor;
    MSControlProcessor secondProcessor;
    MSControlEditor first(firstProcessor);
    MSControlEditor second(secondProcessor);
    for (const auto theme : {plugin_shared::Theme::light, plugin_shared::Theme::dark}) {
        EXPECT_TRUE(preference->select(theme).wasOk());
        const auto window = juce::Colour(plugin_shared::paletteOf(theme).window);
        for (const auto* editor : {&first, &second}) {
            EXPECT_EQ(editor->findColour(juce::ResizableWindow::backgroundColourId), window);
            juce::String ticked;
            const auto menu = editor->settingsMenu();
            for (juce::PopupMenu::MenuItemIterator iterator(menu); iterator.next();) {
                if (const auto& item = iterator.getItem(); item.isTicked) {
                    ticked = item.text;
                }
            }
            EXPECT_EQ(ticked, juce::String(theme == plugin_shared::Theme::light ? "Light" : "Dark"));
        }
    }
}
}  // namespace esgrove::ms_control::test
