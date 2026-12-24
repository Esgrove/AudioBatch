/// Declares ScopePlot, the plot of the stereo scope, which paints everything over the renderer's particles.

#pragma once

#include "Parameters.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/MeterRange.h"
#include "scope/ScopeAnalysis.h"
#include "scope/ScopeHistogram.h"
#include "scope/ScopeHistory.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <cstddef>
#include <functional>
#include <optional>
#include <vector>

namespace esgrove::ms_control
{
/// What the plot paints itself. The references belong to the analysis of the open scope,
/// and are empty while the scope is closed or the output is mono.
struct ScopeReadings final {
    /// The level over the stereo position.
    plugin_shared::OptionalRef<const ScopeHistogram> histogram;
    /// The Mid and Side levels over time.
    plugin_shared::OptionalRef<const ScopeHistory> history;
};

/// One text over the plot.
struct ScopeLabel final {
    /// The text.
    juce::String text;
    /// The box the text is centred in, in pixels of the plot.
    juce::Rectangle<float> bounds;
};

/// Paints the guide lines and labels of the shown displays, the position histogram, the Mid/Side history,
/// the status text, and the readouts of the frame rate and of a soloed Side.
/// The particle renderer draws behind the editor, so the plot is transparent while the renderer shows its picture.
/// In the grid a press selects a quadrant, which the title row and the keys of the scope then act on.
/// The selection starts at the top left and is never saved.
class ScopePlot final : public juce::Component
{
public:
    ScopePlot(std::function<void(std::size_t quadrant)> expansionToggled, std::function<void()> selectionChanged);

    [[nodiscard]] juce::Rectangle<float> getFrameRateArea() const;
    [[nodiscard]] juce::Rectangle<float> getSideSoloArea() const;
    [[nodiscard]] std::vector<ScopeLabel> getLabels(const ScopePane& pane) const;
    [[nodiscard]] std::vector<ScopePane> getPanes() const;
    [[nodiscard]] juce::String getStatusText() const;
    [[nodiscard]] std::size_t getSelectedQuadrant() const noexcept;
    [[nodiscard]] std::size_t quadrantAt(juce::Point<float> position) const noexcept;
    [[nodiscard]] bool usesRenderer() const;

    void setFramesPerSecond(std::optional<double> rate);
    void setReadings(ScopeReadings newReadings, bool moving);
    void setMeterRange(plugin_shared::MeterRange range);
    void setPictureShown(bool shown);
    void setRendererUnavailable(bool unavailable);
    void setSettings(const ScopeViewSettings& newSettings);
    void setSideSoloed(bool soloed);

    void mouseDoubleClick(const juce::MouseEvent& event) override;
    void mouseDown(const juce::MouseEvent& event) override;
    void paint(juce::Graphics& graphics) override;

private:
    [[nodiscard]] juce::Rectangle<float> paneArea(const ScopePane& pane) const;
    [[nodiscard]] std::vector<int> guideLevels() const;
    [[nodiscard]] std::size_t gridColumns() const noexcept;
    void paintGrid(juce::Graphics& graphics) const;
    void paintHistogram(juce::Graphics& graphics, juce::Rectangle<float> area) const;
    void paintHistory(juce::Graphics& graphics, juce::Rectangle<float> area) const;
    void paintLaneTrace(juce::Graphics& graphics, juce::Rectangle<float> lane, std::size_t reading) const;
    void paintLissajousGuides(juce::Graphics& graphics, const ScopePane& pane) const;
    void paintPolarGuides(juce::Graphics& graphics, const ScopePane& pane) const;
    void paintPositionGuides(juce::Graphics& graphics, juce::Rectangle<float> area) const;

    /// Called with the quadrant under a double click, in either layout.
    const std::function<void(std::size_t quadrant)> onExpansionToggled;
    /// Called after a press selected another quadrant.
    const std::function<void()> onSelectionChanged;
    /// What the open engine measured, which the editor hands over again on every refresh.
    ScopeReadings readings;
    /// The scope settings.
    ScopeViewSettings settings;
    /// The levels at the ends of the level displays.
    plugin_shared::MeterRange meterRange;
    /// The quadrant that the title row and the keys act on in the grid.
    std::size_t selectedQuadrant {0};
    /// Rounded frame rate, or empty while it is not shown.
    std::optional<int> framesPerSecond;
    /// Whether the picture of the renderer is behind the window, so the plot is transparent.
    bool pictureShown {false};
    /// Whether the renderer cannot draw the particles.
    bool rendererUnavailable {false};
    /// Whether the output is Side alone, which the plot names.
    bool sideSoloed {false};
};
}  // namespace esgrove::ms_control
