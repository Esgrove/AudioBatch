/// Top-level window of the GUI application.
/// Declares MainWindow, which hosts the AudioBatchComponent, installs the custom look-and-feel,
/// and provides the platform menu bar.

#pragma once

#include "gui/AudioBatchComponent.h"
#include "gui/components/CustomLookAndFeel.h"
#include "gui/Theme.h"

#include <JuceHeader.h>

#include <memory>

namespace audiobatch
{
#ifdef AUDIOBATCH_TESTING
class AudioBatchIntegrationTest;
#endif

/// Top-level application window that hosts the main AudioBatch component.
/// The menu items that have a keyboard shortcut are application commands,
/// because the menu only displays shortcuts for items that are backed by a command manager.
/// It also applies the chosen theme to every window, and follows the system while the preference asks for it.
class MainWindow :
    public juce::DocumentWindow,
    juce::MenuBarModel,
    juce::ApplicationCommandTarget,
    juce::DarkModeSettingListener
{
public:
    explicit MainWindow(const juce::String& name);

    ~MainWindow() override;

    MainWindow(const MainWindow&) = delete;
    MainWindow& operator=(const MainWindow&) = delete;
    MainWindow(MainWindow&&) = delete;
    MainWindow& operator=(MainWindow&&) = delete;

    void openPaths(const juce::StringArray& paths) const;
    void showAndActivate();

    // juce::DocumentWindow
    void closeButtonPressed() override;

private:
#ifdef AUDIOBATCH_TESTING
    friend class AudioBatchIntegrationTest;
#endif

    AudioBatchComponent& getAudioBatch() const;
    [[nodiscard]] juce::String getNormalizeAllLabel() const;

    void appendFileMenuItems(juce::PopupMenu& menu);
    void appendOptionsMenuItems(juce::PopupMenu& menu);
    void appendOverloadMenuItems(juce::PopupMenu& menu);
    void appendPluginOptionsMenuItems(juce::PopupMenu& menu);
    void appendPreviewViewMenuItems(juce::PopupMenu& menu);
    void appendThemeMenuItems(juce::PopupMenu& menu);
    void applyTheme(Theme theme);
    void handlePluginChoiceMenuItem(int menuItemID) const;
    void updateTheme();

    // juce::MenuBarModel
    juce::StringArray getMenuBarNames() override;
    juce::PopupMenu getMenuForIndex(int topLevelMenuIndex, const juce::String& menuName) override;

    void menuItemSelected(int menuItemID, int topLevelMenuIndex) override;

    // juce::ApplicationCommandTarget
    ApplicationCommandTarget* getNextCommandTarget() override;

    bool perform(const InvocationInfo& info) override;

    void getAllCommands(juce::Array<juce::CommandID>& commands) override;
    void getCommandInfo(juce::CommandID commandID, juce::ApplicationCommandInfo& result) override;

    // juce::DarkModeSettingListener
    void darkModeSettingChanged() override;

    /// Runs the menu bar commands and their keyboard shortcuts.
    juce::ApplicationCommandManager commandManager;
    /// The plugins the Add Plugin submenu of the menu bar was last built from, in menu id order.
    juce::Array<juce::PluginDescription> pluginMenuTypes;

    /// The look of the window and every component in it, in the colours of the active theme.
    std::unique_ptr<CustomLookAndFeel> lookAndFeel {std::make_unique<CustomLookAndFeel>()};
    /// The window content, shown without transferring ownership to the window.
    /// Declared after the look-and-feel it paints with, and destroyed explicitly before it in the destructor.
    std::unique_ptr<AudioBatchComponent> content;

    JUCE_LEAK_DETECTOR(MainWindow)
};
}  // namespace audiobatch
