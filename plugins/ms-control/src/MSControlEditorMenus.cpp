/// Implements the context menus of MSControlEditor: the section of each element that has one,
/// and the Windows menu key. ContextMenuRouter adds the general section to every menu.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "scope/ScopeChoices.h"
#include "SettingsPanel.h"
#include "shared/ParameterSupport.h"
#include "shared/ui/ContextMenu.h"
#include "shared/ui/ContextMenuSections.h"
#include "shared/ui/SettingsControls.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>

namespace esgrove::ms_control
{
namespace
{
/// Returns the choice that Settings offer for a parameter, so a menu shows the same title and options.
plugin_shared::ProcessingChoice settingsChoice(const juce::String& parameterId)
{
    const auto choices = processingChoices();
    const auto found = std::ranges::find(choices, parameterId, &plugin_shared::ProcessingChoice::parameterId);
    jassert(found != choices.end());
    return *found;
}
}  // namespace

/// Opens the menu of the focused control when the Windows menu key is released.
bool MSControlEditor::keyStateChanged(const bool isKeyDown)
{
    return contextMenus.keyStateChanged(isKeyDown, juce::Component::getCurrentlyFocusedComponent());
}

/// Adds the Phase and Slope of the crossovers, with Slope disabled while it has no effect.
void MSControlEditor::addCrossoverChoices(plugin_shared::ContextMenuBuilder& builder) const
{
    builder.addParameterChoice(settingsChoice(plugin_shared::PHASE_ID));
    builder.addParameterChoice(settingsChoice(plugin_shared::SLOPE_ID), isSlopeAudible());
}

/// Registers the section of every element that has one. The other elements show the general section alone.
/// The component id of a slider or a parameter button is the id of its parameter.
void MSControlEditor::configureContextMenus()
{
    const auto parameterOf = [this](const juce::Component& control) -> const juce::RangedAudioParameter& {
        return *msControlProcessor.getParameters().getParameter(control.getComponentID());
    };

    for (auto* control : {&mid.control, &side.control, &width.control, &recover.control, &output.control}) {
        auto& slider = control->slider;
        contextMenus.addSection(slider, plugin_shared::sliderMenuSection(slider, parameterOf(slider)));
    }
    for (auto& row : bandRows) {
        for (auto* control : {&row.mid, &row.side, &row.width}) {
            auto& slider = control->slider;
            contextMenus.addSection(slider, plugin_shared::sliderMenuSection(slider, parameterOf(slider)));
        }
        contextMenus.addSection(row.solo, plugin_shared::parameterButtonMenuSection(row.solo, parameterOf(row.solo)));
    }

    auto& panSlider = pan.control.slider;
    contextMenus.addSection(
        panSlider,
        [this, sliderItems = plugin_shared::sliderMenuSection(panSlider, parameterOf(panSlider))](
            plugin_shared::ContextMenuBuilder& builder
        ) {
            sliderItems(builder);
            builder.addSeparator();
            builder.addParameterChoice(settingsChoice(PAN_LAW_ID), isPanLawAudible());
        }
    );
    for (auto& crossover : crossovers) {
        auto& slider = crossover.slider;
        contextMenus.addSection(
            slider,
            [this, sliderItems = plugin_shared::sliderMenuSection(slider, parameterOf(slider))](
                plugin_shared::ContextMenuBuilder& builder
            ) {
                sliderItems(builder);
                builder.addSeparator();
                addCrossoverChoices(builder);
            }
        );
    }

    for (auto* toggle : {&swap, &invertLeft, &invertRight, &mono, &delta, &bypass}) {
        auto& button = toggle->button;
        contextMenus.addSection(button, plugin_shared::parameterButtonMenuSection(button, parameterOf(button)));
    }

    const plugin_shared::ContextMenuSection bandSection = [this](plugin_shared::ContextMenuBuilder& builder) {
        builder.addParameterChoice({
            .parameterId = BAND_COUNT_ID,
            .caption = "Bands",
            .title = "Band count",
            .options = msControlProcessor.getParameters().getParameter(BAND_COUNT_ID)->getAllValueStrings(),
            .tooltip = {},
        });
        addCrossoverChoices(builder);
    };
    contextMenus.addSection(bandsBackdrop, bandSection);
    contextMenus.addSection(bandCount.choice, bandSection);

    const auto meterSection = plugin_shared::peakMeterMenuSection({midMeter, sideMeter});
    contextMenus.addSection(midMeter, meterSection);
    contextMenus.addSection(sideMeter, meterSection);
    // The scale lies below the meters without covering them, so it can take the presses on itself.
    meterScale.setInterceptsMouseClicks(true, false);
    contextMenus.addSection(meterScale, meterSection);

    contextMenus.addSection(scopeView.getPlot(), [this](plugin_shared::ContextMenuBuilder& builder) {
        const auto& plot = scopeView.getPlot();
        const auto press = builder.getPressPosition();
        const auto quadrant = press.has_value() ? plot.quadrantAt(*press) : plot.getSelectedQuadrant();
        builder.addStateChoice(shownDisplayChoice(msControlProcessor.getEditorState(), quadrant));
    });
}
}  // namespace esgrove::ms_control
