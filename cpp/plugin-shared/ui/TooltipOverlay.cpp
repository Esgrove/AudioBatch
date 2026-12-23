/// Implements TooltipOverlay: finding the tooltip under the pointer, the rest delay,
/// the time-based fade and slide, the placement inside the editor or in a desktop window, and the bubble painting.

#include "plugin-shared/ui/TooltipOverlay.h"

#include "plugin-shared/ui/DesktopOverlay.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/Theme.h"

#include <algorithm>
#include <cmath>

namespace esgrove::plugin_shared
{
namespace
{
/// Time the pointer rests over a control before its tooltip appears, in seconds.
constexpr double REST_SECONDS {0.55};
/// Time the bubble takes to fade in, in seconds.
constexpr double FADE_IN_SECONDS {0.12};
/// Time the bubble takes to fade out, in seconds.
constexpr double FADE_OUT_SECONDS {0.08};
/// Pointer movement that counts as moving rather than resting, in pixels.
constexpr float MOVE_THRESHOLD {2.0F};
/// Distance the bubble slides up while it fades in, in pixels.
constexpr float SLIDE_DISTANCE {5.0F};
/// Widest the text of a bubble wraps at, in pixels.
constexpr float MAX_TEXT_WIDTH {300.0F};
/// Font height of the tooltip text.
constexpr float FONT_HEIGHT {13.0F};
/// Space between the text and the bubble edge, in pixels.
constexpr int PADDING {8};
/// Room around the bubble for its shadow and slide, in pixels.
constexpr int MARGIN {10};
/// Offset of the bubble from the pointer, in pixels.
constexpr juce::Point<int> POINTER_OFFSET {14, 20};
/// Opacity of the bubble background.
constexpr float BACKGROUND_ALPHA {0.97F};
/// Radius of the bubble shadow, in pixels.
constexpr int SHADOW_RADIUS {10};
/// Opacity of the bubble shadow.
constexpr float SHADOW_ALPHA {0.55F};
}  // namespace

/// Creates a hidden overlay for the tooltips of a root component, which never takes mouse clicks.
/// The bubble is transparent outside its shape, and a desktop bubble joins the desktop only while it is shown.
TooltipOverlay::TooltipOverlay(juce::Component& rootComponent, const OverlayPlacement overlayPlacement) :
    root(rootComponent),
    placement(overlayPlacement)
{
    setOpaque(false);
    setInterceptsMouseClicks(false, false);
    setVisible(false);
}

/// Releases the overlay's value-owned text and layout while its root still exists.
TooltipOverlay::~TooltipOverlay() = default;

/// Returns the text of the bubble being shown or fading out, empty before the first tooltip.
const juce::String& TooltipOverlay::getShownText() const noexcept
{
    return text;
}

/// Returns whether the bubble is a child of its root or its own desktop window.
OverlayPlacement TooltipOverlay::getPlacement() const noexcept
{
    return placement;
}

/// Advances the tooltip by the time since the last display refresh, reading the main mouse source.
void TooltipOverlay::advance(const double seconds)
{
    const auto source = juce::Desktop::getInstance().getMainMouseSource();
    advance(
        seconds,
        {
            .screenPosition = source.getScreenPosition(),
            .componentUnderPointer = source.getComponentUnderMouse(),
            .buttonDown = juce::ModifierKeys::currentModifiers.isAnyMouseButtonDown(),
        }
    );
}

/// Advances the tooltip by the time since the last display refresh for a pointer state,
/// which tests supply directly instead of moving the system pointer.
/// A tooltip appears once the pointer has rested over its control for REST_SECONDS,
/// and fades out when the pointer moves to a control with another tooltip or none, or a button goes down.
void TooltipOverlay::advance(const double seconds, const TooltipPointer& pointerState)
{
    const auto pointer = pointerState.screenPosition;
    if (!pointerInitialized) {
        lastPointer = pointer;
        pointerInitialized = true;
    }
    const bool moved = pointer.getDistanceFrom(lastPointer) > MOVE_THRESHOLD;
    if (moved) {
        lastPointer = pointer;
    }
    if (pointerState.buttonDown) {
        suppressed = true;
    } else if (moved) {
        suppressed = false;
    }

    const auto candidate = suppressed ? juce::String() : tooltipUnder(pointerState.componentUnderPointer);
    if (candidate.isEmpty() || candidate != text) {
        showing = false;
    }
    if (!showing) {
        restSeconds = moved || candidate.isEmpty() ? 0.0 : restSeconds + seconds;
        if (opacity <= 0.0F && restSeconds >= REST_SECONDS && candidate.isNotEmpty()) {
            text = candidate;
            showing = true;
            placeNear(root.getLocalPoint(nullptr, pointer.roundToInt()));
            toFront(false);
        }
    }

    const auto step = static_cast<float>(seconds / (showing ? FADE_IN_SECONDS : FADE_OUT_SECONDS));
    const float previous = opacity;
    opacity = std::clamp(opacity + (showing ? step : -step), 0.0F, 1.0F);
    if (opacity <= 0.0F) {
        hide();
        return;
    }
    setVisible(true);
    if (!juce::approximatelyEqual(previous, opacity)) {
        // A desktop bubble fades in paint, because transparent windows apply window alpha differently per platform.
        if (placement == OverlayPlacement::child) {
            setAlpha(opacity);
        }
        repaint();
    }
}

/// Moves the bubble between the root and its own desktop window, hiding a shown one.
/// A child bubble joins the root above its other children, and a desktop bubble leaves it.
void TooltipOverlay::setPlacement(const OverlayPlacement newPlacement)
{
    if (placement == newPlacement) {
        return;
    }
    hide();
    showing = false;
    restSeconds = 0.0;
    opacity = 0.0F;
    placement = newPlacement;
    if (placement == OverlayPlacement::child) {
        root.addChildComponent(this);
        return;
    }
    if (auto* parent = getParentComponent()) {
        parent->removeChildComponent(this);
    }
    // A desktop bubble fades in paint, so its component stays opaque.
    setAlpha(1.0F);
}

/// Adds the tooltips of another component, such as a Settings callout in its own desktop window.
/// The overlay keeps only a safe pointer, so the component may go away at any time.
void TooltipOverlay::setSecondaryRoot(juce::Component* component)
{
    secondaryRoot = component;
}

/// Draws a desktop bubble at the root's scale, so it matches the editor inside a scaled plugin window.
float TooltipOverlay::getDesktopScaleFactor() const
{
    if (placement == OverlayPlacement::desktop && isOnDesktop()) {
        return desktopScaleMatching(*this, root) * juce::Desktop::getInstance().getGlobalScaleFactor();
    }
    return juce::Component::getDesktopScaleFactor();
}

/// Paints the bubble with its shadow, sliding up into place as it fades in.
void TooltipOverlay::paint(juce::Graphics& graphics)
{
    const float slide = (1.0F - opacity) * SLIDE_DISTANCE;
    const auto bubble = getLocalBounds().reduced(MARGIN).toFloat().translated(0.0F, slide);

    const bool fadeInPaint = placement == OverlayPlacement::desktop && opacity < 1.0F;
    if (fadeInPaint) {
        graphics.beginTransparencyLayer(opacity);
    }
    juce::Path outline;
    outline.addRoundedRectangle(bubble, plugin_shared::corner_radius::PANEL);
    juce::DropShadow(juce::Colours::black.withAlpha(SHADOW_ALPHA), SHADOW_RADIUS, {0, 2})
        .drawForPath(graphics, outline);
    graphics.setColour(juce::Colour(plugin_shared::activePalette().field).withAlpha(BACKGROUND_ALPHA));
    graphics.fillPath(outline);
    graphics.setColour(juce::Colour(plugin_shared::activePalette().control));
    graphics.strokePath(outline, juce::PathStrokeType(1.0F));
    layout.draw(graphics, bubble.reduced(static_cast<float>(PADDING)));
    if (fadeInPaint) {
        graphics.endTransparencyLayer();
    }
}

/// Returns the tooltip of the component under the pointer, or of its nearest parent with one,
/// when that component is inside the root or the secondary root. Returns an empty string otherwise.
juce::String TooltipOverlay::tooltipUnder(juce::Component* component) const
{
    const auto contains = [component](const juce::Component* owner) {
        return owner != nullptr && component != nullptr && (component == owner || owner->isParentOf(component));
    };
    const juce::Component* owner = nullptr;
    if (contains(&root)) {
        owner = &root;
    } else if (contains(secondaryRoot.getComponent())) {
        owner = secondaryRoot.getComponent();
    } else {
        return {};
    }
    for (; component != nullptr && component != owner; component = component->getParentComponent()) {
        if (auto* client = dynamic_cast<juce::TooltipClient*>(component)) {
            if (auto tooltip = client->getTooltip(); tooltip.isNotEmpty()) {
                return tooltip;
            }
        }
    }
    return {};
}

/// Hides the bubble once it has faded out.
/// A desktop bubble also leaves the desktop, so its window never outlives the host window that owns it.
void TooltipOverlay::hide()
{
    setVisible(false);
    if (placement == OverlayPlacement::desktop && isOnDesktop()) {
        removeFromDesktop();
    }
}

/// Lays out the text and places the bubble below and to the right of the pointer, kept inside the root.
/// A desktop bubble takes the same place on screen in its own window, owned by the root's window.
void TooltipOverlay::placeNear(const juce::Point<int> pointer)
{
    juce::AttributedString attributed;
    attributed.append(
        text, plugin_shared::textFont(FONT_HEIGHT), juce::Colour(plugin_shared::activePalette().textStrong)
    );
    attributed.setWordWrap(juce::AttributedString::byWord);
    layout.createLayout(attributed, MAX_TEXT_WIDTH);

    const int width = juce::roundToInt(std::ceil(layout.getWidth())) + (PADDING + MARGIN) * 2;
    const int height = juce::roundToInt(std::ceil(layout.getHeight())) + (PADDING + MARGIN) * 2;
    auto bounds
        = juce::Rectangle<int>(width, height).withPosition(pointer + POINTER_OFFSET - juce::Point {MARGIN, MARGIN});
    bounds = bounds.constrainedWithin(root.getLocalBounds());
    if (bounds.contains(pointer)) {
        // Below the pointer would cover it, so the bubble goes above it.
        bounds.setY(std::max(0, pointer.y - height - POINTER_OFFSET.y / 2));
    }
    if (placement == OverlayPlacement::child) {
        setBounds(bounds);
        return;
    }
    if (!isOnDesktop()) {
        // A temporary window without a taskbar entry that ignores keys and the pointer.
        // JUCE's style flags are signed enumerators, so they combine as unsigned bits.
        constexpr auto styleFlags = static_cast<int>(
            static_cast<unsigned>(juce::ComponentPeer::windowIsTemporary)
            | static_cast<unsigned>(juce::ComponentPeer::windowIgnoresKeyPresses)
            | static_cast<unsigned>(juce::ComponentPeer::windowIgnoresMouseClicks)
        );
        addToDesktop(juce::DesktopWindowOptions().withStyleFlags(styleFlags).withAssociatedComponent(&root));
    }
    // The window's native scale follows its monitor, so it is placed again once it has moved there.
    setBounds(desktopAreaFor(root, bounds, desktopScaleMatching(*this, root)));
    setBounds(desktopAreaFor(root, bounds, desktopScaleMatching(*this, root)));
}
}  // namespace esgrove::plugin_shared
