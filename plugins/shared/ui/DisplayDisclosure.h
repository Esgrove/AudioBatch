/// Declares DisplayDisclosure, the small handle that hides or shows an optional section of the editor.
/// A line chevron stays visible in a quiet colour and brightens on a tab while the pointer is near.
/// Collapsed displays retain a labelled restore handle without a dedicated toolbar.

#pragma once

#include <juce_graphics/juce_graphics.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <cstdint>

namespace esgrove::plugin_shared
{
/// A direction on screen, both the way a section closes and the way its chevron points.
enum class DisclosureDirection : std::uint8_t { up, down, left, right };

/// A keyboard-accessible section toggle drawn as a chevron that points the way its section closes.
/// The chevron is always visible, so the action can be found without hovering,
/// and the editor's display refresh fades a tab in behind it while the pointer is within its activation bounds.
class DisplayDisclosure final : public juce::Button
{
public:
    explicit DisplayDisclosure(
        const juce::String& displayName,
        bool showCollapsedLabel = true,
        DisclosureDirection closingDirection = DisclosureDirection::up
    );

    [[nodiscard]] DisclosureDirection getIndicatorDirection() const;
    [[nodiscard]] juce::Colour getIndicatorColour() const;
    [[nodiscard]] juce::Rectangle<float> getActivationBounds() const;
    [[nodiscard]] juce::Rectangle<float> getIndicatorBounds() const;
    [[nodiscard]] juce::Rectangle<float> getTabBounds() const;
    [[nodiscard]] bool isHighlighted() const;
    [[nodiscard]] bool isIndicatorPointingDown() const;
    [[nodiscard]] bool isIndicatorShown() const;
    [[nodiscard]] float getHighlight() const;
    void advance(double seconds);
    void setExpanded(bool expanded);
    void setHighlighted(bool shouldHighlight);
    void setPointerPosition(juce::Point<float> position);

protected:
    void focusGained(juce::Component::FocusChangeType cause) override;
    void focusLost(juce::Component::FocusChangeType cause) override;
    void paintButton(juce::Graphics& graphics, bool highlighted, bool down) override;

private:
    [[nodiscard]] juce::Rectangle<float> getCentredBounds(float length, float thickness) const;
    [[nodiscard]] bool isSideways() const;

    /// Name shown in the collapsed restore handle and accessibility description.
    const juce::String displayName;
    /// Display sections retain a labelled restore handle, while compact controls use an icon-only action.
    const bool labelWhenCollapsed;
    /// Way the section closes, which the chevron points while the section is open.
    const DisclosureDirection closing;
    /// Whether the pointer is inside the local activation region.
    bool highlightTarget {false};
    /// Whether Tab traversal acquired focus rather than a pointer action.
    bool keyboardFocus {false};
    /// Linear fade progress of the highlight, eased before painting for smooth entry and exit.
    float highlightProgress {0.0F};
};
}  // namespace esgrove::plugin_shared
