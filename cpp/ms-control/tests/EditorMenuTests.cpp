/// Tests the context menus of MS Control's editor: the section of every element,
/// the choices that edit parameters, and the keyboard, with a presenter that keeps the menus instead of showing them.
/// A pointer event enters at the component the content hit test finds under it,
/// and reaches that component before the router, in the order JUCE delivers them to a mouse listener.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/tests/ContextMenuTestSupport.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/ui/ContextMenu.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/PeakMeter.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "scope/ScopePlot.h"
#include "scope/ScopeView.h"
#include "tests/EditorTestSupport.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <cstddef>
#include <utility>
#include <vector>

namespace esgrove::ms_control::test
{
using plugin_shared::test::choose;
using plugin_shared::test::FakeHostContext;
using plugin_shared::test::generalLines;
using plugin_shared::test::HOST_ITEM;
using plugin_shared::test::linesOf;
using plugin_shared::test::popupPresses;
using plugin_shared::test::withGeneralLines;

namespace
{
/// Distance from the edge of a card to a point on its background, in pixels.
constexpr int BACKGROUND_INSET {3};

/// One choice of a menu and the parameter value it sets.
struct SubmenuChoice {
    /// Component id of the element whose menu offers the choice.
    const char* elementId;
    /// Path of the item in that menu.
    const char* path;
    /// Id of the parameter the item sets.
    const char* parameterId;
    /// Plain value the parameter has after choosing the item.
    float value;
};

/// An MS Control editor with every band shown, whose menus are kept instead of shown.
class MenuFixture final
{
public:
    /// Sets four bands, so that every control of the Bands card is visible.
    MenuFixture()
    {
        setPlainValue(processor, BAND_COUNT_ID, 2.0F);
        editor.refresh();
    }

    ~MenuFixture() = default;

    MenuFixture(const MenuFixture&) = delete;
    MenuFixture(MenuFixture&&) = delete;
    MenuFixture& operator=(const MenuFixture&) = delete;
    MenuFixture& operator=(MenuFixture&&) = delete;

