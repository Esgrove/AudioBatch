/// Implements RadioChoice and the radio option buttons it lays out side by side.

#include "shared/ui/RadioChoice.h"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <memory>
#include <utility>

namespace esgrove::plugin_shared
{
namespace
{
/// A toggle button that draws a round radio indicator instead of a tick box,
/// with the same size, colours, and text font as the ordinary toggle buttons beside it.
class RadioOptionButton final : public juce::ToggleButton
{
public:
    /// Names the option after its text.
    explicit RadioOptionButton(const juce::String& text) : juce::ToggleButton(text) {}

    /// Leaves the button lifetime with the owning RadioChoice.
    ~RadioOptionButton() override = default;

    RadioOptionButton(const RadioOptionButton&) = delete;
    RadioOptionButton(RadioOptionButton&&) = delete;
    RadioOptionButton& operator=(const RadioOptionButton&) = delete;
    RadioOptionButton& operator=(RadioOptionButton&&) = delete;

protected:
    /// Paints a hollow ring, a filled dot when selected, and the option text.
    void paintButton(
        juce::Graphics& graphics,
        bool shouldDrawButtonAsHighlighted,
        bool shouldDrawButtonAsDown
    ) override;
};

/// Largest font height of the option text, matching JUCE's toggle buttons, in pixels.
constexpr float MAX_FONT_HEIGHT {15.0F};
/// Share of the button height that the text may take, matching JUCE's toggle buttons.
constexpr float FONT_HEIGHT_SHARE {0.75F};
/// Diameter of the indicator relative to the font height, matching the size of JUCE's tick boxes.
constexpr float INDICATOR_SCALE {1.1F};
/// Gap between the indicator and the text, in pixels.
constexpr float TEXT_GAP {6.0F};
/// Share of the indicator that the selected dot fills.
constexpr float DOT_SHARE {0.5F};
/// Gap between two options, in pixels.
constexpr int OPTION_GAP {16};
/// Radio group that every RadioChoice uses for its own buttons, which share no parent with another group.
constexpr int RADIO_GROUP_ID {1};

/// Returns the font height of an option of the given height.
float fontHeightFor(const int height)
{
    return std::min(MAX_FONT_HEIGHT, static_cast<float>(height) * FONT_HEIGHT_SHARE);
}

/// Returns the width an option needs for its indicator and its whole text at the given height.
int naturalWidth(const juce::Button& button, const int height)
{
    const float fontHeight = fontHeightFor(height);
    const juce::Font font(juce::FontOptions {fontHeight});
    return static_cast<int>(std::ceil(
        fontHeight * INDICATOR_SCALE + TEXT_GAP + juce::GlyphArrangement::getStringWidth(font, button.getButtonText())
    ));
}

/// Paints the ring in the tick box outline colour, the dot in the tick colour, and the text like a toggle button.
/// The ring brightens while the pointer is over or pressing the option.
void RadioOptionButton::paintButton(
    juce::Graphics& graphics,
    const bool shouldDrawButtonAsHighlighted,
    const bool shouldDrawButtonAsDown
)
{
    const float fontHeight = fontHeightFor(getHeight());
    const float diameter = fontHeight * INDICATOR_SCALE;
    const juce::Rectangle<float> ring {0.5F, (static_cast<float>(getHeight()) - diameter) * 0.5F, diameter, diameter};
    const bool active = shouldDrawButtonAsHighlighted || shouldDrawButtonAsDown;
    graphics.setColour(
        findColour(active ? juce::ToggleButton::textColourId : juce::ToggleButton::tickDisabledColourId)
    );
    graphics.drawEllipse(ring.reduced(0.5F), 1.0F);
    if (getToggleState()) {
        graphics.setColour(findColour(juce::ToggleButton::tickColourId));
        graphics.fillEllipse(ring.withSizeKeepingCentre(diameter * DOT_SHARE, diameter * DOT_SHARE));
    }
    graphics.setColour(findColour(juce::ToggleButton::textColourId));
    if (!isEnabled()) {
        graphics.setOpacity(0.5F);
    }
    graphics.setFont(juce::Font(juce::FontOptions {fontHeight}));
    graphics.drawText(
        getButtonText(),
        getLocalBounds().toFloat().withTrimmedLeft(diameter + TEXT_GAP),
        juce::Justification::centredLeft,
        false
    );
}
}  // namespace

/// Creates one radio button per option and selects the first.
/// The buttons share one radio group, so selecting one deselects the others.
RadioChoice::RadioChoice(const juce::StringArray& options)
{
    setFocusContainerType(juce::Component::FocusContainerType::focusContainer);
    for (const auto& text : options) {
        auto button = std::make_unique<RadioOptionButton>(text);
        button->setRadioGroupId(RADIO_GROUP_ID, juce::dontSendNotification);
        button->setClickingTogglesState(true);
        button->setWantsKeyboardFocus(true);
        button->setTitle(text);
        const std::size_t index = buttons.size();
        button->onClick = [this, index] {
            if (index != selected && buttons.at(index)->getToggleState()) {
                selected = index;
                if (onChange) {
                    onChange(index);
                }
            }
        };
        addAndMakeVisible(*button);
        buttons.push_back(std::move(button));
    }
    if (!buttons.empty()) {
        buttons.front()->setToggleState(true, juce::dontSendNotification);
    }
}

/// Clears the callbacks before the buttons are destroyed.
RadioChoice::~RadioChoice()
{
    onChange = nullptr;
    for (const auto& button : buttons) {
        button->onClick = nullptr;
    }
}

/// Returns the button of one option, for focus and accessibility.
juce::ToggleButton& RadioChoice::option(const std::size_t index) const
{
    return *buttons.at(index);
}

/// Returns the number of options.
std::size_t RadioChoice::optionCount() const noexcept
{
    return buttons.size();
}

/// Returns the index of the selected option.
std::size_t RadioChoice::selectedIndex() const noexcept
{
    return selected;
}

/// Selects an option, ignoring an index outside the options.
/// A notification calls onChange when the selection changes,
/// and dontSendNotification reflects a setting without writing it back.
void RadioChoice::setSelectedIndex(const std::size_t index, const juce::NotificationType notification)
{
    if (index >= buttons.size()) {
        return;
    }
    const bool changed = index != selected;
    selected = index;
    buttons.at(index)->setToggleState(true, juce::dontSendNotification);
    if (changed && notification != juce::dontSendNotification && onChange) {
        onChange(index);
    }
}

/// Shows the same tooltip over every option.
void RadioChoice::setTooltip(const juce::String& tooltip)
{
    for (const auto& button : buttons) {
        button->setTooltip(tooltip);
    }
}

/// Exposes the options as a named group, while each option button reports its own radio button state.
std::unique_ptr<juce::AccessibilityHandler> RadioChoice::createAccessibilityHandler()
{
    return std::make_unique<juce::AccessibilityHandler>(*this, juce::AccessibilityRole::group);
}

/// Lays the options out from the left at their natural widths,
/// and shares the width equally when they do not fit side by side.
void RadioChoice::resized()
{
    auto area = getLocalBounds();
    const auto gaps = static_cast<int>(buttons.size() > 1 ? buttons.size() - 1 : 0) * OPTION_GAP;
    int total = gaps;
    for (const auto& button : buttons) {
        total += naturalWidth(*button, area.getHeight());
    }
    const bool fits = total <= area.getWidth();
    const int shared = buttons.empty() ? 0 : (area.getWidth() - gaps) / static_cast<int>(buttons.size());
    for (const auto& button : buttons) {
        button->setBounds(area.removeFromLeft(fits ? naturalWidth(*button, area.getHeight()) : shared));
        area.removeFromLeft(OPTION_GAP);
    }
}
}  // namespace esgrove::plugin_shared
