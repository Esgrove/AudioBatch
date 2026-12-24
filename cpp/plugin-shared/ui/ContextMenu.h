/// Declares the context menus that both plugins' editors share:
/// ContextMenuRouter, which opens the menu of the element under the pointer or with the keyboard focus,
/// ContextMenuBuilder, which adds the items of that element's section,
/// and the presenter and menu key functions that the router takes, so that tests need no window or keyboard.

#pragma once

#include "plugin-shared/state/EditableProcessor.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "plugin-shared/ui/SettingsControls.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <concepts>
#include <functional>
#include <optional>
#include <vector>

namespace esgrove::plugin_shared
{
class ContextMenuBuilder;

/// Adds the items of one element's section, each time its menu opens, so ticks show the current values.
using ContextMenuSection = std::function<void(ContextMenuBuilder&)>;
/// Shows a built menu at the place its options give, on the message thread, without waiting for a choice.
using ContextMenuPresenter = std::function<void(juce::PopupMenu menu, const juce::PopupMenu::Options& options)>;

/// The registered section of one element.
struct ContextMenuEntry {
    /// The element whose menu starts with the section, watched because it can be destroyed before the router.
    juce::Component::SafePointer<juce::Component> element;
    /// Adds the items of the section.
    ContextMenuSection section;
};

[[nodiscard]] bool isMenuKeyDown();
void showContextMenu(juce::PopupMenu menu, const juce::PopupMenu::Options& options);

/// Adds the items of one section to a menu.
/// A menu runs asynchronously, so every item does nothing
/// when the editor or the section's element has been destroyed by the time it is chosen.
/// The processor outlives the editor, so an item whose editor exists can use the processor.
class ContextMenuBuilder final
{
public:
    ContextMenuBuilder(
        juce::PopupMenu& target,
        juce::AudioProcessorEditor& owner,
        juce::Component& sectionElement,
        EditableProcessor& editedProcessor,
        std::optional<juce::Point<float>> pressedAt = std::nullopt
    );

    ~ContextMenuBuilder() = default;

    ContextMenuBuilder(const ContextMenuBuilder&) = delete;
    ContextMenuBuilder(ContextMenuBuilder&&) = delete;
    ContextMenuBuilder& operator=(const ContextMenuBuilder&) = delete;
    ContextMenuBuilder& operator=(ContextMenuBuilder&&) = delete;

    [[nodiscard]] std::optional<juce::Point<float>> getPressPosition() const;

    void addAction(const juce::String& label, std::function<void()> action);
    void addHostItems(const juce::String& parameterId);
    void addParameterChoice(const ProcessingChoice& choice, bool enabled = true);
    void addParameterToggle(const juce::String& parameterId, const juce::String& label);
    void addSeparator();
    void addStateChoice(const SettingsChoice& choice, bool enabled = true);
    void addStateOptions(const SettingsChoice& choice);
    void addStateToggle(const SettingsToggle& toggle);

private:
    template<std::invocable Action>
    [[nodiscard]] std::function<void()> guarded(Action action) const;
    void addOptionsTo(juce::PopupMenu& target, const SettingsChoice& choice) const;
    void guardActions(juce::PopupMenu& items) const;

    /// The menu the items go into, which outlives the builder.
    juce::PopupMenu& menu;
    /// Editor of the menu, which gives the host context and bounds the lifetime of every item.
    juce::AudioProcessorEditor& editor;
    /// Element of the section, which also bounds the lifetime of its items.
    juce::Component& element;
    /// Owner of the parameters, the history, and the editor state the items edit.
    EditableProcessor& processor;
    /// Where the press that opened the menu was, in the element's coordinates, or empty for a key.
    std::optional<juce::Point<float>> pressPosition;
};

/// Opens the context menus of an editor: the section of the nearest registered element,
/// under the pointer or with the keyboard focus, then the general section with Theme, Editor scale, Settings, and User
/// guide. A right click and a Control click on macOS open it through a mouse listener on the editor content and all its
/// children. A juce::TextEditor keeps its own menu. The editor forwards its key events for Shift+F10 and the Windows
/// menu key. The editor owns the router and destroys it before the content.
class ContextMenuRouter final : public juce::MouseListener
{
public:
    ContextMenuRouter(
        juce::AudioProcessorEditor& owner,
        juce::Component& editorContent,
        EditableProcessor& editedProcessor,
        std::function<void()> settingsOpener,
        std::function<void()> guideOpener,
        ContextMenuPresenter menuPresenter = showContextMenu,
        std::function<bool()> menuKeyState = isMenuKeyDown
    );

    ~ContextMenuRouter() override;

    ContextMenuRouter(const ContextMenuRouter&) = delete;
    ContextMenuRouter(ContextMenuRouter&&) = delete;
    ContextMenuRouter& operator=(const ContextMenuRouter&) = delete;
    ContextMenuRouter& operator=(ContextMenuRouter&&) = delete;

    [[nodiscard]] bool keyPressed(const juce::KeyPress& key, juce::Component* focused);
    [[nodiscard]] bool keyStateChanged(bool isKeyDown, juce::Component* focused);
    void addSection(juce::Component& element, ContextMenuSection section);

    void mouseDown(const juce::MouseEvent& event) override;
    void mouseDrag(const juce::MouseEvent& event) override;

private:
    void releasePressedButton();
    void show(
        juce::Component* origin,
        const juce::PopupMenu::Options& options,
        const std::optional<juce::MouseEvent>& press = std::nullopt
    );
    void showForFocus(juce::Component* focused);

    /// Editor of the menus.
    juce::AudioProcessorEditor& editor;
    /// Editor content the router listens on, which outlives the router.
    juce::Component& content;
    /// Owner of everything the menu items edit, which outlives the editor.
    EditableProcessor& processor;
    /// The button under the press that opened a menu, until the next press.
    juce::Component::SafePointer<juce::Button> pressedButton;

    /// The registered sections.
    std::vector<ContextMenuEntry> entries;
    /// Opens the editor's Settings.
    std::function<void()> openSettings;
    /// Opens the user guide, or empty where the plugin cannot open it.
    std::function<void()> openGuide;
    /// Shows each built menu.
    ContextMenuPresenter presenter;
    /// Returns whether the Windows menu key is held.
    std::function<bool()> menuKeyDown;
    /// Whether the menu key went down and its release has not opened the menu yet.
    bool menuKeyHeld {false};
};
}  // namespace esgrove::plugin_shared