    /// The menus the editor presented. Declared before the editor, whose presenter refers to it.
    std::vector<juce::PopupMenu> menus;
    /// The processor under the editor.
    MSControlProcessor processor;
    /// The editor under test.
    MSControlEditor editor {
        processor,
        [this](juce::PopupMenu menu, const juce::PopupMenu::Options&) { menus.push_back(std::move(menu)); },
    };
};

/// Returns a mouse event at a position of a component.
juce::MouseEvent mouseEventAt(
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

/// Presses and releases the pointer at a point of the content, on the component the hit test finds there.
void clickAt(MenuFixture& fixture, const juce::Point<int> point, const juce::ModifierKeys modifiers)
{
    auto& content = fixture.editor.getContent();
    auto* target = content.getComponentAt(point);
    ASSERT_NE(target, nullptr) << point.toString();
    const auto event = mouseEventAt(*target, target->getLocalPoint(&content, point).toFloat(), modifiers);
    target->mouseDown(event);
    fixture.editor.getContextMenus().mouseDown(event);
    target->mouseUp(event);
}

/// Returns the menu of a right click at a point of the content, or an empty menu when there is none.
juce::PopupMenu menuAt(MenuFixture& fixture, const juce::Point<int> point)
{
    fixture.menus.clear();
    clickAt(fixture, point, popupPresses().front());
    EXPECT_EQ(fixture.menus.size(), 1U) << point.toString();
    return fixture.menus.empty() ? juce::PopupMenu() : fixture.menus.back();
}

/// Returns the menu of a right click on the content child with the given component id.
juce::PopupMenu menuOf(MenuFixture& fixture, const juce::String& componentId)
{
    const auto* component = control<juce::Component>(fixture.editor, componentId);
    if (component == nullptr) {
        ADD_FAILURE() << "No control " << componentId;
        return {};
    }
    return menuAt(fixture, component->getBounds().getCentre());
}

/// Returns the lines of one submenu, with the ticked option marked.
juce::StringArray submenuLines(
    const juce::String& title,
    const juce::StringArray& options,
    const int ticked,
    const bool enabled = true
)
{
    juce::StringArray lines;
    for (int index = 0; index < options.size(); ++index) {
        lines.add(title + "/" + options[index] + (index == ticked ? " *" : "") + (enabled ? "" : " (disabled)"));
    }
    return lines;
}

/// Returns the lines of the Pan law submenu of a new instance.
juce::StringArray panLawLines(const bool enabled)
{
    return submenuLines("Pan law", {"Transfer", "Balance"}, 0, enabled);
}

/// Returns the lines of the Phase and Slope submenus, with minimum or linear Phase and the gentle Slope.
juce::StringArray crossoverLines(const bool minimumPhase)
{
    auto lines = submenuLines("Crossover phase", {"Linear", "Minimum"}, minimumPhase ? 1 : 0);
    lines.addArray(submenuLines("Crossover slope", {"24 dB/oct", "48 dB/oct"}, 0, minimumPhase));
    return lines;
}

/// Returns the lines of the Bands card's section with four bands.
juce::StringArray bandLines(const bool minimumPhase)
{
    auto lines = submenuLines("Band count", {"2", "3", "4"}, 2);
    lines.addArray(crossoverLines(minimumPhase));
    return lines;
}

/// Returns the lines of one meter range submenu for the editor state.
juce::StringArray meterRangeLines(
    const juce::String& title,
    const plugin_shared::SettingsChoice& choice,
    const juce::ValueTree& editorState
)
{
    return submenuLines(
        title, plugin_shared::settingsOptionLabels(choice), static_cast<int>(choice.selectedIndex(editorState))
    );
}

/// Returns the ids of the sliders whose menu has the slider items alone.
juce::StringArray plainSliderIds()
{
    juce::StringArray ids {MID_ID, SIDE_ID, WIDTH_ID, RECOVER_ID, OUTPUT_GAIN_ID};
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        ids.add(bandMidParameterId(band));
        ids.add(bandSideParameterId(band));
        ids.add(bandWidthParameterId(band));
    }
    return ids;
}

/// Returns the ids of every parameter button: the switches and the band Solos.
juce::StringArray parameterButtonIds()
{
    juce::StringArray ids {SWAP_ID, INVERT_LEFT_ID, INVERT_RIGHT_ID, MONO_ID, DELTA_ID, BYPASS_ID};
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        ids.add(bandSoloParameterId(band));
        ids.add(swapParameterId(band));
        ids.add(invertLeftParameterId(band));
        ids.add(invertRightParameterId(band));
    }
    return ids;
}

/// Opens the scope in a fixture, as its disclosure does.
void openScope(MenuFixture& fixture)
{
    fixture.processor.getEditorState().setProperty(SHOW_STEREO_SCOPE_PROPERTY, true, nullptr);
}

/// Sets a mono output, which dims the Pan law in Settings.
bool setMonoLayout(MSControlProcessor& processor)
{
    juce::AudioProcessor::BusesLayout monoToMono;
    monoToMono.inputBuses.add(juce::AudioChannelSet::mono());
    monoToMono.outputBuses.add(juce::AudioChannelSet::mono());
    return processor.setBusesLayout(monoToMono);
}
}  // namespace

/// Every slider offers Reset to default, Edit value, and then what the host offers for its parameter.
TEST(EditorMenus, SlidersOfferResetEditValueAndHostItems)
{
    MenuFixture fixture;
    for (const auto& sliderId : plainSliderIds()) {
        SCOPED_TRACE(sliderId);
        EXPECT_EQ(linesOf(menuOf(fixture, sliderId)), withGeneralLines({"Reset to default", "Edit value"}));

        FakeHostContext host(*fixture.processor.getParameters().getParameter(sliderId));
        fixture.editor.setHostContext(&host);
        const auto menu = menuOf(fixture, sliderId);
        EXPECT_EQ(linesOf(menu), withGeneralLines({"Reset to default", "Edit value", "-", HOST_ITEM}));
        choose(menu, HOST_ITEM);
        EXPECT_EQ(host.timesChosen(), 1);
        fixture.editor.setHostContext(nullptr);
    }
}

/// Pan offers the slider items and then the Pan law, which is disabled with a mono output.
TEST(EditorMenus, PanAddsThePanLaw)
{
    MenuFixture fixture;
    FakeHostContext host(*fixture.processor.getParameters().getParameter(PAN_ID));
    fixture.editor.setHostContext(&host);

    juce::StringArray expected {"Reset to default", "Edit value", "-", HOST_ITEM, "-"};
    expected.addArray(panLawLines(true));
    EXPECT_EQ(linesOf(menuOf(fixture, PAN_ID)), withGeneralLines(expected));

    fixture.editor.setHostContext(nullptr);
    ASSERT_TRUE(setMonoLayout(fixture.processor));
    fixture.editor.refresh();
    expected = {"Reset to default", "Edit value", "-"};
    expected.addArray(panLawLines(false));
    EXPECT_EQ(linesOf(menuOf(fixture, PAN_ID)), withGeneralLines(expected));
}

