/// Implements DisplayDisclosure: the always-visible line chevron, its hover tab, and the collapsed restore rows.
/// Pointer focus stays quiet while keyboard traversal retains a neutral focus cue.

#include "plugin-shared/ui/DisplayDisclosure.h"

#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/Theme.h"

#include <algorithm>
#include <cmath>

namespace esgrove::plugin_shared
{
namespace
{
/// Length of the chevron along the edge of its section, in pixels.
constexpr float CHEVRON_LENGTH {14.0F};
/// Depth of the chevron from its ends to its tip, which is flat so that it fits the gaps between the sections,
/// in pixels.
constexpr float CHEVRON_DEPTH {5.0F};
/// Stroke width of the chevron, in pixels.
constexpr float CHEVRON_STROKE_WIDTH {1.5F};
/// Length of the tab behind the highlighted chevron, in pixels.
constexpr float TAB_LENGTH {30.0F};
/// Thickness of the tab, which fits the gap between two sections, in pixels.
constexpr float TAB_THICKNESS {8.0F};
/// Opacity of the secondary text colour in the resting chevron.
/// It keeps the chevron readable on the window and panel backgrounds of both themes without competing with content.
constexpr float REST_ALPHA {0.8F};
/// Opacity of the outline that marks keyboard focus.
constexpr float FOCUS_OUTLINE_ALPHA {0.6F};
/// Narrow proximity across the edge of the section keeps the highlight contextual
/// instead of following the pointer through the section.
constexpr float ACTIVATION_LENGTHWISE_PADDING {21.0F};
constexpr float ACTIVATION_CROSSWISE_PADDING {6.0F};
/// A finite eased fade has no delay or long exponential tail after the pointer leaves.
constexpr double FADE_IN_SECONDS {0.14};
constexpr double FADE_OUT_SECONDS {0.1};
constexpr float LABEL_HEIGHT {11.0F};
constexpr float LABEL_INSET {4.0F};

/// Returns the direction that points away from the given one.
DisclosureDirection opposite(const DisclosureDirection direction)
{
    switch (direction) {
        case DisclosureDirection::up:
            return DisclosureDirection::down;
        case DisclosureDirection::down:
            return DisclosureDirection::up;
        case DisclosureDirection::left:
            return DisclosureDirection::right;
        case DisclosureDirection::right:
            break;
    }
    return DisclosureDirection::left;
}
}  // namespace

/// Creates a focusable toggle whose state describes display visibility.
DisplayDisclosure::DisplayDisclosure(
    const juce::String& name,
    const bool showCollapsedLabel,
    const DisclosureDirection closingDirection
) :
    Button(name),
    displayName(name),
    labelWhenCollapsed(showCollapsedLabel),
    closing(closingDirection)
{
    setWantsKeyboardFocus(true);
    setHasFocusOutline(false);
    getProperties().set(OWN_FOCUS_INDICATOR_PROPERTY, true);
    setToggleable(true);
    setExpanded(true);
}

/// Returns the way the chevron points: the way its section closes while it is open,
/// and back the way it opens while it is closed.
DisclosureDirection DisplayDisclosure::getIndicatorDirection() const
{
    return getToggleState() ? closing : opposite(closing);
}

/// Returns the colour of the chevron for the current highlight in the active theme.
/// It fades from the quiet resting colour to the strongest text colour, which a press or keyboard focus also uses.
juce::Colour DisplayDisclosure::getIndicatorColour() const
{
    const auto& palette = activePalette();
    const float highlight = isDown() || (keyboardFocus && hasKeyboardFocus(false)) ? 1.0F : getHighlight();
    return juce::Colour(palette.textSecondary)
        .withAlpha(REST_ALPHA)
        .interpolatedWith(juce::Colour(palette.textStrong), highlight);
}

/// Restricts the highlight to the immediate neighbourhood of the chevron, even on a full-width restore row.
juce::Rectangle<float> DisplayDisclosure::getActivationBounds() const
{
    return isSideways() ? getTabBounds().expanded(ACTIVATION_CROSSWISE_PADDING, ACTIVATION_LENGTHWISE_PADDING)
                        : getTabBounds().expanded(ACTIVATION_LENGTHWISE_PADDING, ACTIVATION_CROSSWISE_PADDING);
}

/// Returns the painted chevron's geometry, which the editor aligns with the gap above the section.
juce::Rectangle<float> DisplayDisclosure::getIndicatorBounds() const
{
    return getCentredBounds(CHEVRON_LENGTH, CHEVRON_DEPTH);
}

/// Returns the tab that appears behind the highlighted chevron.
juce::Rectangle<float> DisplayDisclosure::getTabBounds() const
{
    return getCentredBounds(TAB_LENGTH, TAB_THICKNESS);
}

/// Reports whether the pointer is near enough for the highlight, independently of keyboard focus styling.
bool DisplayDisclosure::isHighlighted() const
{
    return highlightTarget;
}

/// Reports whether the chevron is drawn.
/// A labelled restore handle too narrow for its label beside the chevron, such as the History handle,
/// shows only the label.
bool DisplayDisclosure::isIndicatorShown() const
{
    if (getToggleState() || !labelWhenCollapsed) {
        return true;
    }
    const float labelRight = LABEL_INSET + juce::GlyphArrangement::getStringWidth(textFont(LABEL_HEIGHT), displayName);
    return labelRight + LABEL_INSET <= getTabBounds().getX();
}

/// Reports whether the chevron points down.
bool DisplayDisclosure::isIndicatorPointingDown() const
{
    return getIndicatorDirection() == DisclosureDirection::down;
}

/// Eases the current fade progress into the strength of the highlight, from 0 at rest to 1.
float DisplayDisclosure::getHighlight() const
{
    const float eased = highlightProgress * highlightProgress * (3.0F - 2.0F * highlightProgress);
    return eased;
}

/// Advances from the editor's display refresh without an independent timer or delayed hide callback.
void DisplayDisclosure::advance(const double seconds)
{
    if (!std::isfinite(seconds) || seconds <= 0.0) {
        return;
    }
    const auto step = static_cast<float>(seconds / (highlightTarget ? FADE_IN_SECONDS : FADE_OUT_SECONDS));
    const float next = std::clamp(highlightProgress + (highlightTarget ? step : -step), 0.0F, 1.0F);
    if (!juce::approximatelyEqual(next, highlightProgress)) {
        highlightProgress = next;
        repaint();
    }
}

/// Updates the accessible action and visible collapsed label together.
void DisplayDisclosure::setExpanded(const bool expanded)
{
    const auto action = (expanded ? "Hide " : "Show ") + displayName;
    if (getToggleState() == expanded && getTitle() == action) {
        return;
    }
    setToggleState(expanded, juce::dontSendNotification);
    setTitle(action);
    setDescription(action);
    setTooltip(action);
    repaint();
}

/// Changes the fade target without changing the pointer hit target or keyboard focusability.
void DisplayDisclosure::setHighlighted(const bool shouldHighlight)
{
    if (highlightTarget != shouldHighlight) {
        highlightTarget = shouldHighlight;
        repaint();
    }
}

/// Retargets the fade immediately when the pointer crosses the small local proximity region.
void DisplayDisclosure::setPointerPosition(const juce::Point<float> position)
{
    setHighlighted(isEnabled() && isVisible() && getActivationBounds().contains(position));
}

/// Shows a neutral outline only when keyboard traversal acquired the focus.
void DisplayDisclosure::focusGained(const juce::Component::FocusChangeType cause)
{
    keyboardFocus = cause == juce::Component::focusChangedByTabKey;
    juce::Button::focusGained(cause);
    repaint();
}

/// Clears the traversal cue when focus leaves the section action.
void DisplayDisclosure::focusLost(const juce::Component::FocusChangeType cause)
{
    keyboardFocus = false;
    juce::Button::focusLost(cause);
    repaint();
}

/// Draws the collapsed label, the tab of a highlighted, pressed, or focused handle, and the chevron over it,
/// without painting a selected section background.
void DisplayDisclosure::paintButton(juce::Graphics& graphics, const bool /*highlighted*/, const bool /*down*/)
{
    const auto& palette = activePalette();
    const auto area = getLocalBounds().toFloat();
    const bool labelled = !getToggleState() && labelWhenCollapsed;
    if (labelled) {
        graphics.setColour(juce::Colour(palette.textSecondary));
        graphics.setFont(textFont(LABEL_HEIGHT));
        graphics.drawText(displayName, area.reduced(LABEL_INSET, 0.0F), juce::Justification::centredLeft);
    }
    const bool focused = keyboardFocus && hasKeyboardFocus(false);
    const auto tab = getTabBounds();
    const float tabRadius = std::min(tab.getWidth(), tab.getHeight()) * 0.5F;
    const float tabAlpha = isDown() || focused ? 1.0F : getHighlight();
    if (isIndicatorShown() && tabAlpha > 0.0F) {
        graphics.setColour(juce::Colour(palette.control).withAlpha(tabAlpha));
        graphics.fillRoundedRectangle(tab, tabRadius);
    }
    if (focused) {
        // A labelled restore row is the whole target, so the outline follows it rather than the tab.
        graphics.setColour(juce::Colour(palette.textSecondary).withAlpha(FOCUS_OUTLINE_ALPHA));
        if (labelled) {
            graphics.drawRoundedRectangle(area.reduced(1.0F), corner_radius::CONTROL, 1.0F);
        } else {
            graphics.drawRoundedRectangle(tab.expanded(1.0F), tabRadius + 1.0F, 1.0F);
        }
    }
    if (!isIndicatorShown()) {
        return;
    }
    const auto icon = getIndicatorBounds().reduced(CHEVRON_STROKE_WIDTH * 0.5F);
    const auto direction = getIndicatorDirection();
    juce::Path chevron;
    if (isSideways()) {
        const bool rightwards = direction == DisclosureDirection::right;
        const float tip = rightwards ? icon.getRight() : icon.getX();
        const float edge = rightwards ? icon.getX() : icon.getRight();
        chevron.startNewSubPath(edge, icon.getY());
        chevron.lineTo(tip, icon.getCentreY());
        chevron.lineTo(edge, icon.getBottom());
    } else {
        const bool downwards = direction == DisclosureDirection::down;
        const float tip = downwards ? icon.getBottom() : icon.getY();
        const float edge = downwards ? icon.getY() : icon.getBottom();
        chevron.startNewSubPath(icon.getX(), edge);
        chevron.lineTo(icon.getCentreX(), tip);
        chevron.lineTo(icon.getRight(), edge);
    }
    graphics.setColour(getIndicatorColour());
    graphics.strokePath(
        chevron, juce::PathStrokeType(CHEVRON_STROKE_WIDTH, juce::PathStrokeType::curved, juce::PathStrokeType::rounded)
    );
}

/// Returns bounds centred in the component with their length along the edge of the section,
/// which is vertical for a section that closes sideways.
juce::Rectangle<float> DisplayDisclosure::getCentredBounds(const float length, const float thickness) const
{
    const auto area = getLocalBounds().toFloat();
    return isSideways() ? area.withSizeKeepingCentre(thickness, length) : area.withSizeKeepingCentre(length, thickness);
}

/// Reports whether the section closes to the left or the right.
bool DisplayDisclosure::isSideways() const
{
    return closing == DisclosureDirection::left || closing == DisclosureDirection::right;
}
}  // namespace esgrove::plugin_shared
