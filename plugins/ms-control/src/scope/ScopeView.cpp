/// Implements ScopeView: the title row, its actions on the editor state, and the card around the plot.

#include "scope/ScopeView.h"

#include "Parameters.h"
#include "scope/ScopeChoices.h"
#include "scope/ScopePlot.h"
#include "shared/ui/ContextMenu.h"
#include "shared/ui/PluginLookAndFeel.h"
#include "shared/ui/SettingsChoices.h"
#include "shared/ui/Theme.h"

#include <cstddef>
#include <utility>

namespace esgrove::ms_control
{
namespace
{
/// Space between the edge of the card and its contents.
constexpr int PADDING {8};
/// Height of the title row.
constexpr int TITLE_HEIGHT {24};
/// Gap between the title row and the plot.
constexpr int TITLE_GAP {6};
/// Width of a step button.
constexpr int STEP_WIDTH {22};
/// Width of the Colours and Rendering buttons, which fits "Frequency" and "Particles".
constexpr int CYCLE_WIDTH {74};
/// Gap between the controls of the title row.
constexpr int CONTROL_GAP {4};
/// Size of the arrow of a step button.
constexpr float ARROW_WIDTH {5.0F};
constexpr float ARROW_HEIGHT {10.0F};
/// Stroke width of the arrow of a step button.
constexpr float ARROW_STROKE_WIDTH {1.5F};

/// Gives a control its stable id and its place among the tab stops.
void identify(juce::Button& button, const juce::String& componentId, juce::Component& parent)
{
    button.setComponentID(componentId);
    button.setWantsKeyboardFocus(true);
    parent.addAndMakeVisible(button);
}

/// Shows a choice on its button, whose accessible name tells both the setting and its value.
void showChoice(juce::Button& button, const juce::String& caption, const juce::String& value)
{
    button.setButtonText(value);
    button.setTitle(caption + ": " + value);
}
}  // namespace

/// Creates a button without a name, which its owner sets.
ScopeStepButton::ScopeStepButton(const ScopeStep direction) : Button({}), step(direction) {}

/// Draws the arrow, which brightens under the pointer.
void ScopeStepButton::paintButton(juce::Graphics& graphics, const bool highlighted, const bool down)
{
    const auto icon = getLocalBounds().toFloat().withSizeKeepingCentre(ARROW_WIDTH, ARROW_HEIGHT);
    const bool backwards = step == ScopeStep::previous;
    const float tip = backwards ? icon.getX() : icon.getRight();
    const float edge = backwards ? icon.getRight() : icon.getX();
    juce::Path arrow;
    arrow.startNewSubPath(edge, icon.getY());
    arrow.lineTo(tip, icon.getCentreY());
    arrow.lineTo(edge, icon.getBottom());
    const auto& palette = plugin_shared::activePalette();
    graphics.setColour(juce::Colour(highlighted || down ? palette.textStrong : palette.textSecondary));
    graphics.strokePath(
        arrow, juce::PathStrokeType(ARROW_STROKE_WIDTH, juce::PathStrokeType::curved, juce::PathStrokeType::rounded)
    );
}

/// Creates the controls. The state belongs to the editor, which outlives the view,
/// and the presenter shows the list of displays.
ScopeView::ScopeView(juce::ValueTree& state, plugin_shared::ContextMenuPresenter menuPresenter) :
    editorState(state),
    presenter(std::move(menuPresenter))
{
    setComponentID("scope");
    setTitle("Stereo scope");
    setWantsKeyboardFocus(true);
    setFocusContainerType(juce::Component::FocusContainerType::focusContainer);
    identify(previousButton, "scope-previous", *this);
    previousButton.setTitle("Previous display");
    previousButton.setTooltip("Previous display (Left)");
    previousButton.onClick = [this] { stepDisplay(-1); };
    identify(displayButton, "scope-display", *this);
    displayButton.setTooltip("Choose the display");
    displayButton.onClick = [this] { showDisplayList(); };
    identify(nextButton, "scope-next", *this);
    nextButton.setTitle("Next display");
    nextButton.setTooltip("Next display (Right)");
    nextButton.onClick = [this] { stepDisplay(1); };
    identify(coloursButton, "scope-colours", *this);
    coloursButton.setTooltip(choices.colours.tooltip);
    coloursButton.onClick = [this] { cycleSettingsChoice(choices.colours, editorState, 1); };
    identify(renderingButton, "scope-rendering", *this);
    renderingButton.setTooltip(choices.rendering.tooltip);
    renderingButton.onClick = [this] { cycleSettingsChoice(choices.rendering, editorState, 1); };
    addAndMakeVisible(plot);
    setSettings(scopeViewSettings(editorState));
}

/// Returns the plot, which the editor feeds and may attach its OpenGL context to.
ScopePlot& ScopeView::getPlot() noexcept
{
    return plot;
}

/// Shows the settings on the title row and in the plot.
void ScopeView::setSettings(const ScopeViewSettings& settings)
{
    const auto label = [](const plugin_shared::SettingsChoice& choice, const auto selected) {
        return choice.options.at(static_cast<std::size_t>(selected)).label;
    };
    showChoice(displayButton, choices.display.caption, label(choices.display, settings.display));
    showChoice(coloursButton, choices.colours.caption, label(choices.colours, settings.colours));
    showChoice(renderingButton, choices.rendering.caption, label(choices.rendering, settings.rendering));
    plot.setSettings(settings);
}

/// Steps through the displays with Left and Right.
bool ScopeView::keyPressed(const juce::KeyPress& key)
{
    if (key == juce::KeyPress(juce::KeyPress::leftKey)) {
        stepDisplay(-1);
        return true;
    }
    if (key == juce::KeyPress(juce::KeyPress::rightKey)) {
        stepDisplay(1);
        return true;
    }
    return false;
}

/// Fills the card around the plot, which stays unpainted so an editor-wide OpenGL picture shows through.
void ScopeView::paint(juce::Graphics& graphics)
{
    juce::Path card;
    card.setUsingNonZeroWinding(false);
    card.addRoundedRectangle(getLocalBounds().toFloat(), plugin_shared::corner_radius::PANEL);
    card.addRectangle(plot.getBounds());
    graphics.setColour(juce::Colour(plugin_shared::activePalette().panel));
    graphics.fillPath(card);
}

/// Lays out the title row above the plot, which takes the rest of the card.
/// The name takes the width that the other controls leave.
void ScopeView::resized()
{
    auto area = getLocalBounds().reduced(PADDING);
    auto title = area.removeFromTop(TITLE_HEIGHT);
    area.removeFromTop(TITLE_GAP);
    plot.setBounds(area);
    previousButton.setBounds(title.removeFromLeft(STEP_WIDTH));
    renderingButton.setBounds(title.removeFromRight(CYCLE_WIDTH));
    title.removeFromRight(CONTROL_GAP);
    coloursButton.setBounds(title.removeFromRight(CYCLE_WIDTH));
    title.removeFromRight(CONTROL_GAP);
    nextButton.setBounds(title.removeFromRight(STEP_WIDTH));
    displayButton.setBounds(title);
}

/// Opens the list of displays below the name, with the current one ticked.
/// A choice after the view is gone does nothing.
void ScopeView::showDisplayList()
{
    juce::PopupMenu menu;
    const auto selected = choices.display.selectedIndex(editorState);
    for (std::size_t index = 0; index < choices.display.options.size(); ++index) {
        const juce::Component::SafePointer<ScopeView> safeThis(this);
        menu.addItem(choices.display.options.at(index).label, true, index == selected, [safeThis, index] {
            if (safeThis != nullptr) {
                plugin_shared::applySettingsChoice(safeThis->choices.display, safeThis->editorState, index);
            }
        });
    }
    presenter(std::move(menu), juce::PopupMenu::Options().withTargetComponent(displayButton));
}

/// Selects the display a number of steps after the current one, wrapping at both ends.
void ScopeView::stepDisplay(const int step)
{
    cycleSettingsChoice(choices.display, editorState, step);
}
}  // namespace esgrove::ms_control