/// The crossovers offer the slider items and then Phase and Slope, and Slope is disabled in linear-phase mode.
TEST(EditorMenus, CrossoversAddPhaseAndSlope)
{
    MenuFixture fixture;
    for (const bool minimumPhase : {true, false}) {
        setPlainValue(fixture.processor, PHASE_ID, minimumPhase ? 1.0F : 0.0F);
        for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
            const auto crossoverId = crossoverParameterId(crossover);
            SCOPED_TRACE(juce::String(crossoverId) + (minimumPhase ? " minimum" : " linear"));
            FakeHostContext host(*fixture.processor.getParameters().getParameter(crossoverId));
            fixture.editor.setHostContext(&host);
            juce::StringArray expected {"Reset to default", "Edit value", "-", HOST_ITEM, "-"};
            expected.addArray(crossoverLines(minimumPhase));
            EXPECT_EQ(linesOf(menuOf(fixture, crossoverId)), withGeneralLines(expected));
            fixture.editor.setHostContext(nullptr);
        }
    }
}

/// Every parameter button, with Bypass and the band Solos, offers Reset to default
/// and then what the host offers for its parameter.
TEST(EditorMenus, ParameterButtonsOfferResetAndHostItems)
{
    MenuFixture fixture;
    for (const auto& buttonId : parameterButtonIds()) {
        SCOPED_TRACE(buttonId);
        auto& parameter = *fixture.processor.getParameters().getParameter(buttonId);
        FakeHostContext host(parameter);
        fixture.editor.setHostContext(&host);
        parameter.setValueNotifyingHost(1.0F);

        const auto menu = menuOf(fixture, buttonId);
        EXPECT_EQ(linesOf(menu), withGeneralLines({"Reset to default", "-", HOST_ITEM}));
        choose(menu, "Reset to default");

        EXPECT_FLOAT_EQ(parameter.getValue(), 0.0F);
        fixture.editor.setHostContext(nullptr);
    }
}

/// Resetting Delta while the Delta choice of Listen lights the button leaves that choice, as a click does.
TEST(EditorMenus, ResettingDeltaLeavesTheDeltaChoiceOfListen)
{
    MenuFixture fixture;
    setPlainValue(fixture.processor, LISTEN_ID, static_cast<float>(Listen::delta));
    fixture.editor.refresh();

    choose(menuOf(fixture, DELTA_ID), "Reset to default");

    EXPECT_FLOAT_EQ(plainValue(*fixture.processor.getParameters().getParameter(LISTEN_ID)), 0.0F);
    const auto* delta = control<juce::Button>(fixture.editor, DELTA_ID);
    ASSERT_NE(delta, nullptr);
    EXPECT_FALSE(delta->getToggleState());
}

/// The Bands card and the band count offer the band count, Phase, and Slope,
/// with Slope disabled in linear-phase mode.
TEST(EditorMenus, BandsCardAndBandCountOfferBandCountPhaseAndSlope)
{
    MenuFixture fixture;
    const auto card = fixture.editor.getCards()[MAIN_CARD_COUNT];
    const auto* title = control<juce::Component>(fixture.editor, "bands-title");
    const auto* bandCount = control<juce::Component>(fixture.editor, BAND_COUNT_ID);
    const auto* solo = control<juce::Component>(fixture.editor, bandSoloParameterId(0));
    ASSERT_NE(title, nullptr);
    ASSERT_NE(bandCount, nullptr);
    ASSERT_NE(solo, nullptr);
    const std::vector<juce::Point<int>> points {
        card.getTopRight().translated(-BACKGROUND_INSET, BACKGROUND_INSET),
        card.getBottomLeft().translated(BACKGROUND_INSET, -BACKGROUND_INSET),
        title->getBounds().getCentre(),
        // The name of the first band, before its Solo button.
        {card.getX() + BACKGROUND_INSET * 6, solo->getBounds().getCentreY()},
        bandCount->getBounds().getCentre(),
    };
    for (const bool minimumPhase : {true, false}) {
        setPlainValue(fixture.processor, PHASE_ID, minimumPhase ? 1.0F : 0.0F);
        for (const auto point : points) {
            SCOPED_TRACE(point.toString() + (minimumPhase ? " minimum" : " linear"));
            EXPECT_EQ(linesOf(menuAt(fixture, point)), withGeneralLines(bandLines(minimumPhase)));
        }
    }
}

