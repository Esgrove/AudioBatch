/// Implements the layout of MSControlEditor: the content height of each band count, the header and toolbar rows,
/// the cards and the controls in them, the content size and scale from the editor state,
/// and EditorSurface, which draws the cards.

#include "MSControlEditor.h"
#include "Parameters.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/ProcessingToolbar.h"
#include "plugin-shared/ui/Theme.h"

#include <algorithm>
#include <array>
#include <cstddef>
#include <span>
#include <utility>

namespace esgrove::ms_control
{
namespace
{
/// Space around the content, in logical pixels.
constexpr int MARGIN {10};
/// Height of the header row.
constexpr int HEADER_HEIGHT {32};
/// Gap between the header row and the toolbar row.
constexpr int HEADER_GAP {6};
/// Gap between cards, and between the toolbar row and the first cards.
constexpr int CARD_GAP {SCOPE_GAP};
/// Length of the scope disclosure along the right margin.
constexpr int DISCLOSURE_LENGTH {48};
/// Space between the edge of a card and its controls.
constexpr int CARD_PADDING {12};
/// Height of the title of a card.
constexpr int CARD_TITLE_HEIGHT {20};
/// Gap between the title of a card and its controls.
constexpr int CARD_TITLE_GAP {6};
/// Height of a caption above a slider.
constexpr int CAPTION_HEIGHT {18};
/// Height of a slider with its value box.
constexpr int SLIDER_HEIGHT {24};
/// Gap between the two sliders of a card.
constexpr int SLIDER_ROW_GAP {8};
/// Height of a text button, an icon button, or a radio choice row.
constexpr int BUTTON_HEIGHT {24};
/// Gap between controls in a row.
constexpr int CONTROL_GAP {12};
/// Small gap between related controls, such as Undo and Redo.
constexpr int TIGHT_GAP {4};
/// Width of the product name in the header.
constexpr int TITLE_WIDTH {104};
/// Width of the Settings, Undo, and Redo icon buttons.
constexpr int ICON_BUTTON_WIDTH {24};
/// Width of the Bypass button.
constexpr int BYPASS_WIDTH {72};
/// Width of the Mono and Delta buttons.
constexpr int AUDITION_BUTTON_WIDTH {60};
/// Width of the caption before the Listen segments.
constexpr int LISTEN_CAPTION_WIDTH {48};
/// Width of the Listen segments, which share it equally.
constexpr int LISTEN_WIDTH {186};
/// Width of the Swap, Invert L, and Invert R buttons, which sets the width of the Input card.
constexpr int INPUT_BUTTON_WIDTH {88};
/// Number of switches in the Input card.
constexpr int INPUT_BUTTON_COUNT {3};
/// Width of the title of the Bands card before the band count.
constexpr int BANDS_TITLE_WIDTH {52};
/// Width of the band count segments.
constexpr int BAND_COUNT_WIDTH {120};
/// Gap between the band count and the column captions.
constexpr int BAND_HEADER_GAP {6};
/// Width of the band names in front of the band rows.
constexpr int BAND_NAME_WIDTH {54};
/// Width and height of the Solo button after a band name.
constexpr int SOLO_BUTTON_SIZE {22};
/// Height of a band row.
constexpr int BAND_ROW_HEIGHT {28};
/// Number of slider columns in a band row: Mid, Side, Width, and the crossover above the band.
constexpr int BAND_COLUMNS {4};
/// Height of one horizontal peak meter.
constexpr int METER_ROW_HEIGHT {14};
/// Gap between the Mid and Side peak meters.
constexpr int METER_ROW_GAP {2};
/// Height of the numbered scale below the peak meters.
constexpr int SCALE_HEIGHT {14};
/// Height of the controls of the Meters card, which the correlation meter fills.
constexpr int METERS_HEIGHT {48};
/// Gap between the peak meters, the correlation meter, and the measured width.
constexpr int METER_SECTION_GAP {24};
/// Width of the measured width with its caption, which end at the edge of the card.
/// The rare "Side only" narrows its letters to fit.
constexpr int WIDTH_READOUT_WIDTH {56};
/// Share of the meter width that the correlation meter takes while it is below its largest width.
constexpr float CORRELATION_SHARE {0.3F};
/// Largest width of the correlation meter. A wider editor gives all further width to the peak meters.
constexpr int CORRELATION_MAX_WIDTH {260};
/// Height of a slider with the caption above it.
constexpr int CAPTIONED_SLIDER_HEIGHT {CAPTION_HEIGHT + SLIDER_HEIGHT};
/// Height of the controls of a main card: its title and two captioned sliders.
constexpr int MAIN_CARD_CONTENT_HEIGHT {
    CARD_TITLE_HEIGHT + CARD_TITLE_GAP + CAPTIONED_SLIDER_HEIGHT * 2 + SLIDER_ROW_GAP,
};
/// Height of a main card.
constexpr int MAIN_CARD_HEIGHT {MAIN_CARD_CONTENT_HEIGHT + CARD_PADDING * 2};
/// Height of the Meters card.
constexpr int METERS_CARD_HEIGHT {METERS_HEIGHT + CARD_PADDING * 2};
/// Index of the Bands card among the cards.
constexpr std::size_t BANDS_CARD {MAIN_CARD_COUNT};
/// Index of the Meters card among the cards.
constexpr std::size_t METERS_CARD {MAIN_CARD_COUNT + 1};
/// Band names for two, three, and four bands, each from the lowest band, with no name for a band above the count.
constexpr std::array<std::array<const char*, MAX_BANDS>, BAND_COUNT_CHOICES> BAND_NAMES {
    {
        {"Low", "High", "", ""},
        {"Low", "Middle", "High", ""},
        {"Low", "Low Mid", "High Mid", "High"},
    },
};

/// Returns the height of the Bands card: its title row, the column captions, and one row per band.
constexpr int bandsCardHeight(const int bandCount)
{
    return CARD_PADDING * 2 + BUTTON_HEIGHT + BAND_HEADER_GAP + CAPTION_HEIGHT + BAND_ROW_HEIGHT * bandCount;
}

/// Places a caption above a slider in one column.
void placeCaptioned(CaptionedSlider& control, juce::Rectangle<int> column)
{
    control.caption.setBounds(column.removeFromTop(CAPTION_HEIGHT));
    control.control.slider.setBounds(column.removeFromTop(SLIDER_HEIGHT));
}

/// Returns a header slot at the height of a button, centred in the row.
juce::Rectangle<int> buttonSlot(const juce::Rectangle<int> slot)
{
    return slot.withSizeKeepingCentre(slot.getWidth(), BUTTON_HEIGHT);
}
}  // namespace

/// Returns the height of the editor content for a band count, in logical pixels.
/// The content has no part that gains from more height, so each band count has one height:
/// the header, the toolbar, the main cards, the Bands card with its rows, and the Meters card.
int editorContentHeight(const int bandCount)
{
    const int bands = std::clamp(bandCount, static_cast<int>(MIN_BANDS), static_cast<int>(MAX_BANDS));
    return MARGIN * 2 + HEADER_HEIGHT + HEADER_GAP + plugin_shared::PROCESSING_TOOLBAR_HEIGHT + CARD_GAP * 3
        + MAIN_CARD_HEIGHT + bandsCardHeight(bands) + METERS_CARD_HEIGHT;
}

/// Returns the side of the square scope card in logical pixels,
/// from the top of the main cards to the bottom of the Meters card.
int scopeCardSide(const int bandCount)
{
    return editorContentHeight(bandCount) - MARGIN * 2 - HEADER_HEIGHT - HEADER_GAP
        - plugin_shared::PROCESSING_TOOLBAR_HEIGHT - CARD_GAP;
}

/// Returns the bounds of the cards, from the Input card to the Meters card.
std::span<const juce::Rectangle<int>> EditorSurface::getCards() const noexcept
{
    return cards;
}

/// Sets the bounds of the cards and draws them again when they change.
void EditorSurface::setCards(const std::array<juce::Rectangle<int>, CARD_COUNT>& bounds)
{
    if (cards != bounds) {
        cards = bounds;
        repaint();
    }
}

/// Draws the cards in the panel colour of the active theme, on the window colour the editor draws behind them.
void EditorSurface::paint(juce::Graphics& graphics)
{
    graphics.setColour(juce::Colour(plugin_shared::activePalette().panel));
    for (const auto& card : cards) {
        graphics.fillRoundedRectangle(card.toFloat(), plugin_shared::corner_radius::PANEL);
    }
}

/// Gives the content the whole editor at the editor scale, lays the controls out in it,
/// and stores the size of the controls in the editor state, so the next editor opens at the same width.
/// The width of the open scope is not part of it, so the scope opens and closes beside unchanged controls.
void MSControlEditor::resized()
{
    const int contentWidth = plugin_shared::logicalEditorLength(getWidth(), scalePercent);
    const int contentHeight = plugin_shared::logicalEditorLength(getHeight(), scalePercent);
    content.setTransform(
        juce::AffineTransform::scale(static_cast<float>(plugin_shared::editorScaleFactor(scalePercent)))
    );
    content.setBounds(0, 0, contentWidth, contentHeight);
    layoutContent();
    if (!applyingEditorState) {
        const juce::ScopedValueSetter<bool> guard(applyingEditorState, true);
        editorState.setProperty(
            EDITOR_WIDTH_PROPERTY, plugin_shared::logicalEditorLength(getWidth() - scopePixels, scalePercent), nullptr
        );
        editorState.setProperty(EDITOR_HEIGHT_PROPERTY, contentHeight, nullptr);
    }
}

/// Applies the editor scale and the width of the controls of the editor state,
/// at the content height of the band count, with the open scope beside the controls.
/// The resize limits follow the scale and fix the height, and a saved width is clamped to the limits.
/// Several pixel widths round to one saved width at larger scales,
/// so a current width that matches the saved one stays as it is.
void MSControlEditor::applyEditorState()
{
    const juce::ScopedValueSetter<bool> guard(applyingEditorState, true);
    scalePercent = plugin_shared::validEditorScale(
        static_cast<int>(editorState.getProperty(EDITOR_SCALE_PROPERTY, DEFAULT_EDITOR_SCALE))
    );
    const int controlsWidth = std::clamp(
        static_cast<int>(editorState.getProperty(EDITOR_WIDTH_PROPERTY, EDITOR_DEFAULT_WIDTH)),
        EDITOR_MIN_WIDTH,
        EDITOR_MAX_WIDTH
    );
    const int contentHeight = editorContentHeight(bandRowsShown);
    const auto scaled = [this](const int length) { return plugin_shared::scaledEditorLength(length, scalePercent); };
    const int currentPixels = getWidth() - scopePixels;
    const int controlsPixels = plugin_shared::logicalEditorLength(currentPixels, scalePercent) == controlsWidth
        ? currentPixels
        : scaled(controlsWidth);
    scopePixels = scopeWidth(scalePercent);
    setResizeLimits(
        scaled(EDITOR_MIN_WIDTH) + scopePixels,
        scaled(contentHeight),
        scaled(EDITOR_MAX_WIDTH) + scopePixels,
        scaled(contentHeight)
    );
    setSize(controlsPixels + scopePixels, scaled(contentHeight));
    resized();
}

/// Lays out the Bands card: its title and the band count, the column captions,
/// and one row per band, with the crossover at the top of each band but the highest.
void MSControlEditor::layoutBands(const juce::Rectangle<int> card)
{
    bandsBackdrop.setBounds(card);
    auto area = card.reduced(CARD_PADDING);
    auto header = area.removeFromTop(BUTTON_HEIGHT);
    bandsTitle.setBounds(header.removeFromLeft(BANDS_TITLE_WIDTH));
    bandCount.choice.setBounds(header.removeFromLeft(BAND_COUNT_WIDTH));
    area.removeFromTop(BAND_HEADER_GAP);

    const int shown = std::clamp(bandRowsShown, static_cast<int>(MIN_BANDS), static_cast<int>(MAX_BANDS));
    auto captions = area.removeFromTop(CAPTION_HEIGHT);
    captions.removeFromLeft(BAND_NAME_WIDTH + TIGHT_GAP + SOLO_BUTTON_SIZE + CONTROL_GAP);
    const int columnWidth = (captions.getWidth() - CONTROL_GAP * (BAND_COLUMNS - 1)) / BAND_COLUMNS;
    for (auto& caption : bandColumnCaptions) {
        caption.setBounds(captions.removeFromLeft(columnWidth));
        captions.removeFromLeft(CONTROL_GAP);
    }

    const auto& names = BAND_NAMES.at(static_cast<std::size_t>(shown) - MIN_BANDS);
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        auto& row = bandRows.at(band);
        const bool visible = std::cmp_less(band, shown);
        auto line = area.removeFromTop(BAND_ROW_HEIGHT).withSizeKeepingCentre(area.getWidth(), SLIDER_HEIGHT);
        row.name.setText(names.at(band), juce::dontSendNotification);
        row.name.setBounds(line.removeFromLeft(BAND_NAME_WIDTH));
        row.name.setVisible(visible);
        line.removeFromLeft(TIGHT_GAP);
        row.solo.setBounds(
            line.removeFromLeft(SOLO_BUTTON_SIZE).withSizeKeepingCentre(SOLO_BUTTON_SIZE, SOLO_BUTTON_SIZE)
        );
        row.solo.setVisible(visible);
        line.removeFromLeft(CONTROL_GAP);
        for (auto* trim : {&row.mid.slider, &row.side.slider, &row.width.slider}) {
            trim->setBounds(line.removeFromLeft(columnWidth));
            line.removeFromLeft(CONTROL_GAP);
            trim->setVisible(visible);
        }
        if (band < CROSSOVER_COUNT) {
            auto& crossover = crossovers.at(band).slider;
            crossover.setBounds(line.removeFromLeft(columnWidth));
            crossover.setVisible(std::cmp_less(band, shown - 1));
        }
    }
}

