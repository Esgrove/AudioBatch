/// Declares TooltipOverlay, the tooltips of the plugin editors.
/// It draws the tooltip of the control under the pointer as a bubble at the editor's scale,
/// fading and sliding it in after the pointer rests and fading it out when the pointer moves on,
/// instead of JUCE's tooltip window, which pops up and vanishes without animation.
/// The bubble is a child of the editor, above everything else in it.

#pragma once

#include <juce_gui_basics/juce_gui_basics.h>

namespace esgrove::plugin_shared
{
/// The pointer state that one tooltip refresh reads: the mouse position and component and whether a button is down.
struct TooltipPointer final {
    /// Pointer position in screen coordinates.
    juce::Point<float> screenPosition;
    /// Component under the pointer, or null. Owned by its parent and valid for the refresh.
    juce::Component* componentUnderPointer {nullptr};
    /// Whether a mouse button is down.
    bool buttonDown {false};
};

/// A tooltip bubble that the editor advances on every display refresh.
/// It shows the tooltip of the component under the pointer, or of its nearest parent with one,
/// for components inside the root it belongs to.
class TooltipOverlay final : public juce::Component
{
public:
    explicit TooltipOverlay(juce::Component& rootComponent);

    ~TooltipOverlay() override;

    TooltipOverlay(const TooltipOverlay&) = delete;
    TooltipOverlay(TooltipOverlay&&) = delete;
    TooltipOverlay& operator=(const TooltipOverlay&) = delete;
    TooltipOverlay& operator=(TooltipOverlay&&) = delete;

    [[nodiscard]] const juce::String& getShownText() const noexcept;

    void advance(double seconds);
    void advance(double seconds, const TooltipPointer& pointerState);

    void paint(juce::Graphics& graphics) override;

private:
    [[nodiscard]] juce::String tooltipUnder(juce::Component* component) const;

    void hide();
    void placeNear(juce::Point<int> pointer);

    /// The editor the tooltips belong to, which owns this overlay.
    juce::Component& root;
    /// Text of the bubble being shown or fading out.
    juce::String text;
    /// The laid out text of the bubble.
    juce::TextLayout layout;
    /// Pointer position at the previous refresh, in screen coordinates.
    juce::Point<float> lastPointer;

    /// Time the pointer has rested over the current tooltip text, in seconds.
    double restSeconds {0.0};
    /// Current opacity of the bubble, from 0 to 1.
    float opacity {0.0F};
    /// Whether the bubble is fading in or shown, rather than fading out or hidden.
    bool showing {false};
    /// Whether a mouse button went down since the pointer last moved, which hides tooltips until it moves again.
    bool suppressed {false};
    /// Whether lastPointer has recorded an initial screen position.
    bool pointerInitialized {false};
};
}  // namespace esgrove::plugin_shared
