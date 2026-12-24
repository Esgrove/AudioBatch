/// Implements the layout of MSControlEditor: the header and toolbar rows, the place of the stereo scope,
/// the cards and the controls in them, the content size and scale from the editor state,
/// and EditorSurface, which draws the cards.

#include "MSControlEditor.h"
#include "Parameters.h"
#include "plugin-shared/ui/ChannelButtons.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/ProcessingToolbar.h"
#include "plugin-shared/ui/Theme.h"
#include "scope/ScopeSettings.h"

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
/// Width of the Input heading above the centred column of square switches.
constexpr int INPUT_BUTTON_WIDTH {52};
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
/// Smallest height of a band row, which four bands have in the lowest editor.
constexpr int BAND_ROW_MIN_HEIGHT {28};
/// Largest height of a band row, which keeps the rows of a high editor together below their captions.
constexpr int BAND_ROW_MAX_HEIGHT {56};
/// Number of sliders of a band as a length of a layout.
constexpr int BAND_SLIDERS {static_cast<int>(BAND_SLIDER_COUNT)};
/// Smallest and largest height of one of several lines of sliders in a band.
constexpr int BAND_LINE_MIN_HEIGHT {28};
constexpr int BAND_LINE_MAX_HEIGHT {34};
/// Smallest and largest gap between bands with several lines, which keeps the lines of a band together.
constexpr int BAND_MIN_GAP {8};
constexpr int BAND_MAX_GAP {32};
/// Width of the caption beside a slider in a band with several lines, which fits "Crossover".
constexpr int BAND_CAPTION_WIDTH {66};
/// Smallest height of one horizontal peak meter.
constexpr int METER_ROW_HEIGHT {14};
/// Gap between the Mid and Side peak meters.
constexpr int METER_ROW_GAP {2};
/// Height of the numbered scale below the peak meters.
constexpr int SCALE_HEIGHT {14};
/// Smallest height of the controls of the Meters card.
/// The correlation meter keeps it in a higher card, so its axis labels stay at its line.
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
/// Smallest height of the controls of a main card: its title and two captioned sliders.
constexpr int MAIN_CARD_CONTENT_HEIGHT {
    CARD_TITLE_HEIGHT + CARD_TITLE_GAP + CAPTIONED_SLIDER_HEIGHT * 2 + SLIDER_ROW_GAP,
};
/// Smallest height of a main card.
constexpr int MAIN_CARD_HEIGHT {MAIN_CARD_CONTENT_HEIGHT + CARD_PADDING * 2};
/// Smallest height of the Bands card: its title row, the column captions, and the rows of all bands.
/// Fewer bands have higher rows, so the band count moves no card.
constexpr int BANDS_CARD_HEIGHT {
    CARD_PADDING * 2 + BUTTON_HEIGHT + BAND_HEADER_GAP + CAPTION_HEIGHT
        + BAND_ROW_MIN_HEIGHT * static_cast<int>(MAX_BANDS),
};
/// Smallest height of the Meters card.
constexpr int METERS_CARD_HEIGHT {METERS_HEIGHT + CARD_PADDING * 2};
/// Smallest height of all cards.
constexpr int CARDS_MIN_HEIGHT {MAIN_CARD_HEIGHT + BANDS_CARD_HEIGHT + METERS_CARD_HEIGHT + CARD_GAP * 2};
/// Largest height that the main cards gain in a higher editor, and their share of its extra height.
constexpr int MAIN_CARD_GROWTH {60};
constexpr float MAIN_CARD_GROWTH_SHARE {0.3F};
/// Largest height that the Meters card gains in a higher editor, and its share of its extra height,
/// which makes only the peak meters a little higher.
/// The Bands card takes the rest.
constexpr int METERS_CARD_GROWTH {12};
constexpr float METERS_CARD_GROWTH_SHARE {0.2F};
/// Smallest width of the cards beside the scope, which keeps the four sliders of a band row readable.
constexpr int CARDS_MIN_WIDTH {640};
/// Smallest width that Auto gives the scope beside the cards, which fits its whole title row.
constexpr int SCOPE_MIN_WIDTH {340};
/// Smallest height that Auto gives the scope below the cards.
constexpr int SCOPE_MIN_HEIGHT {240};
/// Smallest width of the scope at a chosen side, which fits the longest display name in its short title row.
constexpr int CHOSEN_SCOPE_MIN_WIDTH {210};
/// Smallest height of the scope at a chosen side.
constexpr int CHOSEN_SCOPE_MIN_HEIGHT {160};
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

