/// Implements ScopeView: the title row, its actions on the editor state, and the card around the plot.

#include "scope/ScopeView.h"

#include "Parameters.h"
#include "plugin-shared/ui/ContextMenu.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "plugin-shared/ui/Theme.h"
#include "scope/ScopeChoices.h"
#include "scope/ScopePlot.h"
#include "scope/ScopeSettings.h"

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
/// Smallest width of the display name beside those buttons, which fits the longest name.
constexpr int DISPLAY_NAME_MIN_WIDTH {96};
/// Gap between the controls of the title row.
constexpr int CONTROL_GAP {4};
/// Width of the arrow of a step button.
constexpr float ARROW_WIDTH {5.0F};
/// Height of the arrow of a step button.
constexpr float ARROW_HEIGHT {10.0F};
/// Stroke width of the arrow of a step button.
constexpr float ARROW_STROKE_WIDTH {1.5F};
/// Width of the grid button.
constexpr int GRID_WIDTH {24};
/// Size of the icon of the grid button.
constexpr float GRID_ICON_SIZE {12.0F};
/// Gap between the quadrants of the grid icon.
constexpr float GRID_ICON_GAP {2.0F};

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

/// Creates a toggle, whose owner sets its state from the settings.
ScopeGridButton::ScopeGridButton() : Button("Grid layout") {}

/// Draws four small squares, in the accent colour while the grid is on.
void ScopeGridButton::paintButton(juce::Graphics& graphics, const bool highlighted, const bool down)
{
    const auto& palette = plugin_shared::activePalette();
    const auto idle = highlighted || down ? palette.textStrong : palette.textSecondary;
    graphics.setColour(juce::Colour(getToggleState() ? palette.accent : idle));
    const auto icon = getLocalBounds().toFloat().withSizeKeepingCentre(GRID_ICON_SIZE, GRID_ICON_SIZE);
    const float side = (GRID_ICON_SIZE - GRID_ICON_GAP) * 0.5F;
    for (const auto& corner : {icon.getTopLeft(), icon.getTopRight(), icon.getBottomLeft(), icon.getBottomRight()}) {
        graphics.fillRect(juce::Rectangle<float>(side, side).withCentre(corner).constrainedWithin(icon));
    }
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
    displayButton.onClick = [this] { showDisplayList(); };
    identify(nextButton, "scope-next", *this);
    nextButton.setTitle("Next display");
    nextButton.setTooltip("Next display (Right)");
    nextButton.onClick = [this] { stepDisplay(1); };
    identify(gridButton, "scope-grid", *this);
    gridButton.setTitle("Grid layout");
    gridButton.setTooltip(choices.layout.tooltip);
    gridButton.onClick = [this] { cycleSettingsChoice(choices.layout, editorState, 1); };
    identify(coloursButton, "scope-colours", *this);
    coloursButton.setTooltip(choices.colours.tooltip);
    coloursButton.onClick = [this] { cycleSettingsChoice(choices.colours, editorState, 1); };
    identify(renderingButton, "scope-rendering", *this);
    renderingButton.setTooltip(choices.rendering.tooltip);
    renderingButton.onClick = [this] { cycleSettingsChoice(choices.rendering, editorState, 1); };
    addAndMakeVisible(plot);
    setSettings(scopeViewSettings(editorState));
}

/// Returns the button that cycles the colours, whose context menu lists them.
juce::Button& ScopeView::getColoursButton() noexcept
{
    return coloursButton;
}

/// Returns the button that switches the rendering, whose context menu lists both.
juce::Button& ScopeView::getRenderingButton() noexcept
{
    return renderingButton;
}

/// Returns the plot, which the editor feeds and places the particles behind.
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
    gridButton.setToggleState(settings.layout == ScopeLayout::grid, juce::dontSendNotification);
    showChoice(coloursButton, choices.colours.caption, label(choices.colours, settings.colours));
    showChoice(renderingButton, choices.rendering.caption, label(choices.rendering, settings.rendering));
    plot.setSettings(settings);
    showSelectedDisplay();
}

