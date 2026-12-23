/// Implements the Settings callout of MSControlEditor, which is a child of the editor content.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "plugin-shared/ui/SettingsControls.h"
#include "SettingsPanel.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <memory>

namespace esgrove::ms_control
{
/// Opens Settings in a callout below the gear, or closes them when they are open.
/// Closing returns the keyboard focus to the gear unless a click outside has focused another control.
void MSControlEditor::openSettings()
{
    if (settingsCallout != nullptr) {
        settingsCallout->dismiss();
        return;
    }
    settingsPanel = std::make_unique<SettingsPanel>(
        msControlProcessor.getParameters(), msControlProcessor.getHistory(), editorState
    );
    settingsCallout
        = std::make_unique<plugin_shared::SettingsCallout>(*settingsPanel, settingsButton, content, "settings-callout");
    updateDimming();
    updateSettingsBounds();
    const juce::Component::SafePointer<MSControlEditor> safeThis(this);
    const juce::Component::SafePointer<juce::CallOutBox> safeCallout(settingsCallout.get());
    settingsCallout->enterModalState(true, juce::ModalCallbackFunction::create([safeThis, safeCallout](int) {
                                         if (safeThis == nullptr || safeCallout == nullptr
                                             || safeThis->settingsCallout.get() != safeCallout.getComponent())
                                         {
                                             return;
                                         }
                                         const auto* focused = juce::Component::getCurrentlyFocusedComponent();
                                         const bool restoreFocus = focused == nullptr
                                             || focused == safeCallout.getComponent()
                                             || safeCallout->isParentOf(focused) || focused == safeThis.getComponent();
                                         safeThis->settingsCallout.reset();
                                         safeThis->settingsPanel.reset();
                                         if (restoreFocus && safeThis->isShowing()) {
                                             safeThis->settingsButton.grabKeyboardFocus();
                                         }
                                     }));
}

/// Keeps the open Settings callout below the gear, inside the content,
/// at its natural height or at the height that is left there, where the panel scrolls.
void MSControlEditor::updateSettingsBounds()
{
    if (settingsCallout == nullptr || settingsPanel == nullptr) {
        return;
    }
    const auto anchor = content.getLocalArea(&settingsButton, settingsButton.getLocalBounds());
    const auto available = content.getLocalBounds().withTrimmedTop(anchor.getBottom());
    // The callout draws its border above and below the panel.
    const int availableHeight = available.getHeight() - settingsCallout->getBorderSize() * 2;
    settingsPanel->setSize(
        settingsPanel->getWidth(), std::clamp(availableHeight, 1, settingsPanel->getNaturalHeight())
    );
    settingsCallout->updatePosition(anchor, available);
}
}  // namespace esgrove::ms_control