static_assert(
    MARGIN * 2 + HEADER_HEIGHT + HEADER_GAP + plugin_shared::PROCESSING_TOOLBAR_HEIGHT + CARD_GAP + CARDS_MIN_HEIGHT
    == EDITOR_MIN_HEIGHT
);

/// Returns the width that the scope has beside the cards in an area, which is negative where it has no room.
/// It shares the width that both have beyond their smallest ones, up to a square,
/// and gives up its own width first where that is missing.
int scopeWidthBeside(const juce::Rectangle<int> area)
{
    const int spareWidth = area.getWidth() - CARDS_MIN_WIDTH - CARD_GAP - SCOPE_MIN_WIDTH;
    return spareWidth < 0 ? SCOPE_MIN_WIDTH + spareWidth : std::min(area.getHeight(), SCOPE_MIN_WIDTH + spareWidth / 2);
}

/// Returns the height that the scope has below or above the cards in an area: all that they do not need.
int scopeHeightBelow(const juce::Rectangle<int> area)
{
    return area.getHeight() - CARDS_MIN_HEIGHT - CARD_GAP;
}

/// Returns where the open scope goes in an area.
/// A chosen side stays the same at every size, and only gives way to the place of the cards.
/// Auto takes the side where the shorter side of the scope is longer.
ScopePlacement openScopePlacement(const juce::Rectangle<int> area, const ScopePlacementChoice choice)
{
    const int widthBeside = scopeWidthBeside(area);
    const int heightBelow = scopeHeightBelow(area);
    const auto beside = [widthBeside](const ScopePlacement side) {
        return widthBeside >= CHOSEN_SCOPE_MIN_WIDTH ? side : ScopePlacement::inPlace;
    };
    const auto stacked = [heightBelow](const ScopePlacement side) {
        return heightBelow >= CHOSEN_SCOPE_MIN_HEIGHT ? side : ScopePlacement::inPlace;
    };
    switch (choice) {
        case ScopePlacementChoice::right:
            return beside(ScopePlacement::right);
        case ScopePlacementChoice::left:
            return beside(ScopePlacement::left);
        case ScopePlacementChoice::below:
            return stacked(ScopePlacement::below);
        case ScopePlacementChoice::above:
            return stacked(ScopePlacement::above);
        case ScopePlacementChoice::automatic:
            break;
    }
    const bool fitsBelow = heightBelow >= SCOPE_MIN_HEIGHT;
    if (widthBeside >= SCOPE_MIN_WIDTH && (!fitsBelow || widthBeside >= std::min(area.getWidth(), heightBelow))) {
        return ScopePlacement::right;
    }
    return fitsBelow ? ScopePlacement::below : ScopePlacement::inPlace;
}

/// Returns the height that a card gains from the extra height of the editor: its share up to its largest growth.
int cardGrowth(const int extraHeight, const float share, const int largest)
{
    return std::min(largest, juce::roundToInt(static_cast<float>(extraHeight) * share));
}

