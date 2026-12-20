/// Declares PresetWorkflowTestAccess, the test accessor of the shared processing toolbar,
/// which the toolbar befriends so preset workflow tests reach its action handlers and completion boundaries.

#pragma once

#include "shared/state/PresetLibrary.h"
#include "shared/ui/ProcessingToolbar.h"
#include "shared/ui/ProcessingToolbarContent.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <mutex>
#include <optional>
#include <utility>

namespace esgrove::plugin_shared::test
{
/// Reaches the actual action handlers and completion boundaries without driving platform-owned popup windows.
struct PresetWorkflowTestAccess final {
    /// Observes a test-owned toolbar that outlives this non-owning accessor.
    explicit PresetWorkflowTestAccess(ProcessingToolbar& toolbarToTest) : toolbar(toolbarToTest) {}

    /// Leaves the toolbar and its owned implementation untouched.
    ~PresetWorkflowTestAccess() = default;

    /// Keeps the accessor attached to its original test-owned toolbar.
    PresetWorkflowTestAccess(const PresetWorkflowTestAccess&) = delete;
    /// Keeps the accessor attached to its original test-owned toolbar.
    PresetWorkflowTestAccess(PresetWorkflowTestAccess&&) = delete;
    /// Keeps the accessor attached to its original test-owned toolbar.
    PresetWorkflowTestAccess& operator=(const PresetWorkflowTestAccess&) = delete;
    /// Keeps the accessor attached to its original test-owned toolbar.
    PresetWorkflowTestAccess& operator=(PresetWorkflowTestAccess&&) = delete;

    /// Finds the implementation child retained by the public toolbar for its entire lifetime.
    [[nodiscard]] ProcessingToolbarContent& content() const
    {
        return *dynamic_cast<ProcessingToolbarContent*>(toolbar.getChildComponent(0));
    }

    /// Opens the same explicit command handler used by the production preset menu.
    void action(const PresetMenuAction action) const
    {
        content().handleMenuAction(static_cast<int>(action));
        content().updatePresetSelector();
    }

    /// Returns the member-owned modal dialog, if the current action requires one.
    [[nodiscard]] juce::AlertWindow* dialog() const
    {
        return content().dialog.get();
    }

    /// Checks the production constructor's default without opening a visible alert during tests.
    [[nodiscard]] bool usesVisibleDialogs() const
    {
        return content().dialogPresentation == PresetDialogPresentation::visible;
    }

    /// Raises a production warning without a filesystem failure or a native dialog driver.
    void warning(const juce::String& message) const
    {
        content().showError(message);
    }

    /// Captures the real message-thread request before testing an intervening state transition.
    [[nodiscard]] PresetRequest request(const PresetOperation operation) const
    {
        return content().makeRequest(operation);
    }

    /// Routes a detached completion through the same production acceptance guards used after worker publication.
    void complete(PresetRequest request, std::optional<UserPreset> preset) const
    {
        PresetCompletion completion;
        completion.request = std::move(request);
        completion.preset = std::move(preset);
        content().acceptCompletion(std::move(completion));
        toolbar.refresh();
    }

    /// Publishes a detached worker result through the real refresh path at a deterministic gesture boundary.
    void publish(PresetRequest request, std::optional<UserPreset> preset) const
    {
        auto& implementation = content();
        PresetCompletion completion;
        completion.request = std::move(request);
        completion.preset = std::move(preset);
        {
            const std::scoped_lock lock(implementation.mailbox->mutex);
            implementation.mailbox->completion = std::move(completion);
        }
        implementation.busy = true;
        toolbar.refresh();
    }

    /// Reports whether filesystem work is still outstanding, without observing its mailbox contents.
    [[nodiscard]] bool busy() const
    {
        return content().busy;
    }

    /// Returns the production selector, including its inline overlay and accessible sound/library feedback.
    [[nodiscard]] PresetNameSelector& selector() const
    {
        return content().presetSelector;
    }

    /// Finds the actual child editor. The selector owns it for the toolbar's lifetime.
    [[nodiscard]] juce::TextEditor* nameInput() const
    {
        return dynamic_cast<juce::TextEditor*>(selector().findChildWithID("preset-name-input"));
    }

    /// Captures menu items without opening a platform-owned popup window.
    [[nodiscard]] juce::PopupMenu menu() const
    {
        return content().buildPresetMenu();
    }

    /// Reports the raw draft after the editor's asynchronous text-change callback runs.
    [[nodiscard]] juce::String draft() const
    {
        return content().draftName;
    }

    /// Reports inline feedback without requiring a warning dialog.
    [[nodiscard]] juce::String nameError() const
    {
        return content().nameError;
    }

    /// Reports whether a draft remains pending even after ordinary Enter hides its editor.
    [[nodiscard]] bool hasDraft() const
    {
        return content().nameEditContext.has_value();
    }

    /// Reports production Save admission independently of menu rendering.
    [[nodiscard]] bool canSave() const
    {
        return content().canSave();
    }

    /// Toolbar owned by the test, which outlives this accessor and retains its implementation child.
    ProcessingToolbar& toolbar;
};
}  // namespace esgrove::plugin_shared::test
