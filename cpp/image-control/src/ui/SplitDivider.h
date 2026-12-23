/// Declares SplitDivider, the draggable divider between the spectrogram and the band strips.

#pragma once

#include <juce_gui_basics/juce_gui_basics.h>

#include <functional>

namespace esgrove::image_control
{
/// A horizontal divider with a hover-only grip and keyboard resizing.
/// The grip parts around a handle that shares the middle of the divider.
/// Dragging or arrow keys report vertical movement so the editor can clamp and resize the sections on either side.
class SplitDivider final : public juce::Component
{
public:
    SplitDivider();

    [[nodiscard]] bool isGripVisible() const;
    void cancelDrag();
    void setDragCallback(std::function<void(int)> callback);
    void setGripGap(float width);

    bool keyPressed(const juce::KeyPress& key) override;
    void focusGained(juce::Component::FocusChangeType cause) override;
    void focusLost(juce::Component::FocusChangeType cause) override;
    void paint(juce::Graphics& graphics) override;
    void visibilityChanged() override;
    void mouseEnter(const juce::MouseEvent& event) override;
    void mouseExit(const juce::MouseEvent& event) override;
    void mouseDown(const juce::MouseEvent& event) override;
    void mouseDrag(const juce::MouseEvent& event) override;
    void mouseUp(const juce::MouseEvent& event) override;

private:
    /// Whether the pointer is over the divider.
    bool hovered {false};
    /// Whether a drag is in progress.
    bool dragging {false};
    /// Width of the space the grip leaves in its middle for a handle placed over the divider, in pixels.
    float gripGap {0.0F};
    /// Y position of the pointer in the parent's coordinates at the previous drag report.
    float lastParentY {0.0F};
    /// Receives the drag movement.
    std::function<void(int)> onDrag;
};
}  // namespace esgrove::image_control