/// Both peak meters and their scale offer Reset peak hold and the meter range,
/// and the reset clears the held peak of both meters.
TEST(EditorMenus, PeakMetersAndScaleOfferTheHoldAndTheRange)
{
    MenuFixture fixture;
    auto* mid = control<plugin_shared::PeakMeter>(fixture.editor, "mid-meter");
    auto* side = control<plugin_shared::PeakMeter>(fixture.editor, "side-meter");
    ASSERT_NE(mid, nullptr);
    ASSERT_NE(side, nullptr);
    const auto choices = plugin_shared::interfaceChoices();
    const auto& editorState = fixture.processor.getEditorState();
    juce::StringArray expected {"Reset peak hold"};
    expected.addArray(meterRangeLines("Meter range maximum", choices.meterTop, editorState));
    expected.addArray(meterRangeLines("Meter range minimum", choices.meterBottom, editorState));

    for (const auto* meterId : {"mid-meter", "side-meter", "peak-scale"}) {
        SCOPED_TRACE(meterId);
        mid->push(0.5F, 0.0);
        side->push(0.5F, 0.0);
        const auto menu = menuOf(fixture, meterId);
        EXPECT_EQ(linesOf(menu), withGeneralLines(expected));
        choose(menu, "Reset peak hold");
        EXPECT_FALSE(mid->heldPeakDecibels().has_value());
        EXPECT_FALSE(side->heldPeakDecibels().has_value());
    }
}

/// The scope offers its options in order on the plot, the title row, and the card,
/// and disables those that the shown display does not use.
TEST(EditorMenus, ScopeOffersItsOptions)
{
    MenuFixture fixture;
    openScope(fixture);
    auto& scope = fixture.editor.getScopeView();
    juce::StringArray expected = submenuLines("Scope layout", {"Single", "Grid"}, 0);
    expected.addArray(submenuLines("Scope placement", {"Auto", "Right", "Left", "Below", "Above"}, 0));
    expected.addArray(submenuLines(
        "Scope display", {"Lissajous", "Polar sample", "Polar level", "Mid/Side history", "Position histogram"}, 0
    ));
    expected.addArray(submenuLines("Scope rendering", {"Particles", "Solid"}, 0));
    expected.addArray(submenuLines("Scope colours", {"Level", "Frequency", "Phase"}, 0));
    expected.addArray(submenuLines("Scope trace", {"Dots", "Connected"}, 1));
    expected.addArray(submenuLines("Scope persistence", {"0.1 s", "0.3 s", "0.6 s", "1 s", "2 s", "3 s"}, 1));
    expected.addArray(submenuLines("Scope gain", {"Auto", "0 dB", "6 dB", "12 dB", "18 dB", "24 dB"}, 0));
    expected.addArray(submenuLines("Scope history span", {"5 s", "10 s", "30 s", "60 s"}, 1, false));
    expected.addArray({"Pause scope", "Show frame rate", "Hide scope"});
    const auto& content = fixture.editor.getContent();
    for (const auto point :
         {
             content.getLocalArea(&scope.getPlot(), scope.getPlot().getLocalBounds()).getCentre(),
             content.getLocalArea(&scope, scope.findChildWithID("scope-display")->getBounds()).getCentre(),
             scope.getBounds().getTopLeft().translated(BACKGROUND_INSET, BACKGROUND_INSET * 2),
         })
    {
        SCOPED_TRACE(point.toString());
        EXPECT_EQ(linesOf(menuAt(fixture, point)), withGeneralLines(expected));
    }
}