/// Returns the number of lines that the sliders of every band stand on: 1, 2, or as many as there are sliders.
/// Lines need room for all shown bands, so the number depends only on the height of the bands and their count.
int bandLineCount(const int height, const int bandCount)
{
    const auto fits = [share = height / bandCount](const int lines) {
        return share >= lines * BAND_LINE_MIN_HEIGHT + BAND_MIN_GAP;
    };
    if (fits(BAND_SLIDERS)) {
        return BAND_SLIDERS;
    }
    return fits(2) ? 2 : 1;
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

/// Divides the area below the header between the cards and the open scope.
/// The scope takes its part first, and a gap separates it from the cards.
EditorSections editorSections(juce::Rectangle<int> area, const ScopeViewSettings& settings)
{
    const auto placement = settings.shown ? openScopePlacement(area, settings.placement) : ScopePlacement::closed;
    juce::Rectangle<int> scope;
    switch (placement) {
        case ScopePlacement::closed:
            break;
        case ScopePlacement::right:
            scope = area.removeFromRight(scopeWidthBeside(area));
            area.removeFromRight(CARD_GAP);
            break;
        case ScopePlacement::left:
            scope = area.removeFromLeft(scopeWidthBeside(area));
            area.removeFromLeft(CARD_GAP);
            break;
        case ScopePlacement::below:
            scope = area.removeFromBottom(scopeHeightBelow(area));
            area.removeFromBottom(CARD_GAP);
            break;
        case ScopePlacement::above:
            scope = area.removeFromTop(scopeHeightBelow(area));
            area.removeFromTop(CARD_GAP);
            break;
        case ScopePlacement::inPlace:
            scope = area.removeFromTop(area.getHeight() - METERS_CARD_HEIGHT - CARD_GAP);
            area.removeFromTop(CARD_GAP);
            break;
    }
    return {.cards = area, .scope = scope, .placement = placement};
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
/// and stores the size in the editor state, so the next editor opens at the same size.
void MSControlEditor::resized()
{
    const WindowSize size {
        .width = plugin_shared::logicalEditorLength(getWidth(), scalePercent),
        .height = plugin_shared::logicalEditorLength(getHeight(), scalePercent),
    };
    content.setTransform(
        juce::AffineTransform::scale(static_cast<float>(plugin_shared::editorScaleFactor(scalePercent)))
    );
    content.setBounds(0, 0, size.width, size.height);
    layoutContent();
    if (!applyingEditorState) {
        const juce::ScopedValueSetter<bool> guard(applyingEditorState, true);
        storeWindowSize(editorState, size);
    }
}

/// Applies the editor scale and the size of the editor state, with resize limits that follow the scale.
/// Several pixel lengths round to one saved length at larger scales,
/// so a current length that matches the saved one stays as it is.
void MSControlEditor::applyEditorState()
{
    const juce::ScopedValueSetter<bool> guard(applyingEditorState, true);
    scalePercent = plugin_shared::validEditorScale(
        static_cast<int>(editorState.getProperty(EDITOR_SCALE_PROPERTY, DEFAULT_EDITOR_SCALE))
    );
    const auto size = windowSizeSetting(editorState);
    const auto scaled = [this](const int length) { return plugin_shared::scaledEditorLength(length, scalePercent); };
    const auto pixels = [this, &scaled](const int current, const int saved) {
        return plugin_shared::logicalEditorLength(current, scalePercent) == saved ? current : scaled(saved);
    };
    const int newWidth = pixels(getWidth(), size.width);
    const int newHeight = pixels(getHeight(), size.height);
    setResizeLimits(
        scaled(EDITOR_MIN_WIDTH), scaled(EDITOR_MIN_HEIGHT), scaled(EDITOR_MAX_WIDTH), scaled(EDITOR_MAX_HEIGHT)
    );
    setSize(newWidth, newHeight);
    resized();
}

/// Lays out the Bands card: its title and the band count,
/// and the sliders of each band, with the crossover at the top of each band but the highest.
/// A low card has the sliders of a band on one line below shared captions.
/// A higher one has them on two lines, Mid and Side above Width and the crossover, or each on a line of its own,
/// with a caption beside each slider.
/// The bands share the height up to their largest height.
void MSControlEditor::layoutBands(const juce::Rectangle<int> card)
{
    bandsBackdrop.setBounds(card);
    auto area = card.reduced(CARD_PADDING);
    auto header = area.removeFromTop(BUTTON_HEIGHT);
    bandsTitle.setBounds(header.removeFromLeft(BANDS_TITLE_WIDTH));
    bandCount.choice.setBounds(header.removeFromLeft(BAND_COUNT_WIDTH));
    area.removeFromTop(BAND_HEADER_GAP);

    const int shown = std::clamp(bandRowsShown, static_cast<int>(MIN_BANDS), static_cast<int>(MAX_BANDS));
    const int lines = bandLineCount(area.getHeight(), shown);
    const int columns = BAND_SLIDERS / lines;
    const bool inOneLine = lines == 1;
    constexpr int channelSize {20};
    constexpr int channelWidth {plugin_shared::ChannelButtons::width(channelSize)};
    constexpr int slidersX {BAND_NAME_WIDTH + TIGHT_GAP + SOLO_BUTTON_SIZE + TIGHT_GAP + channelWidth + CONTROL_GAP};
    const int columnWidth = (area.getWidth() - slidersX - CONTROL_GAP * (columns - 1)) / columns;
    const auto columnOf = [columns, columnWidth](const juce::Rectangle<int> line, const int slider) {
        const int offset = slidersX + (columnWidth + CONTROL_GAP) * (slider % columns);
        return line.withTrimmedLeft(offset).withWidth(columnWidth);
    };
    if (inOneLine) {
        const auto captions = area.removeFromTop(CAPTION_HEIGHT);
        for (int slider = 0; slider < BAND_SLIDERS; ++slider) {
            bandColumnCaptions.at(static_cast<std::size_t>(slider)).setBounds(columnOf(captions, slider));
        }
    }
    for (auto& caption : bandColumnCaptions) {
        caption.setVisible(inOneLine);
    }

    const auto& names = BAND_NAMES.at(static_cast<std::size_t>(shown) - MIN_BANDS);
    const int share = area.getHeight() / shown;
    const int lineHeight = inOneLine ? std::min(share, BAND_ROW_MAX_HEIGHT)
                                     : std::min((share - BAND_MIN_GAP) / lines, BAND_LINE_MAX_HEIGHT);
    const int bandHeight = inOneLine ? lineHeight : std::min(share, lineHeight * lines + BAND_MAX_GAP);
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        auto& row = bandRows.at(band);
        const bool visible = std::cmp_less(band, shown);
        const auto block = area.removeFromTop(bandHeight).withSizeKeepingCentre(area.getWidth(), lineHeight * lines);
        const auto lineOf = [lineHeight, &block](const int line) {
            return block.withTrimmedTop(lineHeight * line)
                .withHeight(lineHeight)
                .withSizeKeepingCentre(block.getWidth(), SLIDER_HEIGHT);
        };
        auto firstLine = lineOf(0);
        row.name.setText(names.at(band), juce::dontSendNotification);
        row.name.setBounds(firstLine.removeFromLeft(BAND_NAME_WIDTH));
        row.name.setVisible(visible);
        firstLine.removeFromLeft(TIGHT_GAP);
        row.solo.setBounds(
            firstLine.removeFromLeft(SOLO_BUTTON_SIZE).withSizeKeepingCentre(SOLO_BUTTON_SIZE, SOLO_BUTTON_SIZE)
        );
        row.solo.setVisible(visible);
        firstLine.removeFromLeft(TIGHT_GAP);
        row.channels.place(firstLine, channelSize);
        for (auto* button : row.channels.buttons()) {
            button->setVisible(visible);
        }
        const std::array<juce::Slider*, BAND_SLIDER_COUNT> sliders {
            &row.mid.slider,
            &row.side.slider,
            &row.width.slider,
            band < CROSSOVER_COUNT ? &crossovers.at(band).slider : nullptr,
        };
        for (int index = 0; index < BAND_SLIDERS; ++index) {
            auto* slider = sliders.at(static_cast<std::size_t>(index));
            auto& caption = row.captions.at(static_cast<std::size_t>(index));
            // The highest band has no crossover above it.
            const bool sliderVisible = visible && (index < BAND_SLIDERS - 1 || std::cmp_less(band, shown - 1));
            auto place = columnOf(lineOf(index / columns), index);
            caption.setVisible(sliderVisible && !inOneLine);
            if (!inOneLine) {
                caption.setBounds(place.removeFromLeft(BAND_CAPTION_WIDTH));
            }
            if (slider != nullptr) {
                slider->setBounds(place);
                slider->setVisible(sliderVisible);
            }
        }
    }
}

/// Lays the content out from the top:
/// the header, the toolbar where the header has no room for it, the main cards side by side,
/// the Bands card, and the Meters card, with the open scope in its place among them.
/// Open Settings follow their button.
void MSControlEditor::layoutContent()
{
    auto area = content.getLocalBounds().reduced(MARGIN);
    if (!layoutHeader(area.removeFromTop(HEADER_HEIGHT))) {
        area.removeFromTop(HEADER_GAP);
        auto toolbarRow = area.removeFromTop(plugin_shared::PROCESSING_TOOLBAR_HEIGHT);
        toolbar.setBounds(
            toolbarRow.removeFromLeft(std::min(toolbarRow.getWidth(), plugin_shared::PROCESSING_TOOLBAR_MAX_WIDTH))
        );
    }
    area.removeFromTop(CARD_GAP);
    scopeDisclosure.setBounds(
        juce::Rectangle<int>(content.getWidth() - MARGIN, area.getY(), MARGIN, area.getHeight())
            .withSizeKeepingCentre(MARGIN, DISCLOSURE_LENGTH)
    );
    const auto sections = editorSections(area, scopeSettings);
    scopeView.setBounds(sections.scope);
    area = sections.cards;

    std::array<juce::Rectangle<int>, CARD_COUNT> cards;
    const bool controlCardsShown = sections.placement != ScopePlacement::inPlace;
    showControlCards(controlCardsShown);
    if (controlCardsShown) {
        const int extraHeight = area.getHeight() - CARDS_MIN_HEIGHT;
        const int metersGrowth = cardGrowth(extraHeight, METERS_CARD_GROWTH_SHARE, METERS_CARD_GROWTH);
        cards.at(METERS_CARD) = area.removeFromBottom(METERS_CARD_HEIGHT + metersGrowth);
        area.removeFromBottom(CARD_GAP);
        const int mainGrowth = cardGrowth(extraHeight, MAIN_CARD_GROWTH_SHARE, MAIN_CARD_GROWTH);
        layoutMainCards(area.removeFromTop(MAIN_CARD_HEIGHT + mainGrowth), std::span(cards).first(MAIN_CARD_COUNT));
        area.removeFromTop(CARD_GAP);
        cards.at(BANDS_CARD) = area;
        layoutBands(area);
    } else {
        cards.at(METERS_CARD) = area;
    }
    layoutMeters(cards.at(METERS_CARD));
    content.setCards(cards);
    updateSettingsBounds();
}

/// Lays out the header: the product name, the Settings gear, Undo, and Redo from the left,
/// and Bypass with the Listen choice before it from the right.
/// A wide header also holds the toolbar after Redo, with the space both leave split around them.
/// Returns whether the toolbar is in the header.
bool MSControlEditor::layoutHeader(juce::Rectangle<int> area)
{
    titleLabel.setBounds(area.removeFromLeft(TITLE_WIDTH));
    area.removeFromLeft(TIGHT_GAP);
    settingsButton.setBounds(buttonSlot(area.removeFromLeft(ICON_BUTTON_WIDTH)));
    area.removeFromLeft(CONTROL_GAP);
    bypass.button.setBounds(buttonSlot(area.removeFromRight(BYPASS_WIDTH)));
    area.removeFromRight(CONTROL_GAP);
    delta.button.setBounds(buttonSlot(area.removeFromRight(AUDITION_BUTTON_WIDTH)));
    area.removeFromRight(TIGHT_GAP);
    mono.button.setBounds(buttonSlot(area.removeFromRight(AUDITION_BUTTON_WIDTH)));
    area.removeFromRight(CONTROL_GAP);
    listen.choice.setBounds(buttonSlot(area.removeFromRight(LISTEN_WIDTH)));
    area.removeFromRight(TIGHT_GAP * 2);
    listenCaption.setBounds(buttonSlot(area.removeFromRight(LISTEN_CAPTION_WIDTH)));

    const int toolbarSpace = area.getWidth() - ICON_BUTTON_WIDTH * 2 - TIGHT_GAP - CONTROL_GAP * 2;
    const bool toolbarInline = toolbarSpace >= plugin_shared::PROCESSING_TOOLBAR_INLINE_MIN_WIDTH;
    if (toolbarInline) {
        area.removeFromLeft(std::max(0, toolbarSpace - plugin_shared::PROCESSING_TOOLBAR_MAX_WIDTH) / 2);
    }
    undoButton.setBounds(buttonSlot(area.removeFromLeft(ICON_BUTTON_WIDTH)));
    area.removeFromLeft(TIGHT_GAP);
    redoButton.setBounds(buttonSlot(area.removeFromLeft(ICON_BUTTON_WIDTH)));
    if (toolbarInline) {
        area.removeFromLeft(CONTROL_GAP);
        toolbar.setBounds(area.removeFromLeft(std::min(toolbarSpace, plugin_shared::PROCESSING_TOOLBAR_MAX_WIDTH)));
    }
    return toolbarInline;
}

/// Lays out the four main cards side by side and the controls in them, and returns their bounds through mainCards.
/// The Input card is as wide as its switches, and Levels, Image, and Output share the rest:
/// Mid above Side, Width above Recover, and Pan above the output gain.
/// Extra height goes equally above, between, and below the sliders.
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
    for (auto* toggle : inputChannels.buttons()) {
        toggle->setBounds(input.removeFromTop(BUTTON_HEIGHT).withSizeKeepingCentre(BUTTON_HEIGHT, BUTTON_HEIGHT));
        input.removeFromTop(buttonGap);
    }
    const std::array<CaptionedSlider*, sliderCards> upper {&mid, &width, &pan};
    const std::array<CaptionedSlider*, sliderCards> lower {&side, &recover, &output};
    for (std::size_t column = 0; column < upper.size(); ++column) {
        auto inner = belowTitle(column + 1);
        const int extraGap = (inner.getHeight() - CAPTIONED_SLIDER_HEIGHT * 2 - SLIDER_ROW_GAP) / 3;
        inner.removeFromTop(extraGap);
        placeCaptioned(*upper.at(column), inner.removeFromTop(CAPTIONED_SLIDER_HEIGHT));
        inner.removeFromTop(SLIDER_ROW_GAP + extraGap);
        placeCaptioned(*lower.at(column), inner.removeFromTop(CAPTIONED_SLIDER_HEIGHT));
    }
}

