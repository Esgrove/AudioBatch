/// Declares ScopeView, the card of the stereo scope with its title row and its plot.

#pragma once

#include "Parameters.h"
#include "plugin-shared/ui/ContextMenu.h"
#include "scope/ScopeChoices.h"
#include "scope/ScopePlot.h"

#include <juce_gui_basics/juce_gui_basics.h>

#include <cstddef>
#include <cstdint>

namespace esgrove::ms_control
{
/// The display a step button selects.
enum class ScopeStep : std::uint8_t { previous, next };

/// A small button with an arrow that steps to the previous or the next display.
class ScopeStepButton final : public juce::Button
{
public:
    explicit ScopeStepButton(ScopeStep direction);

protected:
    void paintButton(juce::Graphics& graphics, bool highlighted, bool down) override;

private:
    /// Way the arrow points.
    const ScopeStep step;
};

/// A small button with the four quadrants of the grid layout, lit while the grid is on.
class ScopeGridButton final : public juce::Button
{
public:
    ScopeGridButton();

protected:
    void paintButton(juce::Graphics& graphics, bool highlighted, bool down) override;
};

/// The scope card: the display name between its two arrows, the grid toggle,
/// buttons that cycle Colours and Rendering, and the plot.
/// In the grid the name, the arrows, and the keys act on the quadrant that was pressed last.
/// A double click on a quadrant shows its display alone, and a double click there returns to the grid.
/// The controls write the editor state, whose owner then hands the new settings back.
/// Left and Right step through the displays while the scope or one of its controls has the keyboard focus.
class ScopeView final : public juce::Component
{
public:
    ScopeView(juce::ValueTree& state, plugin_shared::ContextMenuPresenter menuPresenter);

    ~ScopeView() override = default;

    ScopeView(const ScopeView&) = delete;
    ScopeView(ScopeView&&) = delete;
    ScopeView& operator=(const ScopeView&) = delete;
    ScopeView& operator=(ScopeView&&) = delete;

    [[nodiscard]] juce::Button& getColoursButton() noexcept;
    [[nodiscard]] juce::Button& getRenderingButton() noexcept;
    [[nodiscard]] ScopePlot& getPlot() noexcept;
    void setSettings(const ScopeViewSettings& settings);
    void setVeil(float opacity);

    bool keyPressed(const juce::KeyPress& key) override;
    void paint(juce::Graphics& graphics) override;
    void paintOverChildren(juce::Graphics& graphics) override;
    void resized() override;

private:
    void showDisplayList();
    void showSelectedDisplay();
    void stepDisplay(int step);
    void toggleExpanded(std::size_t quadrant);

    /// The processor's editor settings, which the editor keeps for longer than the view.
    juce::ValueTree& editorState;
    /// Shows the list of displays.
    plugin_shared::ContextMenuPresenter presenter;
    /// The settings the title row edits.
    const ScopeChoices choices {scopeChoices()};

    /// Selects the previous display.
    ScopeStepButton previousButton {ScopeStep::previous};
    /// Shows the name of the display and opens the list of displays.
    juce::TextButton displayButton;
    /// Selects the next display.
    ScopeStepButton nextButton {ScopeStep::next};
    /// Switches between one display and the grid.
    ScopeGridButton gridButton;
    /// Shows the colours and selects the next ones.
    juce::TextButton coloursButton;
    /// Shows the rendering and selects the other one.
    juce::TextButton renderingButton;
    /// The picture.
    ScopePlot plot {
        [this](const std::size_t quadrant) { toggleExpanded(quadrant); },
        [this] { showSelectedDisplay(); },
    };
    /// Opacity of the panel colour over the whole card, or 0 without a veil.
    float veilOpacity {0.0F};
};
}  // namespace esgrove::ms_control
