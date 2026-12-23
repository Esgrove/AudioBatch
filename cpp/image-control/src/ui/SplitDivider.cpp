/// Implements SplitDivider: the hover grip, the resize cursor, and the drag reports.

#include "ui/SplitDivider.h"

#include "plugin-shared/ui/Theme.h"

#include <functional>
#include <utility>

namespace esgrove::image_control
{
namespace
{
/// Width of the grip, or of each of its two parts around a handle, in pixels.
constexpr float GRIP_WIDTH {48.0F};
/// Height of the grip, in pixels.
constexpr float GRIP_HEIGHT {4.0F};
/// The ordinary keyboard step is easy to see, while Shift retains single-pixel control.
constexpr int KEYBOARD_STEP {8};

/// Returns a pointer event's y position in the coordinates of the divider's parent, or of the divider without one.
float parentY(const juce::MouseEvent& event)
{
    const auto* parent = event.eventComponent->getParentComponent();
    const auto screen = event.eventComponent->localPointToGlobal(event.position);
    return parent != nullptr ? parent->getLocalPoint(nullptr, screen).y : event.position.y;
}
}  // namespace

/// Names the resize affordance and makes it reachable without a pointer.
SplitDivider::SplitDivider()
{
    setComponentID("displayBandDivider");
    setName("Spectrogram and band controls divider");
    setTitle(getName());
    setDescription("Drag vertically or use Up and Down arrows to resize. Hold Shift for single-pixel steps.");
    setWantsKeyboardFocus(true);
    setHasFocusOutline(true);
    setMouseCursor(juce::MouseCursor::UpDownResizeCursor);
}

/// Reports whether pointer interaction or keyboard focus needs the otherwise hidden resize affordance.
bool SplitDivider::isGripVisible() const
{
    return hovered || dragging || hasKeyboardFocus(false);
}

/// Releases a captured pointer drag before its layout is hidden or replaced.
void SplitDivider::cancelDrag()
{
    dragging = false;
    repaint();
}

/// Cancels captured movement as soon as this divider is hidden.
void SplitDivider::visibilityChanged()
{
    if (!isVisible()) {
        cancelDrag();
    }
}

/// Sets the callback that receives vertical movement since the previous drag report, in pixels, positive downwards.
void SplitDivider::setDragCallback(std::function<void(int)> callback)
{
    onDrag = std::move(callback);
}

/// Sets the width that the grip leaves free in its middle, for a handle that the editor places over the divider.
/// Zero keeps the grip in one piece.
void SplitDivider::setGripGap(const float width)
{
    if (!juce::approximatelyEqual(gripGap, width)) {
        gripGap = width;
        repaint();
    }
}

/// Shows the grip only during hover, dragging, or keyboard focus, in one piece or as two parts around the gap.
void SplitDivider::paint(juce::Graphics& graphics)
{
    const bool focused = hasKeyboardFocus(false);
    if (!isGripVisible()) {
        return;
    }
    graphics.setColour(
        juce::Colour(
            dragging || focused ? plugin_shared::activePalette().textSecondary : plugin_shared::activePalette().muted
        )
    );
    const auto bounds = getLocalBounds().toFloat();
    if (gripGap <= 0.0F) {
        graphics.fillRoundedRectangle(bounds.withSizeKeepingCentre(GRIP_WIDTH, GRIP_HEIGHT), GRIP_HEIGHT * 0.5F);
        return;
    }
    const auto span = bounds.withSizeKeepingCentre(gripGap + GRIP_WIDTH * 2.0F, GRIP_HEIGHT);
    graphics.fillRoundedRectangle(span.withWidth(GRIP_WIDTH), GRIP_HEIGHT * 0.5F);
    graphics.fillRoundedRectangle(span.withLeft(span.getRight() - GRIP_WIDTH), GRIP_HEIGHT * 0.5F);
}

/// Routes plain arrow keys through the same editor clamp as pointer movement, leaving host shortcuts untouched.
bool SplitDivider::keyPressed(const juce::KeyPress& key)
{
    const auto modifiers = key.getModifiers();
    if (!isEnabled() || dragging || modifiers.isCommandDown() || modifiers.isCtrlDown() || modifiers.isAltDown()) {
        return false;
    }
    const int keyCode = key.getKeyCode();
    if (keyCode != juce::KeyPress::upKey && keyCode != juce::KeyPress::downKey) {
        return false;
    }
    if (onDrag) {
        const int step = modifiers.isShiftDown() ? 1 : KEYBOARD_STEP;
        onDrag(keyCode == juce::KeyPress::upKey ? -step : step);
    }
    return true;
}

/// Brightens the grip while it is the keyboard resize target.
void SplitDivider::focusGained(juce::Component::FocusChangeType /*cause*/)
{
    repaint();
}

/// Repaints the hover-only grip after focus leaves.
void SplitDivider::focusLost(juce::Component::FocusChangeType /*cause*/)
{
    repaint();
}

/// Shows the grip.
void SplitDivider::mouseEnter(const juce::MouseEvent& /*event*/)
{
    hovered = true;
    repaint();
}

/// Hides the grip when the pointer leaves unless dragging or keyboard focus still needs it.
void SplitDivider::mouseExit(const juce::MouseEvent& /*event*/)
{
    hovered = false;
    repaint();
}

/// Starts a drag.
/// A popup press starts none, also as a Control click on macOS, which holds the left button.
void SplitDivider::mouseDown(const juce::MouseEvent& event)
{
    if (!isEnabled() || event.mods.isPopupMenu()
        || event.mods.withOnlyMouseButtons().getRawFlags() != juce::ModifierKeys::leftButtonModifier)
    {
        return;
    }
    dragging = true;
    lastParentY = parentY(event);
    repaint();
}

/// Reports the movement since the previous report, in whole pixels of the divider's parent.
/// The divider moves with the layout but its parent does not, so the movement is measured in the parent,
/// which also converts the screen movement into the parent's scaled units.
/// The fraction of a pixel that a report leaves out is kept for the next one.
void SplitDivider::mouseDrag(const juce::MouseEvent& event)
{
    if (!isEnabled() || !dragging
        || event.mods.withOnlyMouseButtons().getRawFlags() != juce::ModifierKeys::leftButtonModifier)
    {
        return;
    }
    const int delta = juce::roundToInt(parentY(event) - lastParentY);
    if (delta == 0) {
        return;
    }
    lastParentY += static_cast<float>(delta);
    if (onDrag) {
        onDrag(delta);
    }
}

/// Ends the drag.
void SplitDivider::mouseUp(const juce::MouseEvent& /*event*/)
{
    cancelDrag();
}
}  // namespace esgrove::image_control