/// Lays out the Meters card:
/// the Mid and Side peak meters above their scale, which spans exactly the meter range on them,
/// then the correlation meter, and the measured width, whose caption and value end at the edge of the card.
/// The correlation meter takes its share of the width up to its largest width,
/// so the peak meters, whose scale gains resolution with width, take most of the card and all of a wide one.
/// A higher card has higher peak meters.
void MSControlEditor::layoutMeters(const juce::Rectangle<int> card)
{
    auto area = card.reduced(CARD_PADDING);
    const int rowHeight = METER_ROW_HEIGHT + (area.getHeight() - METERS_HEIGHT) / 2;
    auto widthArea = area.removeFromRight(WIDTH_READOUT_WIDTH);
    widthArea.removeFromTop((area.getHeight() - METERS_HEIGHT) / 2);
    widthCaption.setBounds(widthArea.removeFromTop(CAPTION_HEIGHT));
    widthReadout.setBounds(widthArea.removeFromTop(SLIDER_HEIGHT));
    area.removeFromRight(METER_SECTION_GAP);

    const int meterWidth = area.getWidth() - METER_SECTION_GAP;
    const int correlationWidth
        = std::min(CORRELATION_MAX_WIDTH, juce::roundToInt(static_cast<float>(meterWidth) * CORRELATION_SHARE));
    const int peakWidth = meterWidth - correlationWidth;
    auto peaks
        = area.removeFromLeft(peakWidth).withSizeKeepingCentre(peakWidth, rowHeight * 2 + METER_ROW_GAP + SCALE_HEIGHT);
    midMeter.setBounds(peaks.removeFromTop(rowHeight));
    peaks.removeFromTop(METER_ROW_GAP);
    sideMeter.setBounds(peaks.removeFromTop(rowHeight));
    const auto levels = sideMeter.levelBounds().toNearestInt() + sideMeter.getPosition();
    meterScale.setBoundsAroundLevels({levels.getX(), peaks.getY(), levels.getWidth(), SCALE_HEIGHT});
    area.removeFromLeft(METER_SECTION_GAP);
    correlationMeter.setBounds(area.withSizeKeepingCentre(area.getWidth(), METERS_HEIGHT));
}

