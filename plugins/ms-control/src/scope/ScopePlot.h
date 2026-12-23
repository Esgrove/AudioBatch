/// Declares ScopePlot, the plot of the stereo scope, which paints everything over the renderer's particles.

#pragma once

#include "Parameters.h"
#include "scope/ScopeAnalysis.h"
#include "scope/ScopeHistory.h"
#include "shared/ParameterSupport.h"
#include "shared/ui/MeterRange.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <vector>

namespace esgrove::ms_control
{
/// Paints the guide lines and labels of the shown displays, the Mid/Side history, and the status text.
/// The particle renderer draws below it, so the plot leaves its background unpainted while the renderer draws it.
/// On Windows the OpenGL context is attached to this component,
/// so its native window covers the plot and nothing else of the card.
class ScopePlot final : public juce::Component
{
public:
    ScopePlot();

    [[nodiscard]] std::vector<ScopePane> getPanes() const;
    [[nodiscard]] juce::String getStatusText() const;
    [[nodiscard]] bool usesRenderer() const;

    void setHistory(plugin_shared::OptionalRef<const ScopeHistory> newHistory, bool moving);
    void setMeterRange(plugin_shared::MeterRange range);
    void setRendererUnavailable(bool unavailable);
    void setSettings(const ScopeViewSettings& newSettings);

    void paint(juce::Graphics& graphics) override;

private:
    void paintHistory(juce::Graphics& graphics, juce::Rectangle<float> area) const;
    void paintLaneTrace(juce::Graphics& graphics, juce::Rectangle<float> lane, std::size_t reading) const;
    void paintLevelRings(juce::Graphics& graphics, juce::Point<float> origin, float radius) const;
    void paintLissajousGuides(juce::Graphics& graphics, const ScopePane& pane) const;
    void paintPolarGuides(juce::Graphics& graphics, const ScopePane& pane) const;
    void paintPositionGuides(juce::Graphics& graphics, juce::Rectangle<float> area) const;

    /// The history of the engine that is open, which the editor hands over again on every refresh.
    plugin_shared::OptionalRef<const ScopeHistory> history;
    /// The scope settings.
    ScopeViewSettings settings;
    /// The levels at the ends of the level displays.
    plugin_shared::MeterRange meterRange;
    /// Whether OpenGL cannot draw the particles.
    bool rendererUnavailable {false};
};
}  // namespace esgrove::ms_control