/// Lays the content out from the top: the header, the toolbar, the main cards side by side,
/// the Bands card, and the Meters card, with the open scope to the right of them. Open Settings follow their button.
void MSControlEditor::layoutContent()
{
    auto area = content.getLocalBounds().reduced(MARGIN);
    layoutHeader(area.removeFromTop(HEADER_HEIGHT));
    area.removeFromTop(HEADER_GAP);
    auto toolbarRow = area.removeFromTop(plugin_shared::PROCESSING_TOOLBAR_HEIGHT);
    toolbar.setBounds(
        toolbarRow.removeFromLeft(std::min(toolbarRow.getWidth(), plugin_shared::PROCESSING_TOOLBAR_MAX_WIDTH))
    );
    area.removeFromTop(CARD_GAP);
    scopeDisclosure.setBounds(
        juce::Rectangle<int>(content.getWidth() - MARGIN, area.getY(), MARGIN, area.getHeight())
            .withSizeKeepingCentre(MARGIN, DISCLOSURE_LENGTH)
    );
    if (scopeSettings.shown) {
        scopeView.setBounds(area.removeFromRight(scopeCardSide(bandRowsShown)));
        area.removeFromRight(CARD_GAP);
    }

    std::array<juce::Rectangle<int>, CARD_COUNT> cards;
    layoutMainCards(area.removeFromTop(MAIN_CARD_HEIGHT), std::span(cards).first(MAIN_CARD_COUNT));
    area.removeFromTop(CARD_GAP);
    cards.at(BANDS_CARD) = area.removeFromTop(bandsCardHeight(bandRowsShown));
    layoutBands(cards.at(BANDS_CARD));
    area.removeFromTop(CARD_GAP);
    cards.at(METERS_CARD) = area.removeFromTop(METERS_CARD_HEIGHT);
    layoutMeters(cards.at(METERS_CARD));
    content.setCards(cards);
    updateSettingsBounds();
}

