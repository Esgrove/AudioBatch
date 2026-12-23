/// Declares ScopeView, the card of the stereo scope with its title row and its plot.

#pragma once

#include "Parameters.h"
#include "scope/ScopeChoices.h"
#include "scope/ScopePlot.h"
#include "shared/ui/ContextMenu.h"

#include <juce_gui_basics/juce_gui_basics.h>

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

/// The scope card: the display name between its two arrows, buttons that cycle Colours and Rendering, and the plot.
/// The title row stays outside the plot, because on Windows the native OpenGL window covers its siblings.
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

    [[nodiscard]] ScopePlot& getPlot() noexcept;
    void setSettings(const ScopeViewSettings& settings);

    bool keyPressed(const juce::KeyPress& key) override;
    void paint(juce::Graphics& graphics) override;
    void resized() override;

private:
    void showDisplayList();
    void stepDisplay(int step);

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
    /// Shows the colours and selects the next ones.
    juce::TextButton coloursButton;
    /// Shows the rendering and selects the other one.
    juce::TextButton renderingButton;
    /// The picture.
    ScopePlot plot;
};
}  // namespace esgrove::ms_control
