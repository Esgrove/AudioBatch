/// Implements the ImageControl editor's owned Settings callout and nested keyboard shortcuts navigation.
/// The callout is a child of the editor content.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/ParameterSupport.h"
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
    settingsCallout = std::make_unique<plugin_shared::SettingsCallout>(
        *settingsPanel, settingsButton, content, "display-settings-callout"
    );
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
void ImageControlEditor::updateSettingsBounds()
{
    if (settingsCallout == nullptr || settingsPanel == nullptr) {
        return;
    }
    settingsPanel->setSize(settingsPanel->getWidth(), settingsPanelHeight());
    const auto anchor = content.getLocalArea(&settingsButton, settingsButton.getLocalBounds());
    const auto available = content.getLocalBounds().withTrimmedTop(anchor.getBottom());
    settingsCallout->updatePosition(anchor, available);
}
}  // namespace esgrove::image_control
