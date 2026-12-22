/// Declares and implements the helpers that the context menu tests read a presented menu with:
/// its items by path, their ticks, the general section of a new instance, the presses that open a menu,
/// and FakeHostContext, a host with a menu for one parameter.

#pragma once

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <functional>
#include <memory>
#include <utility>
#include <vector>

namespace esgrove::image_control::test
{
/// Label of the item of the fake host menu.
inline constexpr auto HOST_ITEM {"Show automation"};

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

/// Returns the items of a menu in order, with those of its submenus in place of each submenu.
/// The menus of the router nest one level.
inline std::vector<MenuLine> itemsOf(const juce::PopupMenu& menu)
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
inline juce::StringArray linesOf(const juce::PopupMenu& menu)
{
    juce::StringArray lines;
    for (const auto& [path, item] : itemsOf(menu)) {
        lines.add(path + (item.isTicked ? " *" : ""));
    }
    return lines;
}

/// Runs the item with the given path, as choosing it does. A missing item fails the test.
inline void choose(const juce::PopupMenu& menu, const juce::String& path)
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

/// Returns the modifiers of the presses that open a context menu on this platform.
inline std::vector<juce::ModifierKeys> popupPresses()
{
    std::vector<juce::ModifierKeys> presses {juce::ModifierKeys(juce::ModifierKeys::rightButtonModifier)};
#if JUCE_MAC
    presses.emplace_back(juce::ModifierKeys::leftButtonModifier | juce::ModifierKeys::ctrlModifier);
#endif
    return presses;
}

/// Returns the lines of the general section of a new instance.
inline juce::StringArray generalLines()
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

/// Returns the lines of a menu with the given section above the general one.
inline juce::StringArray withGeneralLines(juce::StringArray section)
{
    if (!section.isEmpty()) {
        section.add("-");
    }
    section.addArray(generalLines());
    return section;
}
}  // namespace esgrove::image_control::test
