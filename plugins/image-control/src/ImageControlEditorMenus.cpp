/// Implements the ImageControl editor's context menus: the section of each element,
/// which the editor's ContextMenuRouter shows above Theme, Editor scale, and Settings.
/// Items edit what the header, the handles, and Settings edit, so every view of a setting follows them.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "shared/ui/ContextMenu.h"
#include "shared/ui/ContextMenuSections.h"
#include "shared/ui/ControlSlider.h"
#include "shared/ui/CorrelationMeter.h"
#include "shared/ui/PeakMeter.h"
#include "shared/ui/SettingsChoices.h"
#include "ui/BandStrip.h"
#include "ui/FullBandPanel.h"
#include "ui/SettingsChoices.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <cstddef>
#include <utility>

namespace esgrove::image_control
{
namespace
{
/// Returns a toggle of the same setting with the shorter label of a menu, beside the element it changes.
plugin_shared::SettingsToggle menuToggle(plugin_shared::SettingsToggle toggle, const juce::String& label)
{
    toggle.label = label;
    return toggle;
}

/// Returns the section of a correlation meter: Show band correlation, and Smooth numbers for every meter.
plugin_shared::ContextMenuSection correlationSection(const plugin_shared::CorrelationMeter& meter)
{
    return [smoothNumbers = plugin_shared::correlationMeterMenuSection(meter, SMOOTH_CORRELATION_READOUT_PROPERTY)](
               plugin_shared::ContextMenuBuilder& builder
           ) {
        builder.addStateToggle(displayToggles().bandCorrelation);
        smoothNumbers(builder);
    };
}

/// Returns the section of a history lane: the toggle that shows it, and the span and readings of every lane.
plugin_shared::ContextMenuSection historySection(plugin_shared::SettingsToggle shown)
{
    return [toggle = std::move(shown)](plugin_shared::ContextMenuBuilder& builder) {
        builder.addStateToggle(toggle);
        auto choices = displayChoices();
        choices.historySpan.title = "Span";
        choices.historyTraces.title = "Traces";
        builder.addStateChoice(choices.historySpan);
        builder.addStateChoice(choices.historyTraces);
    };
}
}  // namespace

/// Registers the section of every element that has one.
/// The nearest registered component wins, so a control of the full-band panel shows its own section,
/// and the rest of the panel and the rail show the panel's.
/// Pre, Post, the spectrogram, and the header's other elements have none, so they show the general section alone.
void ImageControlEditor::configureContextMenus()
{
    const auto& parameters = imageControlProcessor.getParameters();
    const auto addSlider = [this, &parameters](plugin_shared::ControlSlider& slider, const juce::String& parameterId) {
        contextMenus.addSection(
            slider, plugin_shared::sliderMenuSection(slider, *parameters.getParameter(parameterId))
        );
    };
    const auto addButton = [this, &parameters](juce::Button& button, const juce::String& parameterId) {
        contextMenus.addSection(
            button, plugin_shared::parameterButtonMenuSection(button, *parameters.getParameter(parameterId))
        );
    };

    addSlider(outputSlider, OUTPUT_GAIN_ID);
    addButton(bypassButton, BYPASS_ID);
    addButton(deltaButton, DELTA_ID);
    addButton(monoButton, MONO_ID);

    const auto toggles = displayToggles();
    const auto bandHistory = historySection(menuToggle(toggles.stereoHistory, "Show history"));
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        auto& strip = *bandStrips.at(band);
        for (const auto& [slider, parameterId] : strip.getParameterSliders()) {
            addSlider(slider, parameterId);
        }
        addButton(strip.getSoloButton(), soloParameterId(band));
        contextMenus.addSection(*correlationMeters.at(band), correlationSection(*correlationMeters.at(band)));
        contextMenus.addSection(*historyLanes.at(band), bandHistory);
    }

    const auto showPanelHistory = menuToggle(toggles.fullBandHistory, "Show panel history");
    contextMenus.addSection(
        *fullBandPanel,
        [showPanel = menuToggle(toggles.fullBandPanel, "Show panel"),
         showPanelHistory](plugin_shared::ContextMenuBuilder& builder) {
            builder.addStateToggle(showPanel);
            builder.addStateToggle(showPanelHistory);
        }
    );
    for (const auto& [slider, parameterId] : fullBandPanel->getParameterSliders()) {
        addSlider(slider, parameterId);
    }
    contextMenus.addSection(
        fullBandPanel->getCorrelationMeter(), correlationSection(fullBandPanel->getCorrelationMeter())
    );
    contextMenus.addSection(fullBandPanel->getHistoryLane(), historySection(showPanelHistory));

    // The open panel and the rail show the same peaks, so one reset covers both.
    const auto meters = fullBandPanel->getPeakMeters();
    const auto peaks = plugin_shared::peakMeterMenuSection({meters.begin(), meters.end()});
    for (plugin_shared::PeakMeter& meter : meters) {
        contextMenus.addSection(meter, peaks);
    }
    for (plugin_shared::PeakMeterScale& scale : fullBandPanel->getPeakMeterScales()) {
        contextMenus.addSection(scale, peaks);
    }

    const plugin_shared::ContextMenuSection toolbar = [this](plugin_shared::ContextMenuBuilder& builder) {
        // A wide header holds the toolbar whatever the setting says, so the item would change nothing there.
        if (!processingToolbarInline) {
            builder.addStateToggle(
                {.property = SHOW_PROCESSING_TOOLBAR_PROPERTY, .label = "Show toolbar", .tooltip = {}}
            );
        }
        // Compact controls and a hidden spectrogram have no divider, so there is no strip height to reset.
        if (!compactBandControls && !spectrogramHidden) {
            builder.addAction("Reset strip height", [this] { resetBandSectionHeight(); });
        }
    };
    contextMenus.addSection(processingToolbar, toolbar);
    contextMenus.addSection(divider, toolbar);
}
}  // namespace esgrove::image_control
