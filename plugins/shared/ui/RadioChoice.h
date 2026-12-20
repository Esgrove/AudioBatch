/// Declares RadioChoice, a row of mutually exclusive radio buttons that keeps every option of a short choice visible,
/// which the plugins' editors use instead of drop-down menus for choices with two or three options.

#pragma once

#include <juce_gui_basics/juce_gui_basics.h>

#include <cstddef>
#include <functional>
#include <memory>
#include <vector>

namespace esgrove::plugin_shared
{
/// Shows each option as a radio button in one row, with exactly one selected.
/// Each option is its own focusable button with the radio button accessibility role,
/// so assistive technology announces the options and the selection.
/// Selecting an option with the pointer, the keyboard, or assistive technology calls onChange.
/// Runs on the message thread.
class RadioChoice final : public juce::Component
{
public:
    explicit RadioChoice(const juce::StringArray& options);

    ~RadioChoice() override;

    RadioChoice(const RadioChoice&) = delete;
    RadioChoice(RadioChoice&&) = delete;
    RadioChoice& operator=(const RadioChoice&) = delete;
    RadioChoice& operator=(RadioChoice&&) = delete;

    [[nodiscard]] juce::ToggleButton& option(std::size_t index) const;
    [[nodiscard]] std::size_t optionCount() const noexcept;
    [[nodiscard]] std::size_t selectedIndex() const noexcept;
    void setSelectedIndex(std::size_t index, juce::NotificationType notification);
    void setTooltip(const juce::String& tooltip);

    [[nodiscard]] std::unique_ptr<juce::AccessibilityHandler> createAccessibilityHandler() override;
    void resized() override;

    /// Called on the message thread with the newly selected option's index after a selection change.
    std::function<void(std::size_t)> onChange;

private:
    /// One button per option, in the order of the options.
    std::vector<std::unique_ptr<juce::ToggleButton>> buttons;
    /// Index of the selected option.
    std::size_t selected {0};
};
}  // namespace esgrove::plugin_shared
