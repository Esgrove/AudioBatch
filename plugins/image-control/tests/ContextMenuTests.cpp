/// Tests the context menu router and item builders that both plugins share,
/// with ImageControl's processor, a bare editor, and a presenter that keeps the menus instead of showing them.
/// Pointer events reach a component before the router, in the order JUCE delivers them to a mouse listener.

#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "shared/state/ParameterHistory.h"
#include "shared/ui/ContextMenu.h"
#include "shared/ui/EditorScale.h"
#include "shared/ui/SettingsChoices.h"
#include "tests/ViewInteractionTestSupport.h"
#include "ui/SettingsChoices.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <functional>
#include <memory>
#include <tuple>
#include <utility>
#include <vector>

namespace esgrove::image_control::test
{
namespace
{
/// Side of the test editor and its components, in pixels.
constexpr int EDITOR_SIZE {200};
/// Label of the item a test section adds first.
constexpr auto PANEL_ACTION {"Panel action"};
/// Label of the item of the fake host menu.
constexpr auto HOST_ITEM {"Show automation"};

/// One item of a menu and the path that names it, "name/item" for an item of a submenu.
struct MenuLine {
    /// Text of the item, after the name of its submenu.
    juce::String path;
    /// A copy of the item.
    juce::PopupMenu::Item item;
};

/// A host menu with one item, which reports each time it is chosen.
class FakeHostMenu final : public juce::HostProvidedContextMenu
{
public:
    /// Calls the given function each time the item is chosen.
    explicit FakeHostMenu(std::function<void()> itemChosen) : onChosen(std::move(itemChosen)) {}

    /// Returns the one item of the host.
    [[nodiscard]] juce::PopupMenu getEquivalentPopupMenu() const override
    {
        juce::PopupMenu menu;
        menu.addItem(HOST_ITEM, onChosen);
        return menu;
    }

    /// The router only reads the equivalent menu.
    void showNativeMenu(juce::Point<int> /*position*/) const override {}

private:
    /// Called when the item is chosen.
    std::function<void()> onChosen;
};

/// A host context that has a menu for one parameter and none for any other.
class FakeHostContext final : public juce::AudioProcessorEditorHostContext
{
public:
    /// Offers a menu for the given parameter.
    explicit FakeHostContext(const juce::AudioProcessorParameter& offered) : parameter(&offered) {}

    /// Returns the menu of the offered parameter.
    [[nodiscard]] std::unique_ptr<juce::HostProvidedContextMenu> getContextMenuForParameter(
        const juce::AudioProcessorParameter* requested
    ) const override
    {
        if (requested != parameter) {
            return nullptr;
        }
        return std::make_unique<FakeHostMenu>([this] { ++chosen; });
    }

    /// Returns the number of times the host item was chosen.
    [[nodiscard]] int timesChosen() const
    {
        return chosen;
    }

private:
    /// The one parameter the host has a menu for, which the processor owns and which outlives the context.
    const juce::AudioProcessorParameter* parameter;
    /// Number of times the host item was chosen, counted from the const menu request.
    mutable int chosen {0};
};

/// An editor with a registered panel that holds a label, a toggle button, and a text editor,
/// and a plain component outside the panel. Menus are kept instead of shown.
class MenuEditor final : public juce::AudioProcessorEditor
{
public:
    /// Registers the panel with an action, the crossover Phase, the Delta toggle, the frame rate toggle,
    /// and the host items of Delta.
    explicit MenuEditor(ImageControlProcessor& owner) :
        AudioProcessorEditor(owner),
        router(
            *this,
            content,
            owner,
            [this] { ++settingsOpened; },
            [this](juce::PopupMenu menu, const juce::PopupMenu::Options&) { menus.push_back(std::move(menu)); },
            [this] { return menuKeyIsDown; }
        )
    {
        addAndMakeVisible(content);
        content.addAndMakeVisible(panel);
        content.addAndMakeVisible(outside);
        panel.addAndMakeVisible(label);
        panel.addAndMakeVisible(toggle);
        panel.addAndMakeVisible(text);
        for (auto* component : {&content, &panel}) {
            component->setSize(EDITOR_SIZE, EDITOR_SIZE);
        }
        toggle.setClickingTogglesState(true);
        setSize(EDITOR_SIZE, EDITOR_SIZE);
        router.addSection(panel, [this](plugin_shared::ContextMenuBuilder& builder) {
            builder.addAction(PANEL_ACTION, [this] { ++actionsRun; });
            builder.addParameterChoice(crossoverChoices().front());
            builder.addParameterToggle(DELTA_ID, "Delta");
            builder.addStateToggle(displayToggles().frameRate);
            builder.addHostItems(DELTA_ID);
        });
    }