/// Lays out the header: the product name, the Settings gear, Undo, and Redo from the left,
/// and Bypass with the Listen choice before it from the right.
void MSControlEditor::layoutHeader(juce::Rectangle<int> area)
{
    titleLabel.setBounds(area.removeFromLeft(TITLE_WIDTH));
    area.removeFromLeft(TIGHT_GAP);
    settingsButton.setBounds(buttonSlot(area.removeFromLeft(ICON_BUTTON_WIDTH)));
    area.removeFromLeft(CONTROL_GAP);
    undoButton.setBounds(buttonSlot(area.removeFromLeft(ICON_BUTTON_WIDTH)));
    area.removeFromLeft(TIGHT_GAP);
    redoButton.setBounds(buttonSlot(area.removeFromLeft(ICON_BUTTON_WIDTH)));
    bypass.button.setBounds(buttonSlot(area.removeFromRight(BYPASS_WIDTH)));
    area.removeFromRight(CONTROL_GAP);
    delta.button.setBounds(buttonSlot(area.removeFromRight(AUDITION_BUTTON_WIDTH)));
    area.removeFromRight(TIGHT_GAP);
    mono.button.setBounds(buttonSlot(area.removeFromRight(AUDITION_BUTTON_WIDTH)));
    area.removeFromRight(CONTROL_GAP);
    listen.choice.setBounds(buttonSlot(area.removeFromRight(LISTEN_WIDTH)));
    area.removeFromRight(TIGHT_GAP * 2);
    listenCaption.setBounds(buttonSlot(area.removeFromRight(LISTEN_CAPTION_WIDTH)));
}

