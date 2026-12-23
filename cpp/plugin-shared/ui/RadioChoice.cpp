/// Implements RadioChoice, the round radio option buttons, and the joined segments it lays out side by side.

#include "plugin-shared/ui/RadioChoice.h"

#include <initializer_list>

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <functional>
#include <memory>
#include <utility>
#include <vector>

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
/// Smallest gap between two options, which a row too narrow for the full gap keeps before it cuts any text.
constexpr int MIN_OPTION_GAP {6};
/// Radio group that every RadioChoice uses for its own buttons, which share no parent with another group.
constexpr int RADIO_GROUP_ID {1};
/// Room a segment keeps on each side of its text, in pixels.
constexpr int SEGMENT_TEXT_MARGIN {10};

/// Returns the font height of an option of the given height.
float fontHeightFor(const int height)
{
    return std::min(MAX_FONT_HEIGHT, static_cast<float>(height) * FONT_HEIGHT_SHARE);
}

/// Returns the width an option needs at the given height:
/// a segment's whole text in the text button font with its margins, or an indicator and its whole text.
int naturalWidth(juce::Button& button, const int height)
{
    if (auto* segment = dynamic_cast<juce::TextButton*>(&button)) {
        const auto font = segment->getLookAndFeel().getTextButtonFont(*segment, height);
        return static_cast<int>(std::ceil(juce::GlyphArrangement::getStringWidth(font, segment->getButtonText())))
            + 2 * SEGMENT_TEXT_MARGIN;
    }
    const float fontHeight = fontHeightFor(height);
    const juce::Font font(juce::FontOptions {fontHeight});
    return static_cast<int>(std::ceil(
        fontHeight * INDICATOR_SCALE + TEXT_GAP + juce::GlyphArrangement::getStringWidth(font, button.getButtonText())
    ));
}

/// Creates the button of one option: a text button for a segment, or a round radio option.
std::unique_ptr<juce::Button> makeOption(const juce::String& text, const RadioStyle style)
{
    switch (style) {
        case RadioStyle::indicators:
            return std::make_unique<RadioOptionButton>(text);
        case RadioStyle::segments:
            return std::make_unique<juce::TextButton>(text);
    }
    return nullptr;
}

/// Returns the edges where the segment at an index joins its neighbours, so only the ends of the group are rounded.
int connectedEdges(const std::size_t index, const std::size_t count)
{
    const bool joinsLeft = index > 0;
    const bool joinsRight = index + 1 < count;
    if (joinsLeft && joinsRight) {
        return juce::Button::ConnectedOnLeft + juce::Button::ConnectedOnRight;
    }
    if (joinsLeft) {
        return juce::Button::ConnectedOnLeft;
    }
    return joinsRight ? juce::Button::ConnectedOnRight : 0;
}