/// Shows or hides every control of the Input, Levels, Image, Output, and Bands cards.
/// The layout of the Bands card then shows the rows of the band count.
void MSControlEditor::showControlCards(const bool shown)
{
    for (auto& title : mainCardTitles) {
        title.setVisible(shown);
    }
    for (auto* toggle : inputChannels.buttons()) {
        toggle->setVisible(shown);
    }
    for (auto* captioned : {&mid, &side, &width, &recover, &pan, &output}) {
        captioned->caption.setVisible(shown);
        captioned->control.slider.setVisible(shown);
    }
    bandsBackdrop.setVisible(shown);
    bandsTitle.setVisible(shown);
    bandCount.choice.setVisible(shown);
    for (auto& caption : bandColumnCaptions) {
        caption.setVisible(shown);
    }
    if (shown) {
        return;
    }
    for (auto& row : bandRows) {
        row.name.setVisible(false);
        row.solo.setVisible(false);
        for (auto* button : row.channels.buttons()) {
            button->setVisible(false);
        }
        for (auto& caption : row.captions) {
            caption.setVisible(false);
        }
        for (auto* trim : {&row.mid, &row.side, &row.width}) {
            trim->slider.setVisible(false);
        }
    }
    for (auto& crossover : crossovers) {
        crossover.slider.setVisible(false);
    }
}
}  // namespace esgrove::ms_control
