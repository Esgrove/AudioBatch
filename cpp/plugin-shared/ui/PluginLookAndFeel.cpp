/// Implements PluginLookAndFeel: the colour scheme and control colours of the active theme, the themed colours,
/// and the Roboto fonts embedded from the repository's shared assets.

#include "plugin-shared/ui/PluginLookAndFeel.h"

#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/Theme.h"
#include "PluginFontsData.h"

#include <algorithm>
#include <memory>
#include <vector>

namespace esgrove::plugin_shared
{
namespace
{
/// A component colour that follows a role of the theme.
struct ThemedColour final {
    /// JUCE colour id of the component.
    int colourId {0};
    /// Role whose colour the id takes.
    ColourRole role {ColourRole::text};
};

/// Prefix of the component properties that keep the role of a themed colour, followed by the colour id in hex.
constexpr auto THEMED_COLOUR_PROPERTY_PREFIX {"themedColour:"};
/// Number of colour roles, for validating a role read back from a component property.
constexpr int COLOUR_ROLE_COUNT {static_cast<int>(ColourRole::caution) + 1};

/// Opacity of the keyboard focus outline of ordinary controls.
constexpr float CONTROL_FOCUS_OUTLINE_OPACITY {0.7F};
/// Opacity of the keyboard focus outline of glyph buttons, whose rectangle is larger than their symbol.
constexpr float GLYPH_FOCUS_OUTLINE_OPACITY {0.3F};
/// How long after a pointer press on a control a focus change still counts as pointer focus, in seconds.
constexpr double POINTER_FOCUS_SECONDS {0.5};

/// Uses JUCE's managed focus overlay so sliders, toggles, and drawable buttons share one restrained treatment.
class ControlFocusOutline final : public juce::FocusOutline::OutlineWindowProperties
{
public:
    /// Draws the outline at an opacity, lower for glyph buttons whose rectangle differs from their symbol.
    explicit ControlFocusOutline(const float outlineOpacity) : opacity(outlineOpacity) {}

    /// Keeps the overlay inside the control so callouts and adjacent rows do not clip its border.
    juce::Rectangle<int> getOutlineBounds(juce::Component& component) override
    {
        return component.getScreenBounds();
    }