/// Lays segments out side by side over the whole area with equal widths.
/// The pixels an equal split leaves over go to the first segments, one each.
void layoutSegments(const std::vector<std::unique_ptr<juce::Button>>& buttons, const juce::Rectangle<int> area)
{
    const auto count = static_cast<int>(buttons.size());
    const int width = area.getWidth() / count;
    int spare = area.getWidth() - width * count;
    int left = area.getX();
    for (const auto& button : buttons) {
        const int segmentWidth = width + (spare > 0 ? 1 : 0);
        spare = std::max(0, spare - 1);
        button->setBounds(left, area.getY(), segmentWidth, area.getHeight());
        left += segmentWidth;
    }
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

/// Creates one radio button per option in the given style and selects the first.
/// The buttons share one radio group, so selecting one deselects the others,
/// and segments join their neighbours so the group reads as one control.
RadioChoice::RadioChoice(const juce::StringArray& options, const RadioStyle optionStyle) : style(optionStyle)
{
    setFocusContainerType(juce::Component::FocusContainerType::focusContainer);
    const auto count = static_cast<std::size_t>(options.size());
    for (const auto& text : options) {
        auto button = makeOption(text, style);
        if (style == RadioStyle::segments) {
            button->setConnectedEdges(connectedEdges(buttons.size(), count));
        }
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
juce::Button& RadioChoice::option(const std::size_t index) const
{
    return *buttons.at(index);
}

/// Returns the width one option needs for its whole text at the choice's current height,
/// with its indicator or its segment margins.
int RadioChoice::naturalOptionWidth(const std::size_t index) const
{
    return naturalWidth(*buttons.at(index), getHeight());
}

/// Returns the number of options.
std::size_t RadioChoice::optionCount() const noexcept
{
    return buttons.size();
}

/// Returns the column width that fits every option before the last one with the full gap after it,
/// or 0 for a single option. The last option starts a column and needs no room after it.
/// Segments share their row equally and have no columns, so they return 0.
int RadioChoice::preferredColumnWidth() const
{
    if (style == RadioStyle::segments) {
        return 0;
    }
    int widest = 0;
    for (std::size_t index = 0; index + 1 < buttons.size(); ++index) {
        widest = std::max(widest, naturalOptionWidth(index));
    }
    return buttons.size() > 1 ? widest + OPTION_GAP : 0;
}

/// Returns the index of the selected option.
std::size_t RadioChoice::selectedIndex() const noexcept
{
    return selected;
}

/// Starts every option at a multiple of the given width, or returns to natural widths with 0.
/// The columns apply only while every option fits its column and the row,
/// so a narrow row falls back to the natural layout instead of cutting text.
void RadioChoice::setColumnWidth(const int width)
{
    const int column = std::max(0, width);
    if (columnWidth != column) {
        columnWidth = column;
        resized();
    }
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

/// Lays segments out over the whole row with equal widths, and indicator options from the left at their natural widths.
/// With a column width, each indicator option starts at a multiple of it
/// while every option fits its column and the row.
/// A row too narrow for the full gaps narrows them first,
/// and only a row narrower than the texts themselves shares its width in proportion to them.
void RadioChoice::resized()
{
    if (buttons.empty()) {
        return;
    }
    const auto area = getLocalBounds();
    if (style == RadioStyle::segments) {
        layoutSegments(buttons, area);
        return;
    }
    const int height = area.getHeight();
    const auto gapCount = static_cast<int>(buttons.size()) - 1;
    int total = 0;
    bool columnsFit = columnWidth > 0;
    for (std::size_t index = 0; index < buttons.size(); ++index) {
        const int natural = naturalWidth(*buttons.at(index), height);
        total += natural;
        columnsFit = columnsFit && (index + 1 == buttons.size() || natural + MIN_OPTION_GAP <= columnWidth);
    }
    const int lastWidth = naturalWidth(*buttons.back(), height);
    if (columnsFit && gapCount * columnWidth + lastWidth <= area.getWidth()) {
        int left = area.getX();
        for (const auto& button : buttons) {
            button->setBounds(left, area.getY(), naturalWidth(*button, height), height);
            left += columnWidth;
        }
        return;
    }
    const int spare = area.getWidth() - total;
    const bool wholeText = spare >= gapCount * MIN_OPTION_GAP;
    const int gap = wholeText && gapCount > 0 ? std::min(OPTION_GAP, spare / gapCount) : MIN_OPTION_GAP;
    const int shared = std::max(0, area.getWidth() - gapCount * MIN_OPTION_GAP);
    int left = area.getX();
    for (const auto& button : buttons) {
        const int natural = naturalWidth(*button, height);
        const int width = wholeText || total == 0 ? natural : shared * natural / total;
        button->setBounds(left, area.getY(), width, height);
        left += width + gap;
    }
}

/// Gives the choices one shared column width, the widest that any of them prefers at its current height,
/// so choices stacked in rows line their options up in columns.
/// Call it after the choices have their bounds, because the preferred width follows the row height.
void alignRadioColumns(const std::initializer_list<std::reference_wrapper<RadioChoice>> choices)
{
    int column = 0;
    for (const RadioChoice& choice : choices) {
        column = std::max(column, choice.preferredColumnWidth());
    }
    for (RadioChoice& choice : choices) {
        choice.setColumnWidth(column);
    }
}
}  // namespace esgrove::plugin_shared
