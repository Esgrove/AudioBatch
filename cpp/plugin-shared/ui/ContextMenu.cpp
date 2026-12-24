/// Implements ContextMenuRouter and ContextMenuBuilder:
/// finding the section of the element under the pointer or with the focus, adding the general section,
/// and the items that edit parameters and editor settings or show what the host offers for a parameter.

#include "plugin-shared/ui/ContextMenu.h"

#include "plugin-shared/state/EditableProcessor.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "plugin-shared/ui/SettingsControls.h"

#include <algorithm>
#include <cmath>
#include <concepts>
#include <cstddef>
#include <functional>
#include <optional>
#include <utility>

namespace esgrove::plugin_shared
{
namespace
{
/// Maximum parameter-name length used for local history descriptions.
constexpr int HISTORY_PARAMETER_NAME_LENGTH {128};

#if JUCE_WINDOWS
/// Key code of the Windows menu key: VK_APPS with the flag JUCE sets in the key codes of extended keys.
constexpr int MENU_KEY_CODE {0x1005D};
#endif

/// Writes a normalised parameter value as one local history edit with a balanced host gesture,
/// and writes nothing for the current value.
/// A host that restores state from inside the gesture cancels the write and the edit.
void editParameter(juce::RangedAudioParameter& parameter, ParameterHistory& history, const float value)
{
    if (juce::exactlyEqual(parameter.getValue(), value)) {
        return;
    }
    const auto generation = history.generation();
    history.beginEdit(parameter.getName(HISTORY_PARAMETER_NAME_LENGTH));
    history.touch(parameter.paramID);
    parameter.beginChangeGesture();
    if (generation == history.generation()) {
        parameter.setValueNotifyingHost(value);
    }
    parameter.endChangeGesture();
    if (generation == history.generation()) {
        history.endEdit();
    }
}

/// Returns whether the component is a text editor or part of one, which has a context menu of its own.
bool isPartOfTextEditor(const juce::Component* component)
{
    for (; component != nullptr; component = component->getParentComponent()) {
        if (dynamic_cast<const juce::TextEditor*>(component) != nullptr) {
            return true;
        }
    }
    return false;
}
}  // namespace

/// Returns whether the Windows menu key is held. Other platforms have no menu key.
bool isMenuKeyDown()
{
#if JUCE_WINDOWS
    return juce::KeyPress::isKeyCurrentlyDown(MENU_KEY_CODE);
#else
    return false;
#endif
}

/// Shows a menu without blocking. The chosen item runs its own action.
void showContextMenu(juce::PopupMenu menu, const juce::PopupMenu::Options& options)
{
    menu.showMenuAsync(options);
}

/// Keeps references to what the items of one section are added to and act on.
ContextMenuBuilder::ContextMenuBuilder(
    juce::PopupMenu& target,
    juce::AudioProcessorEditor& owner,
    juce::Component& sectionElement,
    EditableProcessor& editedProcessor,
    const std::optional<juce::Point<float>> pressedAt
) :
    menu(target),
    editor(owner),
    element(sectionElement),
    processor(editedProcessor),
    pressPosition(pressedAt)
{}

/// Returns where the press that opened the menu was, so a section can offer the actions of what is under it.
std::optional<juce::Point<float>> ContextMenuBuilder::getPressPosition() const
{
    return pressPosition;
}

/// Wraps an action so that it runs only while the editor and the element of the section exist.
template<std::invocable Action>
std::function<void()> ContextMenuBuilder::guarded(Action action) const
{
    const juce::Component::SafePointer<juce::Component> safeEditor(&editor);
    const juce::Component::SafePointer<juce::Component> safeElement(&element);
    return [safeEditor, safeElement, chosen = std::move(action)] {
        if (safeEditor != nullptr && safeElement != nullptr) {
            chosen();
        }
    };
}

/// Adds an item that runs an action.
void ContextMenuBuilder::addAction(const juce::String& label, std::function<void()> action)
{
    menu.addItem(label, guarded(std::move(action)));
}

/// Appends the host's own items for a parameter after a separator, when the host has a menu for it.
/// Their actions are guarded like every other item, since the host's menu belongs to the editor's view.
void ContextMenuBuilder::addHostItems(const juce::String& parameterId)
{
    const auto* context = editor.getHostContext();
    if (context == nullptr) {
        return;
    }
    const auto hostMenu = context->getContextMenuForParameter(processor.getParameters().getParameter(parameterId));
    if (hostMenu == nullptr) {
        return;
    }
    auto items = hostMenu->getEquivalentPopupMenu();
    guardActions(items);
    menu.addSeparator();
    for (juce::PopupMenu::MenuItemIterator iterator(items); iterator.next();) {
        menu.addItem(iterator.getItem());
    }
}

/// Adds one item for each option of an editor setting, ticking the current one.
void ContextMenuBuilder::addOptionsTo(juce::PopupMenu& target, const SettingsChoice& choice) const
{
    auto& state = processor.getEditorState();
    const auto selected = choice.selectedIndex(state);
    for (std::size_t index = 0; index < choice.options.size(); ++index) {
        target.addItem(choice.options.at(index).label, true, index == selected, guarded([choice, &state, index] {
                           applySettingsChoice(choice, state, index);
                       }));
    }
}

/// Guards every action of a menu that the builder did not create, including those of its submenus.
void ContextMenuBuilder::guardActions(juce::PopupMenu& items) const
{
    for (juce::PopupMenu::MenuItemIterator iterator(items, true); iterator.next();) {
        if (auto& item = iterator.getItem(); item.action) {
            item.action = guarded(std::move(item.action));
        }
    }
}

/// Adds a submenu with the options of a choice parameter, ticking the current one.
/// Choosing another is one undo step, as in the Processing section of Settings.
/// A disabled submenu cannot be opened, for a parameter without an effect.
void ContextMenuBuilder::addParameterChoice(const ProcessingChoice& choice, const bool enabled)
{
    auto& parameter = *processor.getParameters().getParameter(choice.parameterId);
    auto& history = processor.getHistory();
    const auto selected = std::lround(parameter.convertFrom0to1(parameter.getValue()));
    juce::PopupMenu options;
    for (int index = 0; index < choice.options.size(); ++index) {
        const float value = parameter.convertTo0to1(static_cast<float>(index));
        options.addItem(choice.options[index], true, index == selected, guarded([&parameter, &history, value] {
                            editParameter(parameter, history, value);
                        }));
    }
    menu.addSubMenu(choice.title, options, enabled);
}

/// Adds an item ticked while a switch parameter is on.
/// Choosing it is one undo step that sets the opposite of what the menu showed.
void ContextMenuBuilder::addParameterToggle(const juce::String& parameterId, const juce::String& label)
{
    auto& parameter = *processor.getParameters().getParameter(parameterId);
    auto& history = processor.getHistory();
    const bool enabled = parameter.getValue() >= 0.5F;
    menu.addItem(label, true, enabled, guarded([&parameter, &history, enabled] {
                     editParameter(parameter, history, enabled ? 0.0F : 1.0F);
                 }));
}

/// Separates the items added next from those before them.
void ContextMenuBuilder::addSeparator()
{
    menu.addSeparator();
}

/// Adds a submenu with the options of an editor setting, ticking the current one.
/// Editor settings are not sound, so they stay out of the undo history, as in Settings.
/// A disabled submenu cannot be opened, for a setting without an effect.
void ContextMenuBuilder::addStateChoice(const SettingsChoice& choice, const bool enabled)
{
    juce::PopupMenu options;
    addOptionsTo(options, choice);
    menu.addSubMenu(choice.title, options, enabled);
}

/// Adds the options of an editor setting to the menu itself, for an element that shows only that setting.
void ContextMenuBuilder::addStateOptions(const SettingsChoice& choice)
{
    addOptionsTo(menu, choice);
}

/// Adds an item ticked while an editor setting is on. Choosing it sets the opposite, outside the undo history.
void ContextMenuBuilder::addStateToggle(const SettingsToggle& toggle)
{
    auto& state = processor.getEditorState();
    const bool enabled = settingsToggleState(toggle, state);
    menu.addItem(toggle.label, true, enabled, guarded([toggle, &state, enabled] {
                     applySettingsToggle(toggle, state, !enabled);
                 }));
}

/// Starts listening for presses on the editor content and all its children.
ContextMenuRouter::ContextMenuRouter(
    juce::AudioProcessorEditor& owner,
    juce::Component& editorContent,
    EditableProcessor& editedProcessor,
    std::function<void()> settingsOpener,
    std::function<void()> guideOpener,
    ContextMenuPresenter menuPresenter,
    std::function<bool()> menuKeyState
) :
    editor(owner),
    content(editorContent),
    processor(editedProcessor),
    openSettings(std::move(settingsOpener)),
    openGuide(std::move(guideOpener)),
    presenter(std::move(menuPresenter)),
    menuKeyDown(std::move(menuKeyState))
{
    content.addMouseListener(this, true);
}

/// Stops listening while the content still exists.
ContextMenuRouter::~ContextMenuRouter()
{
    content.removeMouseListener(this);
}

/// Registers the section of an element, replacing an earlier one, and drops the sections of destroyed elements.
void ContextMenuRouter::addSection(juce::Component& element, ContextMenuSection section)
{
    std::erase_if(entries, [&element](const ContextMenuEntry& entry) {
        return entry.element.getComponent() == nullptr || entry.element.getComponent() == &element;
    });
    entries.push_back({.element = &element, .section = std::move(section)});
}

/// Opens the menu of the focused component on Shift+F10, and returns whether it did.
/// The focused component may be null, which gives the general section alone.
bool ContextMenuRouter::keyPressed(const juce::KeyPress& key, juce::Component* focused)
{
    const juce::KeyPress shiftF10(juce::KeyPress::F10Key, juce::ModifierKeys::shiftModifier, 0);
    if (key != shiftF10 || isPartOfTextEditor(focused)) {
        return false;
    }
    showForFocus(focused);
    return true;
}

/// Opens the menu of the focused component when the Windows menu key is released, as Windows does,
/// and returns whether the change belonged to that key.
/// JUCE's Windows peer reports the menu key only as a key state change, never as a key press.
/// Every key down reads the menu key again, so a release that went to another window opens nothing later.
bool ContextMenuRouter::keyStateChanged(const bool isKeyDown, juce::Component* focused)
{
    if (isPartOfTextEditor(focused)) {
        menuKeyHeld = false;
        return false;
    }
    if (isKeyDown) {
        menuKeyHeld = menuKeyDown();
        return menuKeyHeld;
    }
    if (!menuKeyHeld || menuKeyDown()) {
        return false;
    }
    menuKeyHeld = false;
    showForFocus(focused);
    return true;
}

/// Opens the menu of the pressed component on a right click, or a Control click on macOS.
/// A button clicks on any mouse button, so the router releases one under such a press without a click.
void ContextMenuRouter::mouseDown(const juce::MouseEvent& event)
{
    pressedButton = nullptr;
    if (!event.mods.isPopupMenu() || isPartOfTextEditor(event.originalComponent)) {
        return;
    }
    const juce::Component::SafePointer<juce::Button> button(dynamic_cast<juce::Button*>(event.originalComponent));
    show(event.originalComponent, juce::PopupMenu::Options {}.withTargetComponent(content).withMousePosition(), event);
    // Released after the menu is shown, since showing it can refresh the button's state from the held pointer.
    pressedButton = button;
    releasePressedButton();
}

/// Keeps the button under a menu press released, because it presses itself again when the pointer moves over it.
void ContextMenuRouter::mouseDrag(const juce::MouseEvent& /*event*/)
{
    releasePressedButton();
}

/// Returns the button under a menu press to its normal state, so that the release does not click it.
void ContextMenuRouter::releasePressedButton()
{
    if (pressedButton != nullptr) {
        pressedButton->setState(juce::Button::buttonNormal);
    }
}

/// Builds and presents the section of the nearest registered ancestor of origin, when there is one,
/// followed by the general section.
/// The section also gets the position of the press in its element, when a press opened the menu.
void ContextMenuRouter::show(
    juce::Component* origin,
    const juce::PopupMenu::Options& options,
    const std::optional<juce::MouseEvent>& press
)
{
    juce::PopupMenu menu;
    for (auto* component = origin; component != nullptr; component = component->getParentComponent()) {
        const auto entry = std::ranges::find(entries, component, [](const ContextMenuEntry& candidate) {
            return candidate.element.getComponent();
        });
        if (entry != entries.end()) {
            const auto position
                = press.has_value() ? std::optional(press->getEventRelativeTo(component).position) : std::nullopt;
            ContextMenuBuilder builder(menu, editor, *component, processor, position);
            entry->section(builder);
            break;
        }
    }
    menu.addSeparator();
    const auto choices = interfaceChoices();
    ContextMenuBuilder general(menu, editor, content, processor);
    general.addStateChoice(choices.theme);
    general.addStateChoice(choices.editorScale);
    general.addAction("Settings...", openSettings);
    if (openGuide) {
        general.addAction("User guide", openGuide);
    }
    menu.setLookAndFeel(&content.getLookAndFeel());
    presenter(std::move(menu), options.withDeletionCheck(content));
}

/// Shows the menu for a key, beside the focused component when it is part of the content,
/// and otherwise at the pointer.
void ContextMenuRouter::showForFocus(juce::Component* focused)
{
    const auto options = juce::PopupMenu::Options {}.withTargetComponent(content);
    show(focused, content.isParentOf(focused) ? options.withTargetComponent(focused) : options.withMousePosition());
}
}  // namespace esgrove::plugin_shared
