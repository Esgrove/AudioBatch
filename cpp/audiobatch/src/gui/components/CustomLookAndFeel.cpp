/// Implementation of the CustomLookAndFeel styling.
/// Applies the palette of the active theme to the JUCE widgets, and provides the bundled Roboto fonts,
/// the CustomDocumentWindowButton used for title bar buttons,
/// and the drawing code for the title bar, tooltips, and popup menu items.

#include "gui/components/CustomLookAndFeel.h"

#include "BinaryData.h"
#include "gui/GuiLayout.h"
#include "gui/Theme.h"

#include <cmath>
#include <utility>

namespace audiobatch
{
namespace
{
/// Alpha of a title bar button glyph while the button is disabled or pressed.
constexpr float DIMMED_GLYPH_ALPHA {0.6f};

/// Opacity of the title bar icon while the window is inactive.
constexpr float INACTIVE_TITLE_ICON_OPACITY {0.6f};

/// Alpha of the combo box outline while the combo box has keyboard focus.
constexpr float COMBO_BOX_FOCUSED_OUTLINE_ALPHA {0.45f};

/// Alpha of the hyperlink button text colour.
constexpr float HYPERLINK_TEXT_ALPHA {0.9f};

/// Alpha of the highlighted popup menu item background.
constexpr float POPUP_MENU_HIGHLIGHT_ALPHA {0.18f};

/// Alpha of the linear slider track fill.
constexpr float SLIDER_TRACK_ALPHA {0.7f};

/// Alpha of the rotary slider value arc.
constexpr float ROTARY_SLIDER_FILL_ALPHA {0.72f};

/// Alpha of the text editor selection highlight.
constexpr float TEXT_EDITOR_HIGHLIGHT_ALPHA {0.24f};

/// Alpha of popup menu separator lines relative to the menu text colour.
constexpr float POPUP_MENU_SEPARATOR_ALPHA {0.3f};

/// Opacity of a column hover highlight relative to its pressed highlight.
constexpr float TABLE_HEADER_HOVER_ALPHA {0.625f};
/// Sort-arrow colour matching JUCE's existing table header rendering.
constexpr juce::uint32 TABLE_HEADER_SORT_ARROW_COLOUR {0x99000000};

/// Title bar button (close, minimise, maximise) drawn with the project palette.
/// Created by createDocumentWindowButton, ownership passes to the DocumentWindow.
class CustomDocumentWindowButton : public juce::Button
{
public:
    /// Stores the glyph paths and colours for one title bar button.
    /// The toggled shape is drawn when the button is in its toggled state,
    /// which the maximise button uses for the fullscreen glyph.
    CustomDocumentWindowButton(
        const juce::String& name,
        const juce::Colour buttonColour,
        juce::Path normal,
        juce::Path toggled
    ) :
        juce::Button(name),
        colour(buttonColour),
        normalShape(std::move(normal)),
        toggledShape(std::move(toggled))
    {}

    ~CustomDocumentWindowButton() override = default;

