/// ChannelButtons binds the same vector channel switches to an input or to one band in either plugin.

#pragma once

#include "plugin-shared/ui/HistoryAttachments.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <memory>

namespace esgrove::plugin_shared
{
/// The switch determines both the glyph and its accessible action.
enum class ChannelAction { swap, invertLeft, invertRight };

/// A host parameter toggle with a fitted icon and the editor's usual button background and focus treatment.
class ChannelButton final : public juce::DrawableButton
{
public:
    /// Builds the geometry once in logical units. JUCE fits the artwork to each editor's button bounds.
    explicit ChannelButton(const ChannelAction action) : juce::DrawableButton("", ImageFitted)
    {
        juce::Path lines;
        if (action == ChannelAction::swap) {
            lines.startNewSubPath(1.0F, 5.0F);
            lines.lineTo(19.0F, 5.0F);
            lines.lineTo(15.0F, 1.0F);
            lines.startNewSubPath(19.0F, 5.0F);
            lines.lineTo(15.0F, 9.0F);
            lines.startNewSubPath(19.0F, 15.0F);
            lines.lineTo(1.0F, 15.0F);
            lines.lineTo(5.0F, 19.0F);
            lines.startNewSubPath(1.0F, 15.0F);
            lines.lineTo(5.0F, 11.0F);
        } else {
            // A slashed polarity circle beside a stroked L or R stays legible without a font dependency.
            lines.addEllipse(1.0F, 4.0F, 10.0F, 10.0F);
            lines.startNewSubPath(2.0F, 16.0F);
            lines.lineTo(10.0F, 2.0F);
            lines.startNewSubPath(15.0F, 15.0F);
            lines.lineTo(15.0F, 3.0F);
            if (action == ChannelAction::invertLeft) {
                lines.startNewSubPath(15.0F, 15.0F);
                lines.lineTo(21.0F, 15.0F);
            } else {
                lines.lineTo(18.0F, 3.0F);
                lines.cubicTo(23.0F, 3.0F, 23.0F, 9.0F, 18.0F, 9.0F);
                lines.lineTo(15.0F, 9.0F);
                lines.startNewSubPath(17.0F, 9.0F);
                lines.lineTo(22.0F, 15.0F);
            }
        }
        juce::PathStrokeType(2.0F, juce::PathStrokeType::curved, juce::PathStrokeType::rounded)
            .createStrokedPath(icon, lines);
        setEdgeIndent(2);
        setClickingTogglesState(true);
        setWantsKeyboardFocus(true);
    }

    /// Connects the button to its processor after the editor has chosen its band or input identity.
    void bind(
        juce::Component& parent,
        juce::AudioProcessorValueTreeState& parameters,
        ParameterHistory& history,
        const juce::String& id,
        const juce::String& title,
        const juce::String& tooltip
    )
    {
        setComponentID(id);
        setName(title);
        setTitle(title);
        setDescription(tooltip);
        setTooltip(tooltip);
        parent.addAndMakeVisible(*this);
        attachment = std::make_unique<HistoryButtonAttachment>(parameters, id, *this, history);
    }

    /// Space activates the focused switch as Return does, without taking a shortcut from the host elsewhere.
    bool keyPressed(const juce::KeyPress& key) override
    {
        if (isEnabled() && key == juce::KeyPress::spaceKey) {
            triggerClick();
            return true;
        }
        return juce::DrawableButton::keyPressed(key);
    }

    /// Recolours both toggle states when the editor switches themes.
    void lookAndFeelChanged() override
    {
        juce::DrawablePath off;
        off.setPath(icon);
        off.setFill(findColour(juce::TextButton::textColourOffId));
        juce::DrawablePath on;
        on.setPath(icon);
        on.setFill(findColour(juce::TextButton::textColourOnId));
        setImages(&off, nullptr, nullptr, nullptr, &on);
    }

    /// A strip can acquire the editor's look and feel after it has already added its buttons.
    void parentHierarchyChanged() override
    {
        juce::DrawableButton::parentHierarchyChanged();
        lookAndFeelChanged();
    }

    /// Keeps the compact image inset instead of the quarter-width inset of ImageOnButtonBackground.
    void paintButton(juce::Graphics& graphics, const bool highlighted, const bool down) override
    {
        const auto colour
            = findColour(getToggleState() ? juce::TextButton::buttonOnColourId : juce::TextButton::buttonColourId);
        getLookAndFeel().drawButtonBackground(graphics, *this, colour, highlighted, down);
    }

private:
    /// Immutable outline shared by the two colour variants.
    juce::Path icon;
    /// Detaches before the base button is destroyed.
    std::unique_ptr<HistoryButtonAttachment> attachment;
};

/// The buttons remain direct children of the editor or strip for focus traversal and parameter menus.
struct ChannelButtons final {
    /// Logical space between adjacent band switches.
    static constexpr int GAP {2};

    /// Reserves exactly the space used by place, including both gaps.
    [[nodiscard]] static constexpr int width(const int size) noexcept
    {
        return 3 * size + 2 * GAP;
    }

    /// Returns the switches in reading and keyboard order.
    [[nodiscard]] std::array<ChannelButton*, 3> buttons() noexcept
    {
        return {&swap, &invertLeft, &invertRight};
    }

    /// Names and attaches the switches on the message thread. An empty prefix identifies the global input.
    void bind(
        juce::Component& parent,
        juce::AudioProcessorValueTreeState& parameters,
        ParameterHistory& history,
        const juce::String& prefix,
        const juce::String& swapId,
        const juce::String& leftId,
        const juce::String& rightId
    )
    {
        swap.bind(
            parent,
            parameters,
            history,
            swapId,
            prefix + "Swap L/R",
            prefix.isEmpty() ? "Swaps the input channels before the other processing"
                             : prefix + "Swap L/R: exchange the left and right channels of this band"
        );
        invertLeft.bind(
            parent,
            parameters,
            history,
            leftId,
            prefix + "Invert left polarity",
            prefix.isEmpty() ? "Inverts the polarity of the left input"
                             : prefix + "Invert Left: reverse the polarity of the left channel of this band"
        );
        invertRight.bind(
            parent,
            parameters,
            history,
            rightId,
            prefix + "Invert right polarity",
            prefix.isEmpty() ? "Inverts the polarity of the right input"
                             : prefix + "Invert Right: reverse the polarity of the right channel of this band"
        );
    }

    /// Lays out a horizontal group at the leading edge of a band row.
    void place(juce::Rectangle<int> row, const int size)
    {
        for (auto* button : buttons()) {
            button->setBounds(row.removeFromLeft(size).withSizeKeepingCentre(size, size));
            row.removeFromLeft(GAP);
        }
    }

    /// Exchanges the two channels.
    ChannelButton swap {ChannelAction::swap};
    /// Reverses left polarity.
    ChannelButton invertLeft {ChannelAction::invertLeft};
    /// Reverses right polarity.
    ChannelButton invertRight {ChannelAction::invertRight};
};
}  // namespace esgrove::plugin_shared