/// Covers the card with a veil of its panel colour, which looks the same as a lower opacity of the card.
/// The card keeps its full alpha, so its plot can still show the particles below the window.
void ScopeView::setVeil(const float opacity)
{
    if (!juce::exactlyEqual(std::exchange(veilOpacity, opacity), opacity)) {
        repaint();
    }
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

/// Fills the card around the plot, which paints its own area or makes it transparent.
void ScopeView::paint(juce::Graphics& graphics)
{
    graphics.setColour(juce::Colour(plugin_shared::activePalette().panel));
    graphics.fillRoundedRectangle(getLocalBounds().toFloat(), plugin_shared::corner_radius::PANEL);
}

/// Draws the veil over the title row and the plot. It lies over the particles too, because they are below the window.
void ScopeView::paintOverChildren(juce::Graphics& graphics)
{
    if (veilOpacity > 0.0F) {
        graphics.setColour(juce::Colour(plugin_shared::activePalette().panel).withAlpha(veilOpacity));
        graphics.fillRoundedRectangle(getLocalBounds().toFloat(), plugin_shared::corner_radius::PANEL);
    }
}

/// Lays out the title row above the plot, which takes the rest of the card.
/// The name takes the width that the other controls leave.
/// A card too narrow for all of them leaves out the Colours and Rendering buttons,
/// which Settings and the context menu offer too.
void ScopeView::resized()
{
    auto area = getLocalBounds().reduced(PADDING);
    auto title = area.removeFromTop(TITLE_HEIGHT);
    area.removeFromTop(TITLE_GAP);
    plot.setBounds(area);
    previousButton.setBounds(title.removeFromLeft(STEP_WIDTH));
    constexpr int navigationWidth {STEP_WIDTH * 2 + CONTROL_GAP + GRID_WIDTH};
    constexpr int cycleButtonsWidth {(CYCLE_WIDTH + CONTROL_GAP) * 2};
    const bool cyclesFit = title.getWidth() >= navigationWidth + DISPLAY_NAME_MIN_WIDTH + cycleButtonsWidth;
    for (auto* button : {&renderingButton, &coloursButton}) {
        button->setVisible(cyclesFit);
        if (cyclesFit) {
            button->setBounds(title.removeFromRight(CYCLE_WIDTH));
            title.removeFromRight(CONTROL_GAP);
        }
    }
    gridButton.setBounds(title.removeFromRight(GRID_WIDTH));
    title.removeFromRight(CONTROL_GAP);
    nextButton.setBounds(title.removeFromRight(STEP_WIDTH));
    displayButton.setBounds(title);
}

/// Opens the list of displays below the name, with the current one ticked.
/// The choice acts on the quadrant that was selected when the list opened.
/// A choice after the view is gone does nothing.
void ScopeView::showDisplayList()
{
    juce::PopupMenu menu;
    menu.setLookAndFeel(&getLookAndFeel());
    const auto choice = shownDisplayChoice(editorState, plot.getSelectedQuadrant());
    const auto selected = choice.selectedIndex(editorState);
    for (std::size_t index = 0; index < choice.options.size(); ++index) {
        const juce::Component::SafePointer<ScopeView> safeThis(this);
        menu.addItem(choice.options.at(index).label, true, index == selected, [safeThis, choice, index] {
            if (safeThis != nullptr) {
                plugin_shared::applySettingsChoice(choice, safeThis->editorState, index);
            }
        });
    }
    presenter(std::move(menu), juce::PopupMenu::Options().withTargetComponent(displayButton));
}

/// Shows the name of the single display, or of the one in the selected quadrant.
void ScopeView::showSelectedDisplay()
{
    const auto choice = shownDisplayChoice(editorState, plot.getSelectedQuadrant());
    const auto selected = choice.selectedIndex(editorState);
    showChoice(displayButton, choice.caption, choice.options.at(selected).label);
    displayButton.setTooltip(scopeDisplayExplanation(static_cast<ScopeDisplay>(selected)));
}

/// Selects the display a number of steps after the current one, wrapping at both ends.
void ScopeView::stepDisplay(const int step)
{
    cycleSettingsChoice(shownDisplayChoice(editorState, plot.getSelectedQuadrant()), editorState, step);
}

/// Shows the display of a quadrant alone, or returns to the grid, whose displays stay as they are.
void ScopeView::toggleExpanded(const std::size_t quadrant)
{
    const auto settings = scopeViewSettings(editorState);
    const bool expand = settings.layout == ScopeLayout::grid;
    if (expand) {
        plugin_shared::applySettingsChoice(
            choices.display, editorState, static_cast<std::size_t>(settings.gridDisplays.at(quadrant))
        );
    }
    const auto next = expand ? ScopeLayout::single : ScopeLayout::grid;
    plugin_shared::applySettingsChoice(choices.layout, editorState, static_cast<std::size_t>(next));
}
}  // namespace esgrove::ms_control
