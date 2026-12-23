/// Implements the context menu sections of the shared controls and meters.
/// Items of a control change it as its own pointer and key input does,
/// so attachments, undo history, and linked controls follow.

#include "plugin-shared/ui/ContextMenuSections.h"

#include "plugin-shared/ui/ContextMenu.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/CorrelationMeter.h"
#include "plugin-shared/ui/PeakMeter.h"
#include "plugin-shared/ui/SettingsChoices.h"

#include <algorithm>
#include <optional>
#include <utility>

namespace esgrove::plugin_shared
{
namespace
{
/// Label of the item that restores a parameter's default.
constexpr auto RESET_LABEL {"Reset to default"};
}  // namespace

/// Returns the section of a slider bound to a parameter:
/// Reset to default, Edit value, and then what the host offers for the parameter.
/// The reset is one slider gesture like a double click, so it is one undo step and moves a linked slider with it.
/// Edit value opens the text entry as Return does.
ContextMenuSection sliderMenuSection(ControlSlider& slider, const juce::RangedAudioParameter& parameter)
{
    return [&slider, &parameter](ContextMenuBuilder& builder) {
        if (slider.isEnabled()) {
            builder.addAction(RESET_LABEL, [&slider, &parameter] {
                const juce::Slider::ScopedDragNotification gesture(slider);
                slider.setValue(
                    static_cast<double>(parameter.convertFrom0to1(parameter.getDefaultValue())),
                    juce::sendNotificationSync
                );
            });
            builder.addAction("Edit value", [&slider] {
                slider.keyPressed(juce::KeyPress(juce::KeyPress::returnKey));
            });
        }
        builder.addHostItems(parameter.paramID);
    };
}

/// Returns the section of a button bound to a switch parameter:
/// Reset to default, and then what the host offers for the parameter.
/// The reset clicks the button only when it is not already in the default state.
ContextMenuSection parameterButtonMenuSection(juce::Button& button, const juce::RangedAudioParameter& parameter)
{
    return [&button, &parameter](ContextMenuBuilder& builder) {
        if (button.isEnabled()) {
            builder.addAction(RESET_LABEL, [&button, &parameter] {
                button.setToggleState(parameter.getDefaultValue() >= 0.5F, juce::sendNotificationSync);
            });
        }
        builder.addHostItems(parameter.paramID);
    };
}

/// Returns the section that the peak meters of a group and their scale share:
/// Reset peak hold, which resets every meter of the group, and the two ends of the meter range,
/// which store what the meter range choices of Settings store.
/// PeakMeterScale ignores the pointer, so an editor
/// that registers the section for a scale has to let the scale take presses without covering the meters.
ContextMenuSection peakMeterMenuSection(PeakMeterGroup meters)
{
    return [group = std::move(meters)](ContextMenuBuilder& builder) {
        if (!std::ranges::all_of(group, [](const PeakMeter& meter) { return meter.isEnabled(); })) {
            return;
        }
        builder.addAction("Reset peak hold", [group] {
            for (PeakMeter& meter : group) {
                meter.resetHold();
            }
        });
        auto choices = interfaceChoices();
        choices.meterTop.title = "Meter range maximum";
        choices.meterBottom.title = "Meter range minimum";
        builder.addStateChoice(choices.meterTop);
        builder.addStateChoice(choices.meterBottom);
    };
}

/// Returns the section of a correlation meter: a Smooth numbers toggle of the given editor state property,
/// or nothing for a plugin without the setting.
ContextMenuSection correlationMeterMenuSection(
    const CorrelationMeter& meter,
    std::optional<juce::String> smoothNumbersProperty
)
{
    return [&meter, property = std::move(smoothNumbersProperty)](ContextMenuBuilder& builder) {
        if (property.has_value() && meter.isEnabled()) {
            builder.addStateToggle({.property = *property, .label = "Smooth numbers", .tooltip = {}});
        }
    };
}
}  // namespace esgrove::plugin_shared
