/// Declares and implements the context menu helpers that both plugins' suites share:
/// reading the items of a built menu and choosing one, the lines of the general section,
/// a host context with a menu for one parameter, and the presses that open a context menu.

#pragma once

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <functional>
#include <memory>
#include <utility>
#include <vector>

namespace esgrove::plugin_shared::test
{
/// Label of the item of the fake host menu.
constexpr auto HOST_ITEM {"Show automation"};

/// One item of a menu and the path that names it, "name/item" for an item of a submenu.
struct MenuLine {
    /// Text of the item, after the name of its submenu.
    juce::String path;
    /// A copy of the item.
    juce::PopupMenu::Item item;
    /// Whether the item can be chosen, which a disabled submenu also decides for its items.
    bool enabled {true};
};

/// A host menu with one item, which reports each time it is chosen.
class FakeHostMenu final : public juce::HostProvidedContextMenu
{
public:
    /// Keeps what the item reports to.
    explicit FakeHostMenu(std::function<void()> chosen) : action(std::move(chosen)) {}

    /// Returns the menu with the host's item.
    [[nodiscard]] juce::PopupMenu getEquivalentPopupMenu() const override
    {
        juce::PopupMenu menu;
        menu.addItem(HOST_ITEM, action);
        return menu;
    }

    /// The editor uses the equivalent popup menu, never the native one.
    void showNativeMenu(juce::Point<int> /*position*/) const override {}

private:
    /// Run when the host's item is chosen.
    std::function<void()> action;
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
            const auto path = item.isSeparator ? juce::String("-") : item.text;
            lines.push_back({.path = path, .item = item, .enabled = item.isEnabled});
            continue;
        }
        for (juce::PopupMenu::MenuItemIterator nested(*item.subMenu); nested.next();) {
            const auto& option = nested.getItem();
            lines.push_back(
                {.path = item.text + "/" + option.text, .item = option, .enabled = item.isEnabled && option.isEnabled}
            );
        }
    }
    return lines;
}

/// Returns one line for each item of a menu,
/// with ticked items ending in " *" and disabled ones then in " (disabled)".
inline juce::StringArray linesOf(const juce::PopupMenu& menu)
{
    juce::StringArray lines;
    for (const auto& [path, item, enabled] : itemsOf(menu)) {
        lines.add(path + (item.isTicked ? " *" : "") + (enabled ? "" : " (disabled)"));
    }
    return lines;
}

/// Runs the item with the given path, as choosing it does. A missing or disabled item fails the test.
inline void choose(const juce::PopupMenu& menu, const juce::String& path)
{
    for (const auto& line : itemsOf(menu)) {
        if (line.path == path) {
            ASSERT_TRUE(line.enabled) << path;
            ASSERT_TRUE(line.item.action) << path;
            line.item.action();
            return;
        }
    }
    ADD_FAILURE() << "No menu item " << path;
}

/// Returns the lines of the general section of a new instance in the dark theme.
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
        "User guide",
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

/// Returns the modifiers of the presses that open a context menu on this platform.
inline std::vector<juce::ModifierKeys> popupPresses()
{
    std::vector<juce::ModifierKeys> presses {juce::ModifierKeys(juce::ModifierKeys::rightButtonModifier)};
#if JUCE_MAC
    presses.emplace_back(juce::ModifierKeys::leftButtonModifier | juce::ModifierKeys::ctrlModifier);
#endif
    return presses;
}
}  // namespace esgrove::plugin_shared::test