/// The Colours and Rendering buttons of the scope list their own options, and a press for the menu does not cycle them.
TEST(EditorMenus, ScopeButtonsListTheirChoices)
{
    MenuFixture fixture;
    openScope(fixture);
    auto& scope = fixture.editor.getScopeView();
    const auto& state = fixture.processor.getEditorState();
    const auto menuOfButton = [&fixture, &scope](const juce::Component& button) {
        return menuAt(fixture, fixture.editor.getContent().getLocalArea(&scope, button.getBounds()).getCentre());
    };
    const auto colours = menuOfButton(scope.getColoursButton());
    EXPECT_EQ(linesOf(colours), withGeneralLines({"Level *", "Frequency", "Phase"}));
    EXPECT_EQ(state.getProperty(SCOPE_COLOURS_PROPERTY).toString(), "level");
    choose(colours, "Phase");
    EXPECT_EQ(state.getProperty(SCOPE_COLOURS_PROPERTY).toString(), "phase");
    const auto rendering = menuOfButton(scope.getRenderingButton());
    EXPECT_EQ(linesOf(rendering), withGeneralLines({"Particles *", "Solid"}));
    choose(rendering, "Solid");
    EXPECT_EQ(state.getProperty(SCOPE_RENDERING_PROPERTY).toString(), "solid");
}

/// A right click where no element has a section shows Theme, Editor scale, and Settings alone,
/// and its Settings item opens Settings, keeping them open when they already are.
TEST(EditorMenus, EmptyContentOffersOnlyTheGeneralSection)
{
    MenuFixture fixture;
    const auto cards = fixture.editor.getCards();
    ASSERT_EQ(cards.size(), CARD_COUNT);
    const std::vector<juce::Point<int>> points {
        {BACKGROUND_INSET, BACKGROUND_INSET},
        cards[0].getBottomLeft().translated(BACKGROUND_INSET, -BACKGROUND_INSET),
        cards[MAIN_CARD_COUNT - 1].getBottomRight().translated(-BACKGROUND_INSET, -BACKGROUND_INSET),
        cards[MAIN_CARD_COUNT + 1].getBottomLeft().translated(BACKGROUND_INSET, -BACKGROUND_INSET),
    };
    for (const auto point : points) {
        SCOPED_TRACE(point.toString());
        EXPECT_EQ(linesOf(menuAt(fixture, point)), generalLines());
    }

    const auto menu = menuAt(fixture, points.front());
    choose(menu, "Settings...");
    EXPECT_TRUE(fixture.editor.getSettingsPanel().has_value());
    choose(menu, "Settings...");
    EXPECT_TRUE(fixture.editor.getSettingsPanel().has_value());
}

/// Choosing Pan law, Phase, Slope, or a band count changes its parameter as one undo step,
/// and open Settings show the new value.
TEST(EditorMenus, ChoicesChangeTheirParameterAsOneUndoStepAndShowInSettings)
{
    for (const auto& [elementId, path, parameterId, value] :
         {
             SubmenuChoice {.elementId = PAN_ID, .path = "Pan law/Balance", .parameterId = PAN_LAW_ID, .value = 1.0F},
             SubmenuChoice {
                 .elementId = "crossover1",
                 .path = "Crossover phase/Linear",
                 .parameterId = PHASE_ID,
                 .value = 0.0F,
             },
             SubmenuChoice {
                 .elementId = "crossover2",
                 .path = "Crossover slope/48 dB/oct",
                 .parameterId = SLOPE_ID,
                 .value = 1.0F,
             },
             SubmenuChoice {
                 .elementId = BAND_COUNT_ID,
                 .path = "Band count/2",
                 .parameterId = BAND_COUNT_ID,
                 .value = 0.0F,
             },
         })
    {
        SCOPED_TRACE(path);
        MenuFixture fixture;
        auto& history = fixture.processor.getHistory();
        const auto& parameter = *fixture.processor.getParameters().getParameter(parameterId);
        const float before = plainValue(parameter);
        const auto menu = menuOf(fixture, elementId);
        // Settings offer every choice but the band count, which the editor itself shows.
        const bool inSettings = juce::String(parameterId) != BAND_COUNT_ID;
        const auto* shown
            = inSettings ? settingsControl<plugin_shared::RadioChoice>(fixture.editor, parameterId) : nullptr;
        ASSERT_EQ(shown != nullptr, inSettings);
        ASSERT_FALSE(history.canUndo());

        choose(menu, path);

        EXPECT_FLOAT_EQ(plainValue(parameter), value);
        fixture.editor.refresh();
        if (shown != nullptr) {
            EXPECT_EQ(shown->selectedIndex(), static_cast<std::size_t>(value));
        } else {
            EXPECT_EQ(fixture.editor.shownBandCount(), 2);
        }
        ASSERT_TRUE(history.undo());
        EXPECT_FLOAT_EQ(plainValue(parameter), before);
        EXPECT_FALSE(history.canUndo());
    }
}

