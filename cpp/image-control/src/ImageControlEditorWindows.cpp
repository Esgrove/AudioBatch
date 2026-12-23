/// Implements the ImageControl editor's owned Settings callout and nested keyboard shortcuts navigation.
/// The callout is a child of the editor content, or a desktop window owned by the host window
/// where the native OpenGL window over the spectrogram would cover a child.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/DesktopOverlay.h"
#include "plugin-shared/ui/SettingsControls.h"
#include "ui/SettingsPanel.h"

#include <algorithm>
#include <memory>

namespace esgrove::image_control
{
/// Fits natural settings content below its actual anchor, reserving the native callout's border on both edges.
int ImageControlEditor::settingsPanelHeight() const
{
    const auto anchor = content.getLocalArea(&settingsButton, settingsButton.getLocalBounds());
    const int availableHeight
        = content.getLocalBounds().getBottom() - anchor.getBottom() - settingsCallout->getBorderSize() * 2;
    return std::clamp(availableHeight, 1, settingsPanel->getNaturalHeight());
}

/// F1 enters the shortcuts submenu in Settings without creating another window or popup layer.
void ImageControlEditor::openKeyboardShortcuts()
{
    if (settingsCallout == nullptr) {
        openSettings();
    }
    if (settingsPanel != nullptr) {
        settingsPanel->showKeyboardShortcuts();
    }
}

/// Opens an editor-owned bounded callout, with synchronous teardown before the processor's settings disappear.
/// Dismissal restores Settings focus only when an outside click has not already focused another control.
/// An editor without a window has no native OpenGL window to avoid, so its callout stays a child.
void ImageControlEditor::openSettings()
{
    if (settingsCallout != nullptr) {
        settingsCallout->dismiss();
        return;
    }
    settingsPanel = std::make_unique<SettingsPanel>(
        imageControlProcessor.getParameters(),
        imageControlProcessor.getHistory(),
        imageControlProcessor.getEditorState()
    );
    settingsPanel->setSlopeActive(
        plugin_shared::phaseModeFromValue(imageControlProcessor.getParameters().getRawParameterValue(PHASE_ID)->load())
        == plugin_shared::PhaseMode::minimum
    );
    const juce::Component::SafePointer<ImageControlEditor> safeThis(this);
    const auto placement
        = getPeer() != nullptr ? plugin_shared::OVERLAY_PLACEMENT : plugin_shared::OverlayPlacement::child;
    settingsCallout = std::make_unique<plugin_shared::SettingsCallout>(
        *settingsPanel, settingsButton, content, placement, "display-settings-callout"
    );
    // A desktop callout has no parent to inherit the editor's look and feel from,
    // and JUCE's default scheme would draw its controls in other colours.
    settingsCallout->setLookAndFeel(&lookAndFeel);
    tooltips.setSecondaryRoot(settingsCallout.get());
    updateSettingsBounds();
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

/// Keeps the editor-owned settings content inside the current window after display layout changes.
/// A desktop callout takes the same place on screen, and follows the editor when the host window moves.
void ImageControlEditor::updateSettingsBounds()
{
    if (settingsCallout == nullptr || settingsPanel == nullptr) {
        return;
    }
    settingsPanel->setSize(settingsPanel->getWidth(), settingsPanelHeight());
    const auto anchor = content.getLocalArea(&settingsButton, settingsButton.getLocalBounds());
    const auto available = content.getLocalBounds().withTrimmedTop(anchor.getBottom());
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
}  // namespace esgrove::image_control