    /// Editor content the router listens on.
    juce::Component content;
    /// The registered element.
    juce::Component panel;
    /// A component without a section.
    juce::Component outside;
    /// A nested child of the registered element.
    juce::Label label;
    /// A button under the pointer.
    juce::ToggleButton toggle;
    /// A component with a menu of its own.
    juce::TextEditor text;

    /// The menus the router presented.
    std::vector<juce::PopupMenu> menus;
    /// Number of times a menu item opened Settings.
    int settingsOpened {0};
    /// Number of times the panel's action ran.
    int actionsRun {0};
    /// What the router reads as the state of the Windows menu key.
    bool menuKeyIsDown {false};

    /// The router under test, destroyed before the content.
    plugin_shared::ContextMenuRouter router;
};

/// Returns the items of a menu in order, with those of its submenus in place of each submenu.
/// The menus of the router nest one level.
std::vector<MenuLine> itemsOf(const juce::PopupMenu& menu)
{
    std::vector<MenuLine> lines;
    for (juce::PopupMenu::MenuItemIterator iterator(menu); iterator.next();) {
        const auto& item = iterator.getItem();
        if (item.subMenu == nullptr) {
            lines.push_back({.path = item.isSeparator ? juce::String("-") : item.text, .item = item});
            continue;
        }
        for (juce::PopupMenu::MenuItemIterator nested(*item.subMenu); nested.next();) {
            lines.push_back({.path = item.text + "/" + nested.getItem().text, .item = nested.getItem()});
        }
    }
    return lines;
}

/// Returns one line for each item of a menu, with ticked items ending in " *".
juce::StringArray linesOf(const juce::PopupMenu& menu)
{
    juce::StringArray lines;
    for (const auto& [path, item] : itemsOf(menu)) {
        lines.add(path + (item.isTicked ? " *" : ""));
    }
    return lines;
}

/// Runs the item with the given path, as choosing it does. A missing item fails the test.
void choose(const juce::PopupMenu& menu, const juce::String& path)
{
    for (const auto& line : itemsOf(menu)) {
        if (line.path == path) {
            ASSERT_TRUE(line.item.action) << path;
            line.item.action();
            return;
        }
    }
    ADD_FAILURE() << "No menu item " << path;
}

/// Runs every item of a menu and its submenus.
void chooseEverything(const juce::PopupMenu& menu)
{
    for (juce::PopupMenu::MenuItemIterator iterator(menu, true); iterator.next();) {
        if (const auto& item = iterator.getItem(); item.action) {
            item.action();
        }
    }
}

/// Returns the modifiers of the presses that open a context menu on this platform.
std::vector<juce::ModifierKeys> popupPresses()
{
    std::vector<juce::ModifierKeys> presses {juce::ModifierKeys(juce::ModifierKeys::rightButtonModifier)};
#if JUCE_MAC
    presses.emplace_back(juce::ModifierKeys::leftButtonModifier | juce::ModifierKeys::ctrlModifier);
#endif
    return presses;
}

/// Delivers one press, to the component and then to the router.
void press(MenuEditor& editor, juce::Component& component, const juce::ModifierKeys modifiers)
{
    const auto event = mouseEvent(component, {}, {}, modifiers);
    component.mouseDown(event);
    editor.router.mouseDown(event);
}

/// Releases a press, to the component. The router takes no action on a release.
void release(juce::Component& component, const juce::ModifierKeys modifiers)
{
    component.mouseUp(mouseEvent(component, {}, {}, modifiers));
}

/// Returns the lines of the general section of a new instance.
juce::StringArray generalLines()
{
    return {
        "Theme/Dark *",
        "Theme/Light",
        "Editor scale/100% *",
        "Editor scale/125%",
        "Editor scale/150%",
        "Editor scale/200%",
        "Settings...",
    };
}

/// Returns the lines of the panel's section of a new instance, without host items.
juce::StringArray panelLines()
{
    return {
        PANEL_ACTION,
        "Crossover Phase/Linear *",
        "Crossover Phase/Minimum",
        "Delta",
        displayToggles().frameRate.label,
    };
}

/// Returns the menu of a popup press on the panel's label, or an empty menu when there is none.
juce::PopupMenu panelMenu(MenuEditor& editor)
{
    editor.menus.clear();
    press(editor, editor.label, popupPresses().front());
    EXPECT_EQ(editor.menus.size(), 1U);
    return editor.menus.empty() ? juce::PopupMenu() : editor.menus.back();
}
}  // namespace

/// A popup press on a nested child of a registered component builds that component's section,
/// then the general one. A press elsewhere builds only the general section, and a left press builds nothing.
TEST(ContextMenu, PopupPressBuildsTheSectionOfTheRegisteredAncestorThenTheGeneralOne)
{
    ImageControlProcessor processor;
    MenuEditor editor(processor);

    for (const auto modifiers : popupPresses()) {
        editor.menus.clear();
        press(editor, editor.label, modifiers);
        ASSERT_EQ(editor.menus.size(), 1U);
        auto expected = panelLines();
        expected.add("-");
        expected.addArray(generalLines());
        EXPECT_EQ(linesOf(editor.menus.back()), expected);
    }

    editor.menus.clear();
    press(editor, editor.outside, popupPresses().front());
    ASSERT_EQ(editor.menus.size(), 1U);
    EXPECT_EQ(linesOf(editor.menus.back()), generalLines());

    editor.menus.clear();
    press(editor, editor.label, juce::ModifierKeys(juce::ModifierKeys::leftButtonModifier));
    EXPECT_TRUE(editor.menus.empty());
}

/// The nearest registered ancestor wins, and registering an element again replaces its section.
TEST(ContextMenu, NearestRegisteredElementProvidesTheSection)
{
    ImageControlProcessor processor;
    MenuEditor editor(processor);
    editor.router.addSection(editor.label, [](plugin_shared::ContextMenuBuilder& builder) {
        builder.addAction("First", [] {});
    });
    editor.router.addSection(editor.label, [](plugin_shared::ContextMenuBuilder& builder) {
        builder.addAction("Label action", [] {});
    });

    const auto lines = linesOf(panelMenu(editor));

    EXPECT_EQ(lines[0], "Label action");
    EXPECT_FALSE(lines.contains("First"));
    EXPECT_FALSE(lines.contains(PANEL_ACTION));
}

/// A popup press on a text editor, or on a component inside it, leaves the text editor its own menu.
/// Only the router gets the press, because the text editor would open its own menu window.
TEST(ContextMenu, PopupPressOnATextEditorBuildsNoMenu)
{
    ImageControlProcessor processor;
    MenuEditor editor(processor);
    ASSERT_GT(editor.text.getNumChildComponents(), 0);

    for (auto* target : {static_cast<juce::Component*>(&editor.text), editor.text.getChildComponent(0)}) {
        editor.router.mouseDown(mouseEvent(*target, {}, {}, popupPresses().front()));
    }

    EXPECT_TRUE(editor.menus.empty());
    EXPECT_FALSE(
        editor.router.keyPressed({juce::KeyPress::F10Key, juce::ModifierKeys::shiftModifier, 0}, &editor.text)
    );
    editor.menuKeyIsDown = true;
    EXPECT_FALSE(editor.router.keyStateChanged(true, &editor.text));
    editor.menuKeyIsDown = false;
    EXPECT_FALSE(editor.router.keyStateChanged(false, &editor.text));
    EXPECT_TRUE(editor.menus.empty());
}

/// Shift+F10 builds the menu of the focused element, and other keys are left to the editor.
TEST(ContextMenu, ShiftF10BuildsTheMenuOfTheFocusedElement)
{
    ImageControlProcessor processor;
    MenuEditor editor(processor);

    EXPECT_FALSE(editor.router.keyPressed(juce::KeyPress(juce::KeyPress::F10Key), &editor.label));
    EXPECT_TRUE(editor.menus.empty());

    const juce::KeyPress shiftF10(juce::KeyPress::F10Key, juce::ModifierKeys::shiftModifier, 0);
    EXPECT_TRUE(editor.router.keyPressed(shiftF10, &editor.toggle));
    ASSERT_EQ(editor.menus.size(), 1U);
    EXPECT_EQ(linesOf(editor.menus.back())[0], PANEL_ACTION);

    EXPECT_TRUE(editor.router.keyPressed(shiftF10, nullptr));
    ASSERT_EQ(editor.menus.size(), 2U);
    EXPECT_EQ(linesOf(editor.menus.back()), generalLines());
}

/// The menu key opens the menu of the focused element when it is released, once for each press,
/// from the key state changes that are all JUCE's Windows peer reports for it.
TEST(ContextMenu, MenuKeyReleaseBuildsTheMenuOfTheFocusedElement)
{
    ImageControlProcessor processor;
    MenuEditor editor(processor);

    // Another key changes nothing.
    EXPECT_FALSE(editor.router.keyStateChanged(true, &editor.toggle));
    EXPECT_FALSE(editor.router.keyStateChanged(false, &editor.toggle));

    editor.menuKeyIsDown = true;
    EXPECT_TRUE(editor.router.keyStateChanged(true, &editor.toggle));
    // The key repeats while held, and another key can be released meanwhile.
    EXPECT_TRUE(editor.router.keyStateChanged(true, &editor.toggle));
    EXPECT_FALSE(editor.router.keyStateChanged(false, &editor.toggle));
    EXPECT_TRUE(editor.menus.empty());
    editor.menuKeyIsDown = false;
    EXPECT_TRUE(editor.router.keyStateChanged(false, &editor.toggle));
    ASSERT_EQ(editor.menus.size(), 1U);
    EXPECT_EQ(linesOf(editor.menus.back())[0], PANEL_ACTION);
    EXPECT_FALSE(editor.router.keyStateChanged(false, &editor.toggle));

    // A release that went elsewhere does not open a menu at the next key.
    editor.menuKeyIsDown = true;
    EXPECT_TRUE(editor.router.keyStateChanged(true, &editor.toggle));
    editor.menuKeyIsDown = false;
    EXPECT_FALSE(editor.router.keyStateChanged(true, &editor.toggle));
    EXPECT_FALSE(editor.router.keyStateChanged(false, &editor.toggle));
    EXPECT_EQ(editor.menus.size(), 1U);
}

/// A press that opens the menu does not click the button under it, also when the pointer moves before the release,
/// while a left click still toggles it.
TEST(ContextMenu, PopupPressDoesNotClickTheButtonUnderIt)
{
    ImageControlProcessor processor;
    MenuEditor editor(processor);
    const juce::ModifierKeys leftButton(juce::ModifierKeys::leftButtonModifier);

    for (const bool dragged : {false, true}) {
        for (const auto modifiers : popupPresses()) {
            for (const bool initiallyOn : {false, true}) {
                editor.toggle.setToggleState(initiallyOn, juce::dontSendNotification);
                press(editor, editor.toggle, modifiers);
                if (dragged) {
                    const auto event = mouseEvent(editor.toggle, {1.0F, 1.0F}, {}, modifiers);
                    static_cast<juce::Component&>(editor.toggle).mouseDrag(event);
                    // A drag over the button presses it again, which needs a pointer that only a window has.
                    editor.toggle.setState(juce::Button::buttonDown);
                    editor.router.mouseDrag(event);
                }
                release(editor.toggle, modifiers);
                EXPECT_EQ(editor.toggle.getToggleState(), initiallyOn) << "dragged " << dragged;
            }
        }
    }

    editor.toggle.setToggleState(false, juce::dontSendNotification);
    press(editor, editor.toggle, leftButton);
    release(editor.toggle, leftButton);
    EXPECT_TRUE(editor.toggle.getToggleState());

    // A left drag after a popup press is an ordinary gesture again.
    press(editor, editor.toggle, leftButton);
    editor.toggle.setState(juce::Button::buttonDown);
    editor.router.mouseDrag(mouseEvent(editor.toggle, {1.0F, 1.0F}, {}, leftButton));
    release(editor.toggle, leftButton);
    EXPECT_FALSE(editor.toggle.getToggleState());
}

/// Parameter items tick the current values, and choosing one makes exactly one undo step with a host gesture,
/// which undo reverts.
TEST(ContextMenu, ParameterItemsMakeOneUndoStepWithAHostGesture)
{
    ImageControlProcessor processor;
    MenuEditor editor(processor);
    auto& history = processor.getHistory();
    auto& phase = *processor.getParameters().getParameter(PHASE_ID);
    auto& delta = *processor.getParameters().getParameter(DELTA_ID);
    const float linear = phase.getValue();

    for (const auto& [parameter, path, expected] :
         {std::tuple {&phase, "Crossover Phase/Minimum", 1.0F - linear}, std::tuple {&delta, "Delta", 1.0F}})
    {
        const float before = parameter->getValue();
        GestureCounter gestures;
        parameter->addListener(&gestures);
        ASSERT_FALSE(history.canUndo());

        choose(panelMenu(editor), path);

        EXPECT_FLOAT_EQ(parameter->getValue(), expected) << path;
        EXPECT_EQ(gestures.events, (std::vector<bool> {true, false})) << path;
        EXPECT_TRUE(linesOf(panelMenu(editor)).contains(juce::String(path) + " *")) << path;
        ASSERT_TRUE(history.undo());
        EXPECT_FLOAT_EQ(parameter->getValue(), before) << path;
        EXPECT_FALSE(history.canUndo()) << path;
        parameter->removeListener(&gestures);
    }

    // A ticked toggle turns off, and choosing the ticked option of a choice writes nothing.
    delta.setValueNotifyingHost(1.0F);
    choose(panelMenu(editor), "Delta");
    EXPECT_FLOAT_EQ(delta.getValue(), 0.0F);
    ASSERT_TRUE(history.undo());
    GestureCounter gestures;
    phase.addListener(&gestures);
    choose(panelMenu(editor), "Crossover Phase/Linear");
    EXPECT_TRUE(gestures.events.empty());
    EXPECT_FALSE(history.canUndo());
    phase.removeListener(&gestures);
}

/// Editor state items change the editor state without an undo step, and the other items run their actions.
TEST(ContextMenu, EditorStateAndActionItemsAreNotUndoable)
{
    ImageControlProcessor processor;
    MenuEditor editor(processor);
    const auto frameRate = displayToggles().frameRate;
    const auto& state = processor.getEditorState();

    choose(panelMenu(editor), frameRate.label);
    EXPECT_TRUE(plugin_shared::settingsToggleState(frameRate, state));
    EXPECT_TRUE(linesOf(panelMenu(editor)).contains(frameRate.label + " *"));
    choose(panelMenu(editor), frameRate.label);
    EXPECT_FALSE(plugin_shared::settingsToggleState(frameRate, state));

    choose(panelMenu(editor), "Editor scale/150%");
    EXPECT_EQ(static_cast<int>(state.getProperty(plugin_shared::EDITOR_SCALE_PROPERTY)), 150);
    EXPECT_TRUE(linesOf(panelMenu(editor)).contains("Editor scale/150% *"));

    choose(panelMenu(editor), "Settings...");
    choose(panelMenu(editor), PANEL_ACTION);
    EXPECT_EQ(editor.settingsOpened, 1);
    EXPECT_EQ(editor.actionsRun, 1);
    EXPECT_FALSE(processor.getHistory().canUndo());
}

/// The items of a host menu for the parameter follow a separator, and nothing is added without one.
TEST(ContextMenu, HostItemsFollowTheElementItemsWhenTheHostHasAMenu)
{
    ImageControlProcessor processor;
    MenuEditor editor(processor);
    auto expected = panelLines();
    expected.add("-");
    expected.addArray(generalLines());

    EXPECT_EQ(linesOf(panelMenu(editor)), expected);

    FakeHostContext otherParameter(*processor.getParameters().getParameter(BYPASS_ID));
    editor.setHostContext(&otherParameter);
    EXPECT_EQ(linesOf(panelMenu(editor)), expected);

    FakeHostContext host(*processor.getParameters().getParameter(DELTA_ID));
    editor.setHostContext(&host);
    auto withHost = panelLines();
    withHost.addArray(juce::StringArray {"-", HOST_ITEM, "-"});
    withHost.addArray(generalLines());
    const auto menu = panelMenu(editor);
    EXPECT_EQ(linesOf(menu), withHost);
    choose(menu, HOST_ITEM);
    EXPECT_EQ(host.timesChosen(), 1);
    editor.setHostContext(nullptr);
}

/// Choosing any item after its element or its editor is destroyed does nothing.
TEST(ContextMenu, ItemsDoNothingOnceTheElementOrEditorIsDestroyed)
{
    ImageControlProcessor processor;
    FakeHostContext host(*processor.getParameters().getParameter(DELTA_ID));
    auto editor = std::make_unique<MenuEditor>(processor);
    editor->setHostContext(&host);
    const auto& state = processor.getEditorState();

    auto element = std::make_unique<juce::Component>();
    int elementActions = 0;
    editor->content.addAndMakeVisible(*element);
    editor->router.addSection(*element, [&elementActions](plugin_shared::ContextMenuBuilder& builder) {
        builder.addAction("Element action", [&elementActions] { ++elementActions; });
    });
    press(*editor, *element, popupPresses().front());
    ASSERT_EQ(editor->menus.size(), 1U);
    const auto elementMenu = editor->menus.back();
    element.reset();
    choose(elementMenu, "Element action");
    EXPECT_EQ(elementActions, 0);

    const auto menu = panelMenu(*editor);
    const auto snapshot = processor.getSoundSnapshot();
    const auto delta = processor.getParameters().getParameter(DELTA_ID)->getValue();
    const auto properties = state.toXmlString();
    editor.reset();

    chooseEverything(menu);

    EXPECT_EQ(host.timesChosen(), 0);
    EXPECT_EQ(processor.getSoundSnapshot(), snapshot);
    EXPECT_FLOAT_EQ(processor.getParameters().getParameter(DELTA_ID)->getValue(), delta);
    EXPECT_EQ(state.toXmlString(), properties);
    EXPECT_FALSE(processor.getHistory().canUndo());
}
}  // namespace esgrove::image_control::test