/// A right click on a switch or a Solo button opens its menu and changes no parameter,
/// whether the switch is off or on, while a left click toggles it.
TEST(EditorMenus, PopupPressesOnParameterButtonsChangeNoParameter)
{
    MenuFixture fixture;
    for (const auto& buttonId : parameterButtonIds()) {
        auto& parameter = *fixture.processor.getParameters().getParameter(buttonId);
        const auto* button = control<juce::Button>(fixture.editor, buttonId);
        ASSERT_NE(button, nullptr) << buttonId;
        const auto centre = button->getBounds().getCentre();
        for (const float value : {0.0F, 1.0F}) {
            for (const auto modifiers : popupPresses()) {
                SCOPED_TRACE(buttonId + " at " + juce::String(value));
                parameter.setValueNotifyingHost(value);
                fixture.menus.clear();

                clickAt(fixture, centre, modifiers);

                EXPECT_EQ(fixture.menus.size(), 1U);
                EXPECT_FLOAT_EQ(parameter.getValue(), value);
                EXPECT_EQ(button->getToggleState(), value >= 0.5F);
                EXPECT_FALSE(fixture.processor.getHistory().canUndo());
            }
        }
        parameter.setValueNotifyingHost(0.0F);
        clickAt(fixture, centre, juce::ModifierKeys(juce::ModifierKeys::leftButtonModifier));
        EXPECT_FLOAT_EQ(parameter.getValue(), 1.0F) << buttonId;
        ASSERT_TRUE(fixture.processor.getHistory().undo());
    }
}

/// Shift+F10 reaches the editor from the focused control and opens that control's menu,
/// a focused text entry keeps the key, and the command shortcuts work beside it.
TEST(EditorMenus, ShiftF10OpensTheMenuOfTheFocusedControl)
{
    MenuFixture fixture;
    auto& editor = fixture.editor;
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* peer = editor.getPeer();
    ASSERT_NE(peer, nullptr);
    const juce::KeyPress shiftF10(juce::KeyPress::F10Key, juce::ModifierKeys::shiftModifier, 0);
    auto* mid = control<plugin_shared::ControlSlider>(editor, MID_ID);
    auto* bypass = control<juce::Button>(editor, BYPASS_ID);
    auto* bandCount = control<plugin_shared::RadioChoice>(editor, BAND_COUNT_ID);
    ASSERT_NE(mid, nullptr);
    ASSERT_NE(bypass, nullptr);
    ASSERT_NE(bandCount, nullptr);

    for (const auto& [focused, section] :
         {
             std::pair<juce::Component*, juce::StringArray> {mid, {"Reset to default", "Edit value"}},
             std::pair<juce::Component*, juce::StringArray> {bypass, {"Reset to default"}},
             std::pair<juce::Component*, juce::StringArray> {&bandCount->option(2), bandLines(true)},
         })
    {
        focused->grabKeyboardFocus();
        ASSERT_TRUE(focused->hasKeyboardFocus(false));
        fixture.menus.clear();
        EXPECT_TRUE(peer->handleKeyPress(shiftF10));
        ASSERT_EQ(fixture.menus.size(), 1U);
        EXPECT_EQ(linesOf(fixture.menus.back()), withGeneralLines(section));
    }

    const auto& bypassParameter = *fixture.processor.getParameters().getParameter(BYPASS_ID);
    bypass->grabKeyboardFocus();
    ASSERT_TRUE(peer->handleKeyPress(juce::KeyPress('b', juce::ModifierKeys::commandModifier, 0)));
    EXPECT_FLOAT_EQ(bypassParameter.getValue(), 1.0F);
    ASSERT_TRUE(peer->handleKeyPress(juce::KeyPress('z', juce::ModifierKeys::commandModifier, 0)));
    EXPECT_FLOAT_EQ(bypassParameter.getValue(), 0.0F);

    fixture.menus.clear();
    mid->grabKeyboardFocus();
    ASSERT_TRUE(mid->keyPressed(juce::KeyPress(juce::KeyPress::returnKey)));
    const auto* entry = dynamic_cast<juce::TextEditor*>(juce::Component::getCurrentlyFocusedComponent());
    ASSERT_NE(entry, nullptr);
    peer->handleKeyPress(shiftF10);
    EXPECT_TRUE(fixture.menus.empty());
}
}  // namespace esgrove::ms_control::test
