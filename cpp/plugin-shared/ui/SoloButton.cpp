/// Implements the headphone icon and the toggle behaviour of the plugins' band Solo buttons.

#include "plugin-shared/ui/SoloButton.h"

#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/Theme.h"

#include <memory>

namespace esgrove::plugin_shared
{
namespace
{
/// Side of the square box the headphone icon is drawn in, in icon units.
constexpr float HEADPHONE_BOX {24.0F};
/// Thickness of the headband of the headphone icon, in icon units.
constexpr float HEADBAND_THICKNESS {2.0F};
/// Corner radius of the ear cups of the headphone icon, in icon units.
constexpr float EAR_CUP_CORNER {1.5F};
/// Insets the artwork inside the button's interaction bounds, in pixels.
constexpr int SOLO_ICON_INDENT {2};
/// How far the soloed headphone icon moves towards the strong text colour while the pointer is over the button.
constexpr float SOLO_HOVER_EMPHASIS {0.23F};

/// Returns a headphone icon in a HEADPHONE_BOX square: a headband arc over two ear cups.
juce::Path headphonePath()
{
    constexpr float centreX {HEADPHONE_BOX * 0.5F};
    constexpr float bandCentreY {13.0F};
    constexpr float bandRadius {8.0F};
    constexpr float cupTop {12.5F};
    constexpr float cupWidth {5.0F};
    constexpr float cupHeight {8.5F};
    juce::Path headband;
    headband.addCentredArc(
        centreX,
        bandCentreY,
        bandRadius,
        bandRadius,
        0.0F,
        -juce::MathConstants<float>::halfPi,
        juce::MathConstants<float>::halfPi,
        true
    );
    juce::Path icon;
    juce::PathStrokeType(HEADBAND_THICKNESS, juce::PathStrokeType::curved, juce::PathStrokeType::rounded)
        .createStrokedPath(icon, headband);
    icon.addRoundedRectangle(centreX - bandRadius - 1.0F, cupTop, cupWidth, cupHeight, EAR_CUP_CORNER);
    icon.addRoundedRectangle(centreX + bandRadius + 1.0F - cupWidth, cupTop, cupWidth, cupHeight, EAR_CUP_CORNER);
    return icon;
}

/// Returns the headphone icon filled with a colour.
/// Every state of a Solo button uses the same path, so the icon does not move between them.
std::unique_ptr<juce::Drawable> headphoneIcon(const juce::Colour colour)
{
    auto icon = std::make_unique<juce::DrawablePath>();
    icon->setPath(headphonePath());
    icon->setFill(colour);
    return icon;
}
}  // namespace

/// Makes a drawable button the Solo toggle of a band: the headphone icon alone on a transparent background,
/// inset inside the button's bounds, and toggled by a click.
/// The caller names the button, gives it a tooltip, and binds it to its solo parameter.
void configureSoloButton(juce::DrawableButton& button)
{
    setSoloButtonImages(button);
    button.setColour(juce::DrawableButton::backgroundColourId, juce::Colours::transparentBlack);
    button.setColour(juce::DrawableButton::backgroundOnColourId, juce::Colours::transparentBlack);
    button.setEdgeIndent(SOLO_ICON_INDENT);
    button.setClickingTogglesState(true);
}

/// Gives a Solo button its headphone icon in the active theme's colours:
/// secondary text while off, the caution colour while soloed, and each emphasised under the pointer.
/// Call it again after the theme changes.
void setSoloButtonImages(juce::DrawableButton& button)
{
    const auto strong = themeColour(ColourRole::textStrong);
    const auto soloed = themeColour(ColourRole::caution);
    const auto offIcon = headphoneIcon(themeColour(ColourRole::textSecondary));
    const auto offHoverIcon = headphoneIcon(strong);
    const auto onIcon = headphoneIcon(soloed);
    const auto onHoverIcon = headphoneIcon(soloed.interpolatedWith(strong, SOLO_HOVER_EMPHASIS));
    button.setImages(
        offIcon.get(), offHoverIcon.get(), onIcon.get(), nullptr, onIcon.get(), onHoverIcon.get(), onHoverIcon.get()
    );
}
}  // namespace esgrove::plugin_shared
