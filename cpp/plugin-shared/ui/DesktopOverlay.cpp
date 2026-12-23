/// Implements the scale and position conversions for editor overlays in their own desktop windows,
/// following the rules JUCE's popup menus use inside plugin editors.

#include "plugin-shared/ui/DesktopOverlay.h"

namespace esgrove::plugin_shared
{
namespace
{
/// Returns the native scale of a component's window, or 1 before it has one.
float platformScale(const juce::Component& component)
{
    const auto* peer = component.getPeer();
    return peer != nullptr ? static_cast<float>(peer->getPlatformScaleFactor()) : 1.0F;
}
}  // namespace

/// Converts an area of the target component into the coordinates of a desktop window drawn at the given scale.
/// The position follows the target on screen, while the size stays in the target's own units,
/// so a window that returns the scale from getDesktopScaleFactor draws its content at the target's size.
juce::Rectangle<int> desktopAreaFor(const juce::Component& target, const juce::Rectangle<int> area, const float scale)
{
    const auto screenPosition = target.localPointToGlobal(area.getPosition()).toFloat();
    return area.withPosition((screenPosition / scale).roundToInt());
}

/// Returns the desktop scale that makes a window's content as large on screen as the target's.
/// Plugin hosts can give the editor a transform or a window whose native scale differs from a desktop window's,
/// so the result combines the target's transforms with the ratio of both windows' native scales.
/// The window's native scale depends on its monitor, so call this again after moving it.
float desktopScaleMatching(const juce::Component& window, const juce::Component& target)
{
    return juce::Component::getApproximateScaleFactorForComponent(&target) * platformScale(target)
        / platformScale(window);
}
}  // namespace esgrove::plugin_shared
