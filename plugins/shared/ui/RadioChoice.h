/// Declares RadioChoice, a row of mutually exclusive radio buttons that keeps every option of a short choice visible,
/// which the plugins' editors use instead of drop-down menus for choices with a few options,
/// and RadioStyle, which selects round indicators or joined segments for them.

#pragma once

#include <initializer_list>

#include <juce_gui_basics/juce_gui_basics.h>

#include <cstddef>
#include <functional>
#include <memory>
#include <vector>

namespace esgrove::plugin_shared
{
/// How a RadioChoice shows its options.
/// Indicators draw a round radio indicator beside each option's text, as a settings row does.
/// Segments join the options into one group of rounded rectangle buttons of equal width that fills the row,
/// with the selected one filled, as a switch between views or signals does.
enum class RadioStyle { indicators, segments };

/// Shows each option as a radio button in one row, with exactly one selected.
/// Each option is its own focusable button with the radio button accessibility role,
/// so assistive technology announces the options and the selection.
/// Selecting an option with the pointer, the keyboard, or assistive technology calls onChange.
/// Indicator options take their natural widths from the left,
/// or start at multiples of a column width when one is set,
/// so several choices stacked in rows line their options up in columns.
/// Segment options share the whole row equally and ignore the column width.
/// Runs on the message thread.
class RadioChoice final : public juce::Component
{
public:
    explicit RadioChoice(const juce::StringArray& options, RadioStyle optionStyle = RadioStyle::indicators);

    ~RadioChoice() override;

    RadioChoice(const RadioChoice&) = delete;
    RadioChoice(RadioChoice&&) = delete;
    RadioChoice& operator=(const RadioChoice&) = delete;
    RadioChoice& operator=(RadioChoice&&) = delete;

    [[nodiscard]] juce::Button& option(std::size_t index) const;
    [[nodiscard]] int naturalOptionWidth(std::size_t index) const;
    [[nodiscard]] std::size_t optionCount() const noexcept;
    [[nodiscard]] int preferredColumnWidth() const;
    [[nodiscard]] std::size_t selectedIndex() const noexcept;
    void setColumnWidth(int width);
    void setSelectedIndex(std::size_t index, juce::NotificationType notification);
    void setTooltip(const juce::String& tooltip);

    [[nodiscard]] std::unique_ptr<juce::AccessibilityHandler> createAccessibilityHandler() override;
    void resized() override;

    /// Called on the message thread with the newly selected option's index after a selection change.
    std::function<void(std::size_t)> onChange;

private:
    /// One button per option, in the order of the options.
    std::vector<std::unique_ptr<juce::Button>> buttons;
    /// How the options are drawn and laid out.
    RadioStyle style;
    /// Index of the selected option.
    std::size_t selected {0};
    /// Distance between the left edges of two neighbouring options, in pixels, or 0 for natural widths.
    int columnWidth {0};
};

void alignRadioColumns(std::initializer_list<std::reference_wrapper<RadioChoice>> choices);
}  // namespace esgrove::plugin_shared