/// Lays out the four main cards side by side and the controls in them, and returns their bounds through mainCards.
/// The Input card is as wide as its switches, and Levels, Image, and Output share the rest:
/// Mid above Side, Width above Recover, and Pan above the output gain.
void MSControlEditor::layoutMainCards(juce::Rectangle<int> area, const std::span<juce::Rectangle<int>> mainCards)
{
    constexpr int sliderCards {static_cast<int>(MAIN_CARD_COUNT) - 1};
    mainCards.front() = area.removeFromLeft(INPUT_BUTTON_WIDTH + CARD_PADDING * 2);
    const int cardWidth = (area.getWidth() - CARD_GAP * sliderCards) / sliderCards;
    for (std::size_t card = 1; card < mainCards.size(); ++card) {
        area.removeFromLeft(CARD_GAP);
        // The last card takes the pixels the division left over, so the cards end at the margin.
        mainCards[card] = card + 1 < mainCards.size() ? area.removeFromLeft(cardWidth) : area;
    }
    const auto belowTitle = [this, &mainCards](const std::size_t card) {
        auto inner = mainCards[card].reduced(CARD_PADDING);
        mainCardTitles.at(card).setBounds(inner.removeFromTop(CARD_TITLE_HEIGHT));
        inner.removeFromTop(CARD_TITLE_GAP);
        return inner;
    };

    auto input = belowTitle(0);
    const int buttonGap = (input.getHeight() - BUTTON_HEIGHT * INPUT_BUTTON_COUNT) / (INPUT_BUTTON_COUNT - 1);
    for (auto* toggle : {&swap.button, &invertLeft.button, &invertRight.button}) {
        toggle->setBounds(input.removeFromTop(BUTTON_HEIGHT));
        input.removeFromTop(buttonGap);
    }
    const std::array<CaptionedSlider*, sliderCards> upper {&mid, &width, &pan};
    const std::array<CaptionedSlider*, sliderCards> lower {&side, &recover, &output};
    for (std::size_t column = 0; column < upper.size(); ++column) {
        auto inner = belowTitle(column + 1);
        placeCaptioned(*upper.at(column), inner.removeFromTop(CAPTIONED_SLIDER_HEIGHT));
        inner.removeFromTop(SLIDER_ROW_GAP);
        placeCaptioned(*lower.at(column), inner.removeFromTop(CAPTIONED_SLIDER_HEIGHT));
    }
}