    CustomDocumentWindowButton(const CustomDocumentWindowButton&) = delete;
    CustomDocumentWindowButton& operator=(const CustomDocumentWindowButton&) = delete;
    CustomDocumentWindowButton(CustomDocumentWindowButton&&) = delete;
    CustomDocumentWindowButton& operator=(CustomDocumentWindowButton&&) = delete;

protected:
    /// Fills the button background for the current hover and pressed state and draws the glyph path.
    /// The close button highlights in orange, the others use a neutral grey.
    void paintButton(
        juce::Graphics& graphics,
        const bool shouldDrawButtonAsHighlighted,
        const bool shouldDrawButtonAsDown
    ) override
    {
        auto glyphColour = colour;

        graphics.fillAll(activePalette().window);

        if (!isEnabled() || shouldDrawButtonAsDown) {
            glyphColour = colour.withAlpha(DIMMED_GLYPH_ALPHA);
        }

        if (shouldDrawButtonAsHighlighted) {
            if (getName().equalsIgnoreCase("close")) {
                graphics.fillAll(activePalette().alert);
                glyphColour = activePalette().onAccent;
            } else {
                graphics.fillAll(activePalette().field);
                glyphColour = activePalette().textStrong;
            }
        }

        graphics.setColour(glyphColour);

        const auto& glyphPath = getToggleState() ? toggledShape : normalShape;
        const auto reducedRect = juce::Justification(juce::Justification::centred)
                                     .appliedToRectangle(juce::Rectangle(getHeight(), getHeight()), getLocalBounds())
                                     .toFloat()
                                     .reduced(static_cast<float>(getHeight()) * 0.3f);

        graphics.fillPath(glyphPath, glyphPath.getTransformToScaleToFit(reducedRect, true));
    }

private:
    /// Colour of the glyph, dimmed while the window is inactive.
    juce::Colour colour;
    /// The glyph while the button is not toggled.
    juce::Path normalShape;
    /// The glyph while the button is toggled, such as the restore glyph of a maximised window.
    juce::Path toggledShape;
    JUCE_LEAK_DETECTOR(CustomDocumentWindowButton)
};
}  // namespace

/// Aligns checkbox outlines with adjacent controls instead of applying JUCE's extra left inset.
void CustomLookAndFeel::drawToggleButton(
    juce::Graphics& graphics,
    juce::ToggleButton& button,
    const bool shouldDrawButtonAsHighlighted,
    const bool shouldDrawButtonAsDown
)
{
    const auto fontHeight = juce::jmin(
        layout::theme::TOGGLE_FONT_HEIGHT,
        static_cast<float>(button.getHeight()) * layout::theme::TOGGLE_FONT_HEIGHT_RATIO
    );
    const auto tickWidth = fontHeight * layout::theme::TOGGLE_TICK_WIDTH_RATIO;
    drawTickBox(
        graphics,
        button,
        0.5f,
        (static_cast<float>(button.getHeight()) - tickWidth) * 0.5f,
        tickWidth,
        tickWidth,
        button.getToggleState(),
        button.isEnabled(),
        shouldDrawButtonAsHighlighted,
        shouldDrawButtonAsDown
    );
    graphics.setColour(button.findColour(juce::ToggleButton::textColourId));
    graphics.setFont(fontHeight);
    if (!button.isEnabled()) {
        graphics.setOpacity(0.5f);
    }
    graphics.drawFittedText(
        button.getButtonText(),
        button.getLocalBounds().withTrimmedLeft(juce::roundToInt(tickWidth) + layout::theme::TOGGLE_TEXT_SPACING),
        juce::Justification::centredLeft,
        1
    );
}

/// Returns the proportional font created from the embedded Roboto typeface.
/// The font is created on first use, so no font construction runs during static initialization.
const juce::Font& CustomLookAndFeel::getTextFont()
{
    // The typeface constructor leaves the name and style empty,
    // which withTypeface on default options would assert on in debug builds.
    static const juce::Font FONT {juce::FontOptions {
        juce::Typeface::createSystemTypefaceFor(BinaryData::RobotoRegular_ttf, BinaryData::RobotoRegular_ttfSize)
    }};
    return FONT;
}

/// Returns the base monospaced font created from the embedded Roboto Mono typeface, before height is applied.
/// The font is created on first use, so no font construction runs during static initialization.
const juce::Font& CustomLookAndFeel::getMonoBaseFont()
{
    // The typeface constructor leaves the name and style empty,
    // which withTypeface on default options would assert on in debug builds.
    static const juce::Font FONT {juce::FontOptions {juce::Typeface::createSystemTypefaceFor(
        BinaryData::RobotoMonoRegular_ttf, BinaryData::RobotoMonoRegular_ttfSize
    )}};
    return FONT;
}

/// Applies the active theme and installs the application font.
CustomLookAndFeel::CustomLookAndFeel()
{
    applyActiveTheme();
    setDefaultSansSerifTypeface(getTextFont().getTypefacePtr());
    setUsingNativeAlertWindows(true);
}

/// Gives every JUCE widget the colours of the active theme.
/// Existing components redraw only once they receive a look-and-feel change.
void CustomLookAndFeel::applyActiveTheme()
{
    const auto& palette = activePalette();
    // The arguments are the window, widget, and menu backgrounds, the outline, the default text and fill,
    // the highlighted text and fill, and the menu text.
    setColourScheme({
        palette.window,
        palette.panel,
        palette.field,
        palette.control,
        palette.text,
        palette.muted,
        palette.textStrong,
        palette.accent,
        palette.text,
    });

    setColour(juce::ComboBox::arrowColourId, palette.accent);
    setColour(juce::ComboBox::backgroundColourId, palette.panel);
    setColour(juce::ComboBox::focusedOutlineColourId, palette.accent.withAlpha(COMBO_BOX_FOCUSED_OUTLINE_ALPHA));
    setColour(juce::ComboBox::outlineColourId, palette.control);
    setColour(juce::HyperlinkButton::textColourId, palette.accent.withAlpha(HYPERLINK_TEXT_ALPHA));
    setColour(juce::PopupMenu::backgroundColourId, palette.panel);
    setColour(juce::PopupMenu::highlightedBackgroundColourId, palette.accent.withAlpha(POPUP_MENU_HIGHLIGHT_ALPHA));
    setColour(juce::PopupMenu::highlightedTextColourId, palette.textStrong);
    setColour(juce::PopupMenu::textColourId, palette.text);
    setColour(juce::ResizableWindow::backgroundColourId, palette.window);
    setColour(juce::TableHeaderComponent::backgroundColourId, palette.tableHeader);
    setColour(juce::TableHeaderComponent::outlineColourId, palette.tableHeaderOutline);
    setColour(juce::TableHeaderComponent::textColourId, palette.tableHeaderText);
    setColour(juce::TextButton::buttonColourId, palette.control);
    setColour(juce::TextButton::buttonOnColourId, palette.accent);
    setColour(juce::TextButton::textColourOffId, palette.textStrong.withAlpha(layout::theme::BUTTON_TEXT_ALPHA));
    setColour(juce::TextButton::textColourOnId, palette.onAccent);
    setColour(juce::Slider::backgroundColourId, palette.control);
    setColour(juce::Slider::trackColourId, palette.accent.withAlpha(SLIDER_TRACK_ALPHA));
    setColour(juce::Slider::thumbColourId, palette.textStrong);
    setColour(juce::Slider::rotarySliderFillColourId, palette.accent.withAlpha(ROTARY_SLIDER_FILL_ALPHA));
    setColour(juce::Slider::rotarySliderOutlineColourId, palette.control);
    setColour(juce::Slider::textBoxBackgroundColourId, palette.field);
    setColour(juce::Slider::textBoxTextColourId, palette.textStrong);
    setColour(juce::Slider::textBoxOutlineColourId, palette.control);
    setColour(juce::TextEditor::backgroundColourId, palette.panel);
    setColour(juce::TextEditor::highlightColourId, palette.accent.withAlpha(TEXT_EDITOR_HIGHLIGHT_ALPHA));
    setColour(juce::TextEditor::outlineColourId, palette.control);
    setColour(juce::TooltipWindow::backgroundColourId, palette.field);
    setColour(juce::TooltipWindow::textColourId, palette.textStrong);
    setColour(juce::AlertWindow::backgroundColourId, palette.panel);
    setColour(juce::CaretComponent::caretColourId, palette.accent);
    setColour(juce::DialogWindow::backgroundColourId, palette.panel);
}

/// Creates the close, minimise, and maximise buttons with the project palette
/// instead of the stock JUCE title bar button colours.
/// The caller takes ownership of the returned button.
juce::Button* CustomLookAndFeel::createDocumentWindowButton(const int buttonType)
{
    juce::Path shape;
    constexpr auto crossThickness = 0.15f;

    if (buttonType == juce::DocumentWindow::closeButton) {
        shape.addLineSegment({0.0f, 0.0f, 1.0f, 1.0f}, crossThickness);
        shape.addLineSegment({1.0f, 0.0f, 0.0f, 1.0f}, crossThickness);

        return new CustomDocumentWindowButton("close", activePalette().textSecondary, shape, shape);
    }

    if (buttonType == juce::DocumentWindow::minimiseButton) {
        shape.addLineSegment({0.0f, 0.5f, 1.0f, 0.5f}, crossThickness);

        return new CustomDocumentWindowButton("minimise", activePalette().textSecondary, shape, shape);
    }

    if (buttonType == juce::DocumentWindow::maximiseButton) {
        shape.addLineSegment({0.5f, 0.0f, 0.5f, 1.0f}, crossThickness);
        shape.addLineSegment({0.0f, 0.5f, 1.0f, 0.5f}, crossThickness);

        juce::Path fullscreenShape;
        fullscreenShape.startNewSubPath(layout::theme::FULLSCREEN_GLYPH_INSET, 100.0f);
        fullscreenShape.lineTo(0.0f, 100.0f);
        fullscreenShape.lineTo(0.0f, 0.0f);
        fullscreenShape.lineTo(100.0f, 0.0f);
        fullscreenShape.lineTo(100.0f, layout::theme::FULLSCREEN_GLYPH_INSET);
        fullscreenShape.addRectangle(
            layout::theme::FULLSCREEN_GLYPH_INSET, layout::theme::FULLSCREEN_GLYPH_INSET, 100.0f, 100.0f
        );
        juce::PathStrokeType(layout::theme::FULLSCREEN_GLYPH_STROKE_THICKNESS)
            .createStrokedPath(fullscreenShape, fullscreenShape);

        return new CustomDocumentWindowButton("maximise", activePalette().textSecondary, shape, fullscreenShape);
    }

    jassertfalse;
    return nullptr;
}

/// Draws the custom title bar with the project background colour and text font.
/// Only used on Windows, where the app opts out of the native title bar.
void CustomLookAndFeel::drawDocumentWindowTitleBar(
    juce::DocumentWindow& window,
    juce::Graphics& graphics,
    const int width,
    const int height,
    const int titleSpaceX,
    const int titleSpaceWidth,
    const juce::Image* icon,
    const bool drawTitleTextOnLeft
)
{
    if (width * height == 0) {
        return;
    }

    const auto isActive = window.isActiveWindow();

    graphics.setColour(activePalette().window);
    graphics.fillAll();

    const auto font = getTextFont().withHeight(static_cast<float>(height) * 0.54f);
    graphics.setFont(font);

    const auto textWidth = juce::roundToInt(std::ceil(juce::TextLayout::getStringWidth(font, window.getName())));
    auto iconWidth = 0;
    auto iconHeight = 0;

    if (icon != nullptr) {
        iconHeight = juce::roundToIntAccurate(static_cast<double>(font.getHeight()));
        iconWidth = icon->getWidth() / icon->getHeight() * iconHeight + 4;
    }

    const auto contentWidth = juce::jmin(titleSpaceWidth, textWidth + iconWidth);
    auto textX = drawTitleTextOnLeft ? titleSpaceX : juce::jmax(titleSpaceX, (width - contentWidth) / 2);

    if (textX + contentWidth > titleSpaceX + titleSpaceWidth) {
        textX = titleSpaceX + titleSpaceWidth - contentWidth;
    }

    if (icon != nullptr) {
        graphics.setOpacity(isActive ? 1.0f : INACTIVE_TITLE_ICON_OPACITY);
        graphics.drawImageWithin(
            *icon, textX, (height - iconHeight) / 2, iconWidth, iconHeight, juce::RectanglePlacement::centred, false
        );
        textX += iconWidth;
    }

    textX += 4;
    const auto availableTextWidth = juce::jmax(0, titleSpaceX + titleSpaceWidth - textX);
    graphics.setColour(activePalette().text);
    graphics.drawText(window.getName(), textX, 0, availableTextWidth, height, juce::Justification::centredLeft, true);
}

/// Uses popup-menu colours for menu-bar hover and open states instead of toggle-button colours.
void CustomLookAndFeel::drawMenuBarItem(
    juce::Graphics& graphics,
    const int width,
    const int height,
    const int itemIndex,
    const juce::String& itemText,
    const bool isMouseOverItem,
    const bool isMenuOpen,
    const bool /*isMouseOverBar*/,
    juce::MenuBarComponent& menuBar
)
{
    const auto enabled = menuBar.isEnabled();
    const auto highlighted = enabled && (isMouseOverItem || isMenuOpen);
    if (highlighted) {
        graphics.fillAll(menuBar.findColour(juce::PopupMenu::highlightedBackgroundColourId));
    }
    graphics.setColour(
        menuBar.findColour(highlighted ? juce::PopupMenu::highlightedTextColourId : juce::PopupMenu::textColourId)
            .withMultipliedAlpha(enabled ? 1.0f : 0.5f)
    );
    graphics.setFont(getMenuBarFont(menuBar, itemIndex, itemText));
    graphics.drawFittedText(itemText, 0, 0, width, height, juce::Justification::centred, 1);
}

/// Draws popup menu items with the project Roboto font.
/// JUCE offers no smaller hook for the menu item font, so the whole item painting is replicated here.
void CustomLookAndFeel::drawPopupMenuItem(
    juce::Graphics& graphics,
    const juce::Rectangle<int>& area,
    const bool isSeparator,
    const bool isActive,
    const bool isHighlighted,
    const bool isTicked,
    const bool hasSubMenu,
    const juce::String& text,
    const juce::String& shortcutKeyText,
    const juce::Drawable* icon,
    const juce::Colour* textColourToUse
)
{
    if (isSeparator) {
        auto separatorArea = area.reduced(layout::theme::POPUP_MENU_SEPARATOR_INSET, 0);
        separatorArea.removeFromTop(juce::roundToInt(static_cast<float>(separatorArea.getHeight()) * 0.5f - 0.5f));
        graphics.setColour(findColour(juce::PopupMenu::textColourId).withAlpha(POPUP_MENU_SEPARATOR_ALPHA));
        graphics.fillRect(separatorArea.removeFromTop(1));
    } else {
        const auto textColour
            = textColourToUse == nullptr ? findColour(juce::PopupMenu::textColourId) : *textColourToUse;

        auto itemArea = area.reduced(1);

        if (isHighlighted && isActive) {
            graphics.setColour(findColour(juce::PopupMenu::highlightedBackgroundColourId));
            graphics.fillRect(itemArea);
            graphics.setColour(findColour(juce::PopupMenu::highlightedTextColourId));
        } else {
            graphics.setColour(textColour.withMultipliedAlpha(isActive ? 1.0f : 0.5f));
        }

        itemArea.reduce(
            juce::jmin(
                layout::theme::POPUP_MENU_ITEM_MAXIMUM_PADDING,
                area.getWidth() / layout::theme::POPUP_MENU_ITEM_PADDING_DIVISOR
            ),
            0
        );

        auto font = getPopupMenuFont();
        const auto maxFontHeight = juce::jmin(font.getHeight(), static_cast<float>(area.getHeight()) / 1.3f);
        if (font.getHeight() > maxFontHeight) {
            font.setHeight(maxFontHeight);
        }

        graphics.setFont(font);

        const auto iconArea = itemArea.removeFromLeft(juce::roundToInt(maxFontHeight)).toFloat();

        if (icon != nullptr) {
            icon->drawWithin(
                graphics,
                iconArea,
                static_cast<int>(
                    static_cast<unsigned int>(juce::RectanglePlacement::centred)
                    | static_cast<unsigned int>(juce::RectanglePlacement::onlyReduceInSize)
                ),
                1.0f
            );
            itemArea.removeFromLeft(juce::roundToInt(maxFontHeight * 0.5f));
        } else if (isTicked) {
            const auto tick = getTickShape(1.0f);
            graphics.fillPath(
                tick,
                tick.getTransformToScaleToFit(
                    iconArea.reduced(iconArea.getWidth() / layout::theme::POPUP_MENU_TICK_INSET_DIVISOR, 0).toFloat(),
                    true
                )
            );
        }

        if (hasSubMenu) {
            const auto arrowHeight = 0.6f * getPopupMenuFont().getAscent();

            const auto arrowX = static_cast<float>(itemArea.removeFromRight(static_cast<int>(arrowHeight)).getX());
            const auto centreY = static_cast<float>(itemArea.getCentreY());

            juce::Path path;
            path.startNewSubPath(arrowX, centreY - arrowHeight * 0.5f);
            path.lineTo(arrowX + arrowHeight * layout::theme::SUB_MENU_ARROW_WIDTH_RATIO, centreY);
            path.lineTo(arrowX, centreY + arrowHeight * 0.5f);

            graphics.strokePath(path, juce::PathStrokeType(2.0f));
        }

        itemArea.removeFromRight(3);
        graphics.drawFittedText(text, itemArea, juce::Justification::centredLeft, 1);

        if (shortcutKeyText.isNotEmpty()) {
            auto shortcutFont = font;
            shortcutFont.setHeight(shortcutFont.getHeight() * layout::theme::SHORTCUT_FONT_HEIGHT_RATIO);
            shortcutFont.setHorizontalScale(layout::theme::SHORTCUT_FONT_HORIZONTAL_SCALE);
            graphics.setFont(shortcutFont);
            graphics.drawText(shortcutKeyText, itemArea, juce::Justification::centredRight, true);
        }
    }
}

/// Draws column titles one logical pixel larger with the embedded Roboto face.
/// Preserves JUCE's hover feedback, text inset, and reserved sort-arrow space.
void CustomLookAndFeel::drawTableHeaderColumn(
    juce::Graphics& graphics,
    juce::TableHeaderComponent& header,
    const juce::String& columnName,
    int /*columnId*/,
    const int width,
    const int height,
    const bool isMouseOver,
    const bool isMouseDown,
    const int columnFlags
)
{
    const auto highlightColour = header.findColour(juce::TableHeaderComponent::highlightColourId);
    if (isMouseDown) {
        graphics.fillAll(highlightColour);
    } else if (isMouseOver) {
        graphics.fillAll(highlightColour.withMultipliedAlpha(TABLE_HEADER_HOVER_ALPHA));
    }

    juce::Rectangle<int> area(width, height);
    area.reduce(layout::theme::TABLE_HEADER_TEXT_INSET, 0);
    const auto flags = static_cast<unsigned int>(columnFlags);
    constexpr auto sortedForwards = static_cast<unsigned int>(juce::TableHeaderComponent::sortedForwards);
    constexpr auto sortedBackwards = static_cast<unsigned int>(juce::TableHeaderComponent::sortedBackwards);
    if ((flags & (sortedForwards | sortedBackwards)) != 0) {
        juce::Path sortArrow;
        const auto tip = (flags & sortedForwards) != 0 ? -layout::theme::TABLE_HEADER_SORT_ARROW_TIP
                                                       : layout::theme::TABLE_HEADER_SORT_ARROW_TIP;
        sortArrow.addTriangle(0.0f, 0.0f, 0.5f, tip, 1.0f, 0.0f);
        graphics.setColour(juce::Colour(TABLE_HEADER_SORT_ARROW_COLOUR));
        graphics.fillPath(
            sortArrow, sortArrow.getTransformToScaleToFit(area.removeFromRight(height / 2).reduced(2).toFloat(), true)
        );
    }

    graphics.setColour(header.findColour(juce::TableHeaderComponent::textColourId));
    graphics.setFont(getTableHeaderFont(height));
    graphics.drawFittedText(columnName, area, juce::Justification::centredLeft, 1);
}

/// Returns the column title font for a table header of the given height.
/// It keeps JUCE's height-proportional title size and adds one logical pixel.
juce::Font CustomLookAndFeel::getTableHeaderFont(const int headerHeight)
{
    return getTextFont().withHeight(
        static_cast<float>(headerHeight) * layout::theme::TABLE_HEADER_FONT_HEIGHT_RATIO
        + layout::theme::TABLE_HEADER_FONT_HEIGHT_INCREASE
    );
}

/// Adds vertical breathing room to default popup rows while preserving separators and explicitly sized menus.
void CustomLookAndFeel::getIdealPopupMenuItemSize(
    const juce::String& text,
    const bool isSeparator,
    const int standardMenuItemHeight,
    int& idealWidth,
    int& idealHeight
)
{
    const auto itemHeight
        = !isSeparator && standardMenuItemHeight <= 0 ? layout::theme::POPUP_MENU_ITEM_HEIGHT : standardMenuItemHeight;
    juce::LookAndFeel_V4::getIdealPopupMenuItemSize(text, isSeparator, itemHeight, idealWidth, idealHeight);
}

/// Keeps top-level menu labels slightly smaller than JUCE's height-proportional default.
juce::Font CustomLookAndFeel::getMenuBarFont(
    juce::MenuBarComponent& /*menuBar*/,
    int /*itemIndex*/,
    const juce::String& /*itemText*/
)
{
    return getTextFont().withHeight(layout::theme::MENU_BAR_FONT_HEIGHT);
}

/// Uses the same embedded Roboto font for popup sizing and item painting.
juce::Font CustomLookAndFeel::getPopupMenuFont()
{
    return getTextFont().withHeight(layout::theme::POPUP_MENU_FONT_HEIGHT);
}

/// Returns the button label font, scaled down with the button height and capped at 16 points.
juce::Font CustomLookAndFeel::getTextButtonFont(juce::TextButton& /*button*/, const int buttonHeight)
{
    return getTextFont().withHeight(
        juce::jmin(
            layout::theme::MAXIMUM_BUTTON_FONT_HEIGHT,
            static_cast<float>(buttonHeight) * layout::theme::BUTTON_FONT_HEIGHT_RATIO
        )
    );
}

/// Draws tooltips with the project font and rounded background.
void CustomLookAndFeel::drawTooltip(
    juce::Graphics& graphics,
    const juce::String& text,
    const int width,
    const int height
)
{
    const juce::Rectangle bounds {width, height};
    graphics.setColour(findColour(juce::TooltipWindow::backgroundColourId));
    graphics.fillRoundedRectangle(bounds.toFloat(), layout::theme::TOOLTIP_CORNER_RADIUS);
    layoutTooltipText(text, findColour(juce::TooltipWindow::textColourId))
        .draw(graphics, {static_cast<float>(width), static_cast<float>(height)});
}

/// Lays out tooltip text with balanced line lengths and a capped width.
/// Shared by drawTooltip so the drawn text and its measured size always agree.
juce::TextLayout CustomLookAndFeel::layoutTooltipText(const juce::String& text, const juce::Colour colour) noexcept
{
    juce::AttributedString attributedText;
    attributedText.setJustification(juce::Justification::centred);
    attributedText.append(text, getTextFont().withHeight(layout::theme::TOOLTIP_FONT_HEIGHT), colour);

    juce::TextLayout layout;
    layout.createLayoutWithBalancedLineLengths(
        attributedText, static_cast<float>(layout::theme::TOOLTIP_MAXIMUM_WIDTH)
    );
    return layout;
}
}  // namespace audiobatch
