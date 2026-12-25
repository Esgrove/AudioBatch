/// Application-wide JUCE look-and-feel, fonts, and desktop control drawing in the colours of the active theme.

#pragma once
#include "gui/GuiLayout.h"

#include <JuceHeader.h>

namespace audiobatch
{
/// Look-and-feel with the project's fonts, the colours of the active theme, and popup styling.
class CustomLookAndFeel : public juce::LookAndFeel_V4
{
public:
    CustomLookAndFeel();

    /// Returns the monospaced font used for tabular values and status text.
    [[nodiscard]] static juce::Font get_mono_font()
    {
        return getMonoBaseFont().withHeight(layout::theme::MONO_FONT_HEIGHT);
    }

    [[nodiscard]] static const juce::Font& getMonoBaseFont();
    [[nodiscard]] static const juce::Font& getTextFont();
    [[nodiscard]] static juce::Font getTableHeaderFont(int headerHeight);

    static juce::TextLayout layoutTooltipText(const juce::String& text, juce::Colour colour) noexcept;

    void applyActiveTheme();

    // juce::LookAndFeel_V4
    juce::Button* createDocumentWindowButton(int buttonType) override;

    /// Uses the monospaced font so numeric choices align.
    juce::Font getComboBoxFont(juce::ComboBox& /*comboBox*/) override
    {
        return get_mono_font();
    }

    juce::Font getMenuBarFont(juce::MenuBarComponent& menuBar, int itemIndex, const juce::String& itemText) override;
    juce::Font getPopupMenuFont() override;
    juce::Font getTextButtonFont(juce::TextButton& button, int buttonHeight) override;

    void drawDocumentWindowTitleBar(
        juce::DocumentWindow& window,
        juce::Graphics& graphics,
        int width,
        int height,
        int titleSpaceX,
        int titleSpaceWidth,
        const juce::Image* icon,
        bool drawTitleTextOnLeft
    ) override;
    void drawMenuBarItem(
        juce::Graphics& graphics,
        int width,
        int height,
        int itemIndex,
        const juce::String& itemText,
        bool isMouseOverItem,
        bool isMenuOpen,
        bool isMouseOverBar,
        juce::MenuBarComponent& menuBar
    ) override;
    void drawPopupMenuItem(
        juce::Graphics& graphics,
        const juce::Rectangle<int>& area,
        bool isSeparator,
        bool isActive,
        bool isHighlighted,
        bool isTicked,
        bool hasSubMenu,
        const juce::String& text,
        const juce::String& shortcutKeyText,
        const juce::Drawable* icon,
        const juce::Colour* textColourToUse
    ) override;
    void drawTableHeaderColumn(
        juce::Graphics& graphics,
        juce::TableHeaderComponent& header,
        const juce::String& columnName,
        int columnId,
        int width,
        int height,
        bool isMouseOver,
        bool isMouseDown,
        int columnFlags
    ) override;
    void drawToggleButton(
        juce::Graphics& graphics,
        juce::ToggleButton& button,
        bool shouldDrawButtonAsHighlighted,
        bool shouldDrawButtonAsDown
    ) override;
    void drawTooltip(juce::Graphics& graphics, const juce::String& text, int width, int height) override;
    void getIdealPopupMenuItemSize(
        const juce::String& text,
        bool isSeparator,
        int standardMenuItemHeight,
        int& idealWidth,
        int& idealHeight
    ) override;
};
}  // namespace audiobatch