    /// Draws a thin accent outline without changing the ordinary hover and selected states.
    void drawOutline(juce::Graphics& graphics, const int width, const int height) override
    {
        constexpr float thickness = 1.0F;
        graphics.setColour(juce::Colour(activePalette().accent).withAlpha(opacity));
        graphics.drawRoundedRectangle(
            juce::Rectangle<float>(static_cast<float>(width), static_cast<float>(height)).reduced(thickness * 0.5F),
            corner_radius::CONTROL,
            thickness
        );
    }

private:
    /// Opacity of the outline colour.
    float opacity {CONTROL_FOCUS_OUTLINE_OPACITY};
};

/// Opacity of the slider track fill, as in AudioBatch.
constexpr float SLIDER_TRACK_ALPHA {0.7F};
/// Opacity of the text of a text button that is off, as in AudioBatch.
constexpr float TEXT_BUTTON_OFF_TEXT_ALPHA {0.96F};
/// Opacity of the text editor selection, as in AudioBatch.
constexpr float TEXT_EDITOR_HIGHLIGHT_ALPHA {0.24F};
/// Largest font height of a text button.
constexpr float MAX_BUTTON_FONT_HEIGHT {15.0F};
/// Font height of a text button relative to its height.
constexpr float BUTTON_FONT_HEIGHT_RATIO {0.55F};
/// Shared height of alert messages, field labels, and action text in logical component units.
constexpr float ALERT_FONT_HEIGHT {13.0F};
/// Height of the bold alert heading in logical component units.
constexpr float ALERT_TITLE_FONT_HEIGHT {16.0F};
/// Compact action height shared with the plugin's control rows.
constexpr int ALERT_BUTTON_HEIGHT {28};
/// Icon reservation used by JUCE's AlertWindow::updateLayout for every non-empty icon type.
constexpr int ALERT_ICON_SPACE {80};
/// Restrained symbol size inside JUCE's reserved icon column, in logical component units.
constexpr float ALERT_ICON_SIZE {24.0F};
/// Opacity of the drop shadow below the Settings callout.
constexpr float CALLOUT_SHADOW_ALPHA {0.5F};
/// Blur radius of the drop shadow below the Settings callout, in pixels.
constexpr int CALLOUT_SHADOW_RADIUS {8};

/// Returns the embedded Roboto typeface, created on first use.
const juce::Typeface::Ptr& textTypeface()
{
    static const juce::Typeface::Ptr typeface = juce::Typeface::createSystemTypefaceFor(
        PluginFontsData::RobotoRegular_ttf, PluginFontsData::RobotoRegular_ttfSize
    );
    return typeface;
}

/// Returns the embedded Roboto SemiBold face without host font matching or synthetic weight.
const juce::Typeface::Ptr& semiboldTypeface()
{
    static const juce::Typeface::Ptr typeface = juce::Typeface::createSystemTypefaceFor(
        PluginFontsData::RobotoSemiBold_ttf, PluginFontsData::RobotoSemiBold_ttfSize
    );
    return typeface;
}

/// Returns the embedded Roboto Mono typeface, created on first use.
const juce::Typeface::Ptr& monoTypeface()
{
    static const juce::Typeface::Ptr typeface = juce::Typeface::createSystemTypefaceFor(
        PluginFontsData::RobotoMonoRegular_ttf, PluginFontsData::RobotoMonoRegular_ttfSize
    );
    return typeface;
}

/// Returns the embedded Roboto Mono SemiBold face without host font matching or synthetic weight.
const juce::Typeface::Ptr& semiboldMonoTypeface()
{
    static const juce::Typeface::Ptr typeface = juce::Typeface::createSystemTypefaceFor(
        PluginFontsData::RobotoMonoSemiBold_ttf, PluginFontsData::RobotoMonoSemiBold_ttfSize
    );
    return typeface;
}

/// Returns a colour of the palette.
juce::Colour colour(const juce::uint32 argb)
{
    return juce::Colour(argb);
}

/// Reports whether a control draws its own keyboard focus indicator through OWN_FOCUS_INDICATOR_PROPERTY.
bool drawsOwnFocusIndicator(const juce::Component& component)
{
    return static_cast<bool>(component.getProperties()[OWN_FOCUS_INDICATOR_PROPERTY]);
}

/// Reports whether a button shows only a glyph, such as a chevron or an icon,
/// so a rectangular outline around its bounds does not follow the symbol's shape.
bool isGlyphButton(const juce::Component& component)
{
    if (dynamic_cast<const juce::ShapeButton*>(&component) != nullptr) {
        return true;
    }
    const auto* drawable = dynamic_cast<const juce::DrawableButton*>(&component);
    return drawable != nullptr && drawable->getStyle() != juce::DrawableButton::ImageOnButtonBackground
        && drawable->getStyle() != juce::DrawableButton::ImageOnButtonBackgroundOriginalSize;
}

/// Sets every colour of a component tree that setThemedColour gave a role, from the active theme.
/// A component's roles are collected before any is applied,
/// because setting a colour changes the properties they are read from.
void applyThemedColours(juce::Component& root)
{
    std::vector<juce::Component*> pending {&root};
    std::vector<ThemedColour> themed;
    while (!pending.empty()) {
        auto* component = pending.back();
        pending.pop_back();
        themed.clear();
        const auto& properties = component->getProperties();
        for (int index = 0; index < properties.size(); ++index) {
            const auto name = properties.getName(index).toString();
            const int role = properties.getValueAt(index);
            if (name.startsWith(THEMED_COLOUR_PROPERTY_PREFIX) && role >= 0 && role < COLOUR_ROLE_COUNT) {
                themed.push_back({
                    .colourId = name.fromFirstOccurrenceOf(":", false, false).getHexValue32(),
                    .role = static_cast<ColourRole>(role),
                });
            }
        }
        for (const auto& entry : themed) {
            component->setColour(entry.colourId, themeColour(entry.role));
        }
        for (auto* child : component->getChildren()) {
            pending.push_back(child);
        }
    }
}
}  // namespace

/// Returns a role's colour in the active theme.
juce::Colour themeColour(const ColourRole role)
{
    return juce::Colour(paletteColour(activePalette(), role));
}

/// Reports whether a component's focus came from a pointer press rather than the keyboard,
/// like the CSS focus-visible rule: a button is still down, or the last press landed on the component moments ago.
/// JUCE announces focus changes asynchronously, so the press may already have ended by then.
bool focusFollowsPointerPress(const juce::Component& component)
{
    if (juce::ModifierKeys::getCurrentModifiersRealtime().isAnyMouseButtonDown()) {
        return true;
    }
    const auto source = juce::Desktop::getInstance().getMainMouseSource();
    const double age = (juce::Time::getCurrentTime() - source.getLastMouseDownTime()).inSeconds();
    return age >= 0.0 && age < POINTER_FOCUS_SECONDS
        && component.getScreenBounds().toFloat().contains(source.getLastMouseDownPosition());
}

/// Applies the active theme's colours and Roboto as the default typeface.
PluginLookAndFeel::PluginLookAndFeel()
{
    applyTheme();
    setDefaultSansSerifTypeface(textTypeface());
    juce::Desktop::getInstance().addFocusChangeListener(this);
}

/// Detaches the desktop observer before JUCE releases this editor-owned look and feel.
PluginLookAndFeel::~PluginLookAndFeel()
{
    juce::Desktop::getInstance().removeFocusChangeListener(this);
}

/// Sets the colour scheme and the slider, button, label, and text editor colours from the active theme.
/// An editor calls it on the message thread after the theme changed, then sends a look and feel change,
/// so components that hold colours of their own fetch them again.
void PluginLookAndFeel::applyTheme()
{
    const auto& roles = activePalette();
    setColourScheme({
        // windowBackground
        roles.window,
        // widgetBackground
        roles.panel,
        // menuBackground
        roles.field,
        // outline
        roles.control,
        // defaultText
        roles.text,
        // defaultFill
        roles.muted,
        // highlightedText
        roles.textStrong,
        // highlightedFill
        roles.accent,
        // menuText
        roles.text,
    });

    setColour(juce::AlertWindow::backgroundColourId, colour(roles.panel));
    setColour(juce::AlertWindow::textColourId, colour(roles.textStrong));
    setColour(juce::AlertWindow::outlineColourId, colour(roles.control));
    setColour(juce::ResizableWindow::backgroundColourId, colour(roles.window));
    setColour(juce::TextButton::buttonColourId, colour(roles.control));
    setColour(juce::TextButton::buttonOnColourId, colour(roles.accent));
    setColour(juce::TextButton::textColourOffId, colour(roles.textStrong).withAlpha(TEXT_BUTTON_OFF_TEXT_ALPHA));
    setColour(juce::TextButton::textColourOnId, colour(roles.onAccent));
    setColour(juce::Slider::backgroundColourId, colour(roles.control));
    setColour(juce::Slider::trackColourId, colour(roles.accent).withAlpha(SLIDER_TRACK_ALPHA));
    setColour(juce::Slider::thumbColourId, colour(roles.textStrong));
    setColour(juce::Slider::textBoxBackgroundColourId, colour(roles.field));
    setColour(juce::Slider::textBoxTextColourId, colour(roles.textStrong));
    setColour(juce::Slider::textBoxOutlineColourId, colour(roles.control));
    setColour(juce::Label::textColourId, colour(roles.text));
    setColour(juce::ToggleButton::textColourId, colour(roles.text));
    setColour(juce::ToggleButton::tickColourId, colour(roles.accent));
    setColour(juce::ToggleButton::tickDisabledColourId, colour(roles.muted));
    setColour(juce::TextEditor::backgroundColourId, colour(roles.panel));
    setColour(juce::TextEditor::highlightColourId, colour(roles.accent).withAlpha(TEXT_EDITOR_HIGHLIGHT_ALPHA));
    setColour(juce::TextEditor::outlineColourId, colour(roles.control));
    setColour(juce::CaretComponent::caretColourId, colour(roles.accent));
    setColour(juce::TooltipWindow::backgroundColourId, colour(roles.field));
    setColour(juce::TooltipWindow::textColourId, colour(roles.textStrong));
}

/// Opts ordinary JUCE buttons, including drawables and toggles, into the shared focus outline.
/// JUCE notifies these listeners before creating its managed outline, so no component-specific paint hooks are needed.
void PluginLookAndFeel::globalFocusChanged(juce::Component* focusedComponent)
{
    if (focusedComponent != nullptr && &focusedComponent->getLookAndFeel() == this
        && !drawsOwnFocusIndicator(*focusedComponent)
        && (dynamic_cast<juce::Button*>(focusedComponent) != nullptr
            || dynamic_cast<juce::Slider*>(focusedComponent) != nullptr
            || dynamic_cast<juce::ComboBox*>(focusedComponent) != nullptr))
    {
        focusedComponent->setHasFocusOutline(true);
    }
}

/// Supplies the subdued outline to every JUCE control that opts into keyboard focus visibility,
/// only when the keyboard moved focus there, since a click already shows which control it hit.
/// Glyph buttons get a fainter outline, because its rectangle does not follow their symbol.
std::unique_ptr<juce::FocusOutline> PluginLookAndFeel::createFocusOutlineForComponent(juce::Component& component)
{
    if (drawsOwnFocusIndicator(component) || focusFollowsPointerPress(component)) {
        return nullptr;
    }
    const float opacity = isGlyphButton(component) ? GLYPH_FOCUS_OUTLINE_OPACITY : CONTROL_FOCUS_OUTLINE_OPACITY;
    return std::make_unique<juce::FocusOutline>(std::make_unique<ControlFocusOutline>(opacity));
}

/// Gives plugin sliders a stable numeric-only editor while leaving unrelated JUCE sliders unchanged.
juce::Label* PluginLookAndFeel::createSliderTextBox(juce::Slider& slider)
{
    if (auto* control = dynamic_cast<ControlSlider*>(&slider)) {
        return control->createValueBox().release();
    }
    return juce::LookAndFeel_V4::createSliderTextBox(slider);
}

/// Returns Roboto Mono at a height.
juce::Font monoFont(const float height)
{
    return juce::Font(juce::FontOptions(monoTypeface())).withHeight(height);
}

/// Returns the embedded Roboto Mono SemiBold at an explicit height for compact numeric values.
juce::Font semiboldMonoFont(const float height)
{
    return juce::Font(juce::FontOptions(semiboldMonoTypeface())).withHeight(height);
}

/// Returns the embedded Roboto SemiBold at an explicit height without synthesizing a heavier regular face.
juce::Font semiboldTextFont(const float height)
{
    return juce::Font(juce::FontOptions(semiboldTypeface())).withHeight(height);
}

/// Returns Roboto at a height.
juce::Font textFont(const float height)
{
    return juce::Font(juce::FontOptions(textTypeface())).withHeight(height);
}

/// Applies the active theme to a component tree drawn with a PluginLookAndFeel that already holds the theme.
/// It sets every themed colour again, then tells each component its look changed,
/// so sliders rebuild their value boxes and components with icons draw them in the new colours.
/// An editor calls it for itself and for each of its desktop windows, on the message thread.
void refreshTheme(juce::Component& root)
{
    applyThemedColours(root);
    root.sendLookAndFeelChange();
}

/// Gives a component colour a role of the theme instead of a fixed colour.
/// The role is kept in the component's properties, so refreshTheme can set the colour again in another theme.
void setThemedColour(juce::Component& component, const int colourId, const ColourRole role)
{
    component.getProperties().set(
        juce::String(THEMED_COLOUR_PROPERTY_PREFIX) + juce::String::toHexString(colourId), static_cast<int>(role)
    );
    component.setColour(colourId, themeColour(role));
}

/// Preserves ControlSlider's explicit numeric face so painting, measurement, and editing use the same weight.
/// Other JUCE slider labels keep regular Roboto Mono, and ordinary labels retain their chosen text font.
juce::Font PluginLookAndFeel::getLabelFont(juce::Label& label)
{
    if (dynamic_cast<ControlSlider*>(label.getParentComponent()) != nullptr) {
        return label.getFont();
    }
    if (dynamic_cast<juce::Slider*>(label.getParentComponent()) != nullptr) {
        return monoFont(label.getFont().getHeight());
    }
    return label.getFont();
}

/// Keeps alert actions at the dialog's control font height and scales ordinary editor buttons to their bounds.
juce::Font PluginLookAndFeel::getTextButtonFont(juce::TextButton& button, const int buttonHeight)
{
    if (button.findParentComponentOfClass<juce::AlertWindow>() != nullptr) {
        return getAlertWindowFont();
    }
    return textFont(std::min(MAX_BUTTON_FONT_HEIGHT, static_cast<float>(buttonHeight) * BUTTON_FONT_HEIGHT_RATIO));
}

/// Uses the embedded Roboto for alert field labels and other dialog controls on the message thread.
juce::Font PluginLookAndFeel::getAlertWindowFont()
{
    return textFont(ALERT_FONT_HEIGHT);
}

/// Uses the same compact Roboto size when JUCE measures and paints alert messages and text editors.
juce::Font PluginLookAndFeel::getAlertWindowMessageFont()
{
    return textFont(ALERT_FONT_HEIGHT);
}

/// Gives alert headings a restrained bold Roboto hierarchy without inheriting platform title fonts.
juce::Font PluginLookAndFeel::getAlertWindowTitleFont()
{
    return textFont(ALERT_TITLE_FONT_HEIGHT).boldened();
}

/// Keeps dialog actions consistent with the plugin's compact control rows.
int PluginLookAndFeel::getAlertWindowButtonHeight()
{
    return ALERT_BUTTON_HEIGHT;
}

/// Paints the plugin panel and a small semantic icon on the message thread, preserving JUCE's measured text layout.
/// The supplied text area includes the icon column and child controls, so only the measured text height is painted.
void PluginLookAndFeel::drawAlertBox(
    juce::Graphics& graphics,
    juce::AlertWindow& alert,
    const juce::Rectangle<int>& textArea,
    juce::TextLayout& textLayout
)
{
    constexpr float outlineThickness = 1.0F;
    const auto panel = alert.getLocalBounds().toFloat().reduced(outlineThickness * 0.5F);
    graphics.setColour(alert.findColour(juce::AlertWindow::backgroundColourId));
    graphics.fillRoundedRectangle(panel, corner_radius::PANEL);
    graphics.setColour(alert.findColour(juce::AlertWindow::outlineColourId));
    graphics.drawRoundedRectangle(panel, corner_radius::PANEL, outlineThickness);

    auto contentArea = textArea.getIntersection(alert.getLocalBounds()).toFloat();
    if (alert.getAlertType() != juce::MessageBoxIconType::NoIcon) {
        const auto iconArea
            = contentArea.removeFromLeft(std::min(static_cast<float>(ALERT_ICON_SPACE), contentArea.getWidth()));
        const float iconSize = std::min({ALERT_ICON_SIZE, iconArea.getWidth(), iconArea.getHeight()});
        const auto iconBounds = juce::Rectangle<float>(iconSize, iconSize)
                                    .withCentre({iconArea.getCentreX(), iconArea.getY() + iconSize * 0.5F});
        const bool isWarning = alert.getAlertType() == juce::MessageBoxIconType::WarningIcon;
        juce::Path icon;
        if (isWarning) {
            icon.addTriangle(
                iconBounds.getCentreX(),
                iconBounds.getY(),
                iconBounds.getRight(),
                iconBounds.getBottom(),
                iconBounds.getX(),
                iconBounds.getBottom()
            );
            icon = icon.createPathWithRoundedCorners(2.0F);
        } else {
            icon.addEllipse(iconBounds);
        }
        graphics.setColour(colour(isWarning ? activePalette().caution : activePalette().accent));
        graphics.strokePath(icon, juce::PathStrokeType(outlineThickness));
        graphics.setFont(getAlertWindowTitleFont());
        const juce::String symbol = isWarning ? "!" : "?";
        graphics.drawText(
            alert.getAlertType() == juce::MessageBoxIconType::InfoIcon ? "i" : symbol,
            iconBounds,
            juce::Justification::centred,
            false
        );
    }

    const juce::Graphics::ScopedSaveState savedState(graphics);
    contentArea.setHeight(std::min(contentArea.getHeight(), textLayout.getHeight()));
    graphics.reduceClipRegion(contentArea.getSmallestIntegerContainer());
    graphics.setColour(alert.findColour(juce::AlertWindow::textColourId));
    textLayout.draw(graphics, contentArea);
}

/// Rounds the native Settings bubble while retaining JUCE's arrow, shadow, placement, and modal behavior.
float PluginLookAndFeel::getCallOutBoxCornerSize(const juce::CallOutBox& /*box*/)
{
    return corner_radius::CALLOUT;
}

/// Draws the Settings bubble opaque in the panel colour of the active theme, with an outline and a drop shadow,
/// so the controls it covers do not show through its rows.
/// The cached image holds only the shadow, which does not depend on the theme.
void PluginLookAndFeel::drawCallOutBoxBackground(
    juce::CallOutBox& box,
    juce::Graphics& graphics,
    const juce::Path& path,
    juce::Image& cachedImage
)
{
    if (cachedImage.isNull()) {
        cachedImage = juce::Image(juce::Image::ARGB, box.getWidth(), box.getHeight(), true);
        juce::Graphics shadowGraphics(cachedImage);
        juce::DropShadow(juce::Colours::black.withAlpha(CALLOUT_SHADOW_ALPHA), CALLOUT_SHADOW_RADIUS, {0, 2})
            .drawForPath(shadowGraphics, path);
    }
    graphics.setColour(juce::Colours::black);
    graphics.drawImageAt(cachedImage, 0, 0);
    graphics.setColour(juce::Colour(activePalette().panel));
    graphics.fillPath(path);
    graphics.setColour(juce::Colour(activePalette().control));
    graphics.strokePath(path, juce::PathStrokeType(1.0F));
}

/// Paints modestly rounded buttons with the usual enabled, hover, down, and connected-edge treatments.
void PluginLookAndFeel::drawButtonBackground(
    juce::Graphics& graphics,
    juce::Button& button,
    const juce::Colour& background,
    const bool highlighted,
    const bool down
)
{
    constexpr float outlineThickness = 1.0F;
    constexpr float focusedSaturation = 1.3F;
    constexpr float restingSaturation = 0.9F;
    constexpr float pressedContrast = 0.2F;
    constexpr float hoverContrast = 0.05F;
    const auto bounds = button.getLocalBounds().toFloat().reduced(outlineThickness * 0.5F);
    auto base
        = background.withMultipliedSaturation(button.hasKeyboardFocus(true) ? focusedSaturation : restingSaturation)
              .withMultipliedAlpha(button.isEnabled() ? 1.0F : 0.5F);
    if (down || highlighted) {
        base = base.contrasting(down ? pressedContrast : hoverContrast);
    }
    const bool flatLeft = button.isConnectedOnLeft();
    const bool flatRight = button.isConnectedOnRight();
    const bool flatTop = button.isConnectedOnTop();
    const bool flatBottom = button.isConnectedOnBottom();
    juce::Path outline;
    outline.addRoundedRectangle(
        bounds.getX(),
        bounds.getY(),
        bounds.getWidth(),
        bounds.getHeight(),
        corner_radius::BUTTON,
        corner_radius::BUTTON,
        !(flatLeft || flatTop),
        !(flatRight || flatTop),
        !(flatLeft || flatBottom),
        !(flatRight || flatBottom)
    );
    graphics.setColour(base);
    graphics.fillPath(outline);
    graphics.setColour(button.findColour(juce::ComboBox::outlineColourId));
    graphics.strokePath(outline, juce::PathStrokeType(outlineThickness));
}

/// Rounds selector surfaces without changing their label placement, arrow geometry, or enabled-state feedback.
void PluginLookAndFeel::drawComboBox(
    juce::Graphics& graphics,
    const int width,
    const int height,
    const bool /*down*/,
    const int /*buttonX*/,
    const int /*buttonY*/,
    const int /*buttonWidth*/,
    const int /*buttonHeight*/,
    juce::ComboBox& box
)
{
    constexpr float outlineThickness = 1.0F;
    const auto bounds = juce::Rectangle<int>(width, height).toFloat();
    const float radius
        = box.findParentComponentOfClass<juce::ChoicePropertyComponent>() != nullptr ? 0.0F : corner_radius::CONTROL;
    graphics.setColour(box.findColour(juce::ComboBox::backgroundColourId));
    graphics.fillRoundedRectangle(bounds, radius);
    graphics.setColour(box.findColour(juce::ComboBox::outlineColourId));
    graphics.drawRoundedRectangle(bounds.reduced(outlineThickness * 0.5F), radius, outlineThickness);
    constexpr int arrowRightInset = 30;
    constexpr int arrowWidth = 20;
    constexpr float arrowInset = 3.0F;
    constexpr float arrowTopOffset = 2.0F;
    const auto arrowZone = juce::Rectangle<int>(width - arrowRightInset, 0, arrowWidth, height).toFloat();
    juce::Path arrow;
    arrow.startNewSubPath(arrowZone.getX() + arrowInset, arrowZone.getCentreY() - arrowTopOffset);
    arrow.lineTo(arrowZone.getCentreX(), arrowZone.getCentreY() + arrowInset);
    arrow.lineTo(arrowZone.getRight() - arrowInset, arrowZone.getCentreY() - arrowTopOffset);
    constexpr float enabledArrowAlpha = 0.9F;
    constexpr float disabledArrowAlpha = 0.2F;
    graphics.setColour(box.findColour(juce::ComboBox::arrowColourId)
                           .withAlpha(box.isEnabled() ? enabledArrowAlpha : disabledArrowAlpha));
    graphics.strokePath(arrow, juce::PathStrokeType(2.0F));
}
}  // namespace esgrove::plugin_shared