/// Lays out the Meters card:
/// the Mid and Side peak meters above their scale, which spans exactly the meter range on them,
/// then the correlation meter, and the measured width, whose caption and value end at the edge of the card.
/// The correlation meter takes its share of the width up to its largest width,
/// so the peak meters, whose scale gains resolution with width, take most of the card and all of a wide one.
void MSControlEditor::layoutMeters(const juce::Rectangle<int> card)
{
    auto area = card.reduced(CARD_PADDING);
    auto widthArea = area.removeFromRight(WIDTH_READOUT_WIDTH);
    widthCaption.setBounds(widthArea.removeFromTop(CAPTION_HEIGHT));
    widthReadout.setBounds(widthArea.removeFromTop(SLIDER_HEIGHT));
    area.removeFromRight(METER_SECTION_GAP);

    const int meterWidth = area.getWidth() - METER_SECTION_GAP;
    const int correlationWidth
        = std::min(CORRELATION_MAX_WIDTH, juce::roundToInt(static_cast<float>(meterWidth) * CORRELATION_SHARE));
    const int peakWidth = meterWidth - correlationWidth;
    auto peaks = area.removeFromLeft(peakWidth).withSizeKeepingCentre(
        peakWidth, METER_ROW_HEIGHT * 2 + METER_ROW_GAP + SCALE_HEIGHT
    );
    midMeter.setBounds(peaks.removeFromTop(METER_ROW_HEIGHT));
    peaks.removeFromTop(METER_ROW_GAP);
    sideMeter.setBounds(peaks.removeFromTop(METER_ROW_HEIGHT));
    const auto levels = sideMeter.levelBounds().toNearestInt() + sideMeter.getPosition();
    meterScale.setBoundsAroundLevels({levels.getX(), peaks.getY(), levels.getWidth(), SCALE_HEIGHT});
    area.removeFromLeft(METER_SECTION_GAP);
    correlationMeter.setBounds(area);
}
}  // namespace esgrove::ms_control
