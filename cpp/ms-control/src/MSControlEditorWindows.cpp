/// Implements the Settings callout of MSControlEditor,
/// and the choice between overlays inside the editor and overlays in their own desktop windows.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "plugin-shared/ui/DesktopOverlay.h"
#include "plugin-shared/ui/SettingsControls.h"
#include "SettingsPanel.h"

#include <juce_events/juce_events.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <memory>

namespace esgrove::ms_control
{
/// Opens Settings in a callout below the gear, or closes them when they are open.
/// The callout is a child of the content, or a desktop window where the native window of the open scope would cover it.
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
    settingsCallout = std::make_unique<plugin_shared::SettingsCallout>(
        *settingsPanel, settingsButton, content, overlayPlacement(), "settings-callout"
    );
    // A desktop callout has no parent to inherit the editor's look and feel from.
    settingsCallout->setLookAndFeel(&lookAndFeel);
    tooltips.setSecondaryRoot(settingsCallout.get());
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

/// Returns where overlays go: into their own windows while the native OpenGL window of the scope would cover them,
/// and otherwise into the editor. An editor without a window has no native window to avoid.
plugin_shared::OverlayPlacement MSControlEditor::overlayPlacement() const
{
    return scopeSettings.shown && getPeer() != nullptr ? plugin_shared::OVERLAY_PLACEMENT
                                                       : plugin_shared::OverlayPlacement::child;
}

/// Opens the open Settings again in the current overlay placement, scrolled as they were.
/// It runs after the event that asked for it, because that event can come from a control of the panel it replaces.
void MSControlEditor::reopenSettings()
{
    const juce::Component::SafePointer<MSControlEditor> safeThis(this);
    juce::MessageManager::callAsync([safeThis] {
        if (safeThis != nullptr && safeThis->settingsCallout != nullptr) {
            const int position = safeThis->settingsPanel->getScrollPosition();
            safeThis->settingsCallout.reset();
            safeThis->settingsPanel.reset();
            safeThis->openSettings();
            safeThis->settingsPanel->setScrollPosition(position);
        }
    });
}

/// Keeps the open Settings callout below the gear, inside the content,
/// at its natural height or at the height that is left there, where the panel scrolls.
/// A desktop callout takes the same place on screen, and follows the editor when the host window moves.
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
    if (!settingsCallout->isOnDesktop()) {
        settingsCallout->updatePosition(anchor, available);
        return;
    }
    // The window's native scale follows its monitor, so it is placed again once it has moved there.
    for (int pass = 0; pass < 2; ++pass) {
        const float scale = plugin_shared::desktopScaleMatching(*settingsCallout, content);
        settingsCallout->updatePosition(
            plugin_shared::desktopAreaFor(content, anchor, scale),
            plugin_shared::desktopAreaFor(content, available, scale)
        );
    }
}
}  // namespace esgrove::ms_control
