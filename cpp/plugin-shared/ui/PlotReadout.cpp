/// Implements the plot readout: monospaced text on a dark rounded background,
/// which keeps it readable over a bright picture.

#include "plugin-shared/ui/PlotReadout.h"

#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/Theme.h"

#include <algorithm>

namespace esgrove::plugin_shared
{
namespace
{
/// Height of the text.
constexpr float FONT_HEIGHT {11.0F};
/// Space between the text and the left and right end of its background.
constexpr float PADDING {4.0F};
/// Opacity of the background.
constexpr float BACKGROUND_ALPHA {0.8F};
}  // namespace

/// Paints a readout at the right end of an area. The plot is dark in every theme, and so is the readout.
void paintPlotReadout(juce::Graphics& graphics, const juce::String& text, const juce::Rectangle<float> area)
{
    const auto bounds = plotReadoutBounds(text, area);
    graphics.setColour(juce::Colour(PLOT_PALETTE.window).withAlpha(BACKGROUND_ALPHA));
    graphics.fillRoundedRectangle(bounds, bounds.getHeight() * 0.5F);
    graphics.setFont(monoFont(FONT_HEIGHT));
    graphics.setColour(juce::Colour(PLOT_PALETTE.text));
    graphics.drawText(text, bounds, juce::Justification::centred, false);
}

/// Returns the background of a readout at the right end of an area, as wide as its text and never wider than the area.
juce::Rectangle<float> plotReadoutBounds(const juce::String& text, const juce::Rectangle<float> area)
{
    const float textWidth = juce::GlyphArrangement::getStringWidth(monoFont(FONT_HEIGHT), text);
    return area.withLeft(area.getRight() - std::min(area.getWidth(), textWidth + PADDING * 2.0F));
}
}  // namespace esgrove::plugin_shared
